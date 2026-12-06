// Changement des serveurs de réception et d'envoi d'un compte à mot de
// passe. Rust valide les serveurs et les essaie avec le mot de passe du
// compte avant de les garder ; ce contrôleur ne fait que relayer la saisie,
// les avertissements (certificat, clair) et la réponse.

import { m } from "./paraglide/messages.js";
import { errorText } from "./errors";
import { failureMessage } from "./add-account.svelte";
import type {
  AccountDto,
  AddAccountResult,
  Api,
  CertificateProblemDto,
  EndpointDto,
  ServerDto,
} from "./ipc/api";

export type ChangeServersApi = Pick<Api, "changeServers" | "trustCertificate">;

export type ChangeServersStep = "form" | "testing" | "certificate" | "plaintext" | "confirm";

export class ChangeServersForm {
  imap = $state<ServerDto>({ host: "", port: 0, security: "tls", username: "" });
  smtp = $state<ServerDto>({ host: "", port: 0, security: "tls", username: "" });
  step = $state<ChangeServersStep>("form");
  message = $state<string | null>(null);
  certificate = $state<CertificateProblemDto | null>(null);
  plaintextEndpoint = $state<EndpointDto | null>(null);
  /** Nouvel hôte hors du domaine de l'adresse, à confirmer. */
  hostToConfirm = $state<string | null>(null);
  /** Case « Je confirme que … » cochée. */
  hostConfirmed = $state(false);
  /** Compte enregistré avec ses nouveaux serveurs. */
  changed = $state<AccountDto | null>(null);
  #api: ChangeServersApi;
  #account: AccountDto;
  /** Serveurs en clair acceptés explicitement pendant ce changement. */
  #consents: EndpointDto[] = [];
  /** Nouveaux hôtes confirmés explicitement pendant ce changement. */
  #confirmed: string[] = [];

  constructor(api: ChangeServersApi, account: AccountDto) {
    this.#api = api;
    this.#account = account;
    // Copies : la saisie ne touche pas au compte affiché.
    this.imap = { ...account.imap };
    this.smtp = { ...account.smtp };
  }

  get busy(): boolean {
    return this.step === "testing";
  }

  /** Vrai si les serveurs ont été changés. */
  async submit(): Promise<boolean> {
    this.message = null;
    this.step = "testing";
    let result: AddAccountResult;
    try {
      result = await this.#api.changeServers({
        account: this.#account.id,
        imap: server(this.imap),
        smtp: server(this.smtp),
        plaintext_consents: [...this.#consents],
        confirmed_hosts: [...this.#confirmed],
      });
    } catch (e) {
      this.step = "form";
      this.message = errorText(e);
      return false;
    }
    return this.#apply(result);
  }

  /** L'utilisateur fait confiance au certificat présenté, puis réessaie. */
  async trustCertificate(): Promise<boolean> {
    const problem = this.certificate;
    if (problem === null || !problem.can_trust) return false;
    try {
      await this.#api.trustCertificate(problem.host, problem.fingerprint);
    } catch (e) {
      this.step = "form";
      this.message = errorText(e);
      return false;
    }
    this.certificate = null;
    return this.submit();
  }

  /** L'utilisateur accepte une connexion non chiffrée vers ce serveur,
   * puis réessaie. */
  async allowPlaintext(): Promise<boolean> {
    const endpoint = this.plaintextEndpoint;
    if (endpoint === null) return false;
    this.#consents = [...this.#consents, { host: endpoint.host, port: endpoint.port }];
    this.plaintextEndpoint = null;
    return this.submit();
  }

  /** L'utilisateur confirme le nouvel hôte (case cochée), puis réessaie. */
  async confirmHost(): Promise<boolean> {
    const host = this.hostToConfirm;
    if (host === null || !this.hostConfirmed) return false;
    this.#confirmed = [...this.#confirmed, host];
    this.hostToConfirm = null;
    this.hostConfirmed = false;
    return this.submit();
  }

  /** Refus d'un avertissement : retour à la saisie, rien n'est accepté. */
  decline(): void {
    this.certificate = null;
    this.plaintextEndpoint = null;
    this.hostToConfirm = null;
    this.hostConfirmed = false;
    this.step = "form";
    this.message = m.add_msg_cancelled();
  }

  #apply(result: AddAccountResult): boolean {
    switch (result.kind) {
      case "added":
        this.changed = result.account;
        this.step = "form";
        return true;
      case "certificate":
        this.certificate = result.problem;
        this.step = "certificate";
        return false;
      case "plaintext_consent_required":
        this.plaintextEndpoint = result.endpoint;
        this.step = "plaintext";
        return false;
      case "confirmation_required":
        this.hostToConfirm = result.host;
        this.hostConfirmed = false;
        this.step = "confirm";
        return false;
      case "failed":
        this.step = "form";
        this.message = failureMessage(
          result.failure,
          result.protocol,
          result.detail,
          this.#account.address,
        );
        return false;
      default:
        this.step = "form";
        this.message = failureMessage("internal", null, null, this.#account.address);
        return false;
    }
  }
}

/** Serveur saisi : hôte et identifiant sans espaces autour, port en nombre
 * (un champ numérique peut rendre du texte). */
function server(s: ServerDto): ServerDto {
  return {
    host: s.host.trim(),
    port: Number(s.port),
    security: s.security,
    username: s.username.trim(),
  };
}

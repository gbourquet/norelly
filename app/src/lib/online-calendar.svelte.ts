// Agenda en ligne d'un compte (runes Svelte 5, ADR-019) : adresse du
// serveur et identifiant proposés par Rust, mot de passe du courrier par
// défaut (Rust le reprend au trousseau, l'interface ne le voit jamais),
// choix des agendas trouvés, tous cochés, puis état de la dernière
// synchronisation, « Synchroniser maintenant » et « Délier ». Toute
// décision (adresses suivies, agendas reliés, conflits) est prise en Rust ;
// un mot de passe saisi n'est gardé ici que le temps de la saisie.

import type {
  Api,
  OnlineCalendarChoiceDto,
  OnlineCalendarReportDto,
  OnlineCalendarStatus,
} from "./ipc/api";
import { errorText } from "./errors";

export type OnlineCalendarApi = Pick<
  Api,
  | "proposeOnlineCalendar"
  | "onlineCalendarStatus"
  | "findOnlineCalendars"
  | "linkOnlineCalendars"
  | "syncOnlineCalendar"
  | "unlinkOnlineCalendar"
>;

export class OnlineCalendarState {
  readonly #api: OnlineCalendarApi;
  /** Compte visé par la fenêtre. */
  account = $state<number | null>(null);
  status = $state<OnlineCalendarStatus | null>(null);
  server = $state("");
  username = $state("");
  /** Mot de passe du courrier repris ; décoché pour un compte connecté
   * sans mot de passe (OAuth). */
  sameAsMail = $state(true);
  password = $state("");
  /** Agendas trouvés ; `null` tant qu'aucune recherche n'a abouti. */
  choices = $state<OnlineCalendarChoiceDto[] | null>(null);
  /** Adresses des agendas cochés. */
  chosen = $state<string[]>([]);
  busy = $state(false);
  error = $state<string | null>(null);
  readonly linked = $derived(this.status?.link != null);
  readonly canSearch = $derived(
    !this.busy &&
      this.account !== null &&
      this.server.trim() !== "" &&
      this.username.trim() !== "" &&
      (this.sameAsMail || this.password !== ""),
  );
  readonly canLink = $derived(!this.busy && this.choices !== null && this.chosen.length > 0);

  constructor(api: OnlineCalendarApi) {
    this.#api = api;
  }

  /** Fenêtre ouverte pour `account` : état relu, formulaire prérempli. */
  async open(account: number): Promise<void> {
    this.account = account;
    this.status = null;
    this.password = "";
    this.choices = null;
    this.chosen = [];
    this.error = null;
    this.busy = false;
    try {
      this.status = await this.#api.onlineCalendarStatus(account);
      const proposal = await this.#api.proposeOnlineCalendar(account);
      this.server = proposal.server;
      this.username = proposal.username;
      this.sameAsMail = !proposal.oauth;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Adresse, identifiant ou mot de passe modifiés : les agendas trouvés
   * ne valent plus. */
  edited(): void {
    this.choices = null;
    this.chosen = [];
  }

  /** Coche ou décoche un agenda trouvé. */
  toggle(url: string): void {
    this.chosen = this.chosen.includes(url)
      ? this.chosen.filter((u) => u !== url)
      : (this.choices ?? []).map((c) => c.url).filter((u) => u === url || this.chosen.includes(u));
  }

  /** Cherche les agendas du serveur ; tous sont cochés. */
  async search(): Promise<void> {
    const account = this.account;
    if (!this.canSearch || account === null) return;
    this.busy = true;
    this.error = null;
    try {
      const choices = await this.#api.findOnlineCalendars(
        account,
        this.server,
        this.username,
        this.sameAsMail,
        this.sameAsMail ? "" : this.password,
      );
      this.choices = choices;
      this.chosen = choices.map((c) => c.url);
    } catch (e) {
      this.error = errorText(e);
      this.edited();
    } finally {
      this.busy = false;
    }
  }

  /** Relie les agendas cochés (Rust synchronise aussitôt) ; `fallbackName`
   * nomme un agenda que le serveur ne nomme pas. Vrai si relié. */
  async link(fallbackName: string): Promise<boolean> {
    const account = this.account;
    if (!this.canLink || account === null) return false;
    this.busy = true;
    this.error = null;
    try {
      this.status = await this.#api.linkOnlineCalendars(account, this.chosen, fallbackName);
      this.password = "";
      this.edited();
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /** Synchronise maintenant ; renvoie le bilan, sinon `null` (message
   * affiché, état enregistré relu). */
  async sync(): Promise<OnlineCalendarReportDto | null> {
    const account = this.account;
    if (account === null || this.busy) return null;
    this.busy = true;
    this.error = null;
    let report: OnlineCalendarReportDto | null = null;
    try {
      report = await this.#api.syncOnlineCalendar(account);
    } catch (e) {
      this.error = errorText(e);
    }
    try {
      this.status = await this.#api.onlineCalendarStatus(account);
    } catch (e) {
      this.error ??= errorText(e);
    } finally {
      this.busy = false;
    }
    return report;
  }

  /** Relit l'état (synchronisation faite en arrière-plan). */
  async refresh(): Promise<void> {
    const account = this.account;
    if (account === null || this.busy) return;
    try {
      this.status = await this.#api.onlineCalendarStatus(account);
    } catch {
      // État gardé : la prochaine ouverture le relira.
    }
  }

  /** Délie l'agenda en ligne (les événements restent ici). */
  async unlink(): Promise<void> {
    const account = this.account;
    if (account === null || this.busy) return;
    this.busy = true;
    this.error = null;
    try {
      await this.#api.unlinkOnlineCalendar(account);
      this.status = await this.#api.onlineCalendarStatus(account);
    } catch (e) {
      this.error = errorText(e);
    } finally {
      this.busy = false;
    }
  }

  /** Fenêtre fermée : le mot de passe saisi est oublié. */
  close(): void {
    this.password = "";
    this.edited();
    this.error = null;
  }
}

/** Synchronise maintenant l'agenda en ligne de chacun des comptes reliés ;
 * renvoie le bilan cumulé, ou `null` si aucun compte n'est relié. Le
 * premier échec est levé après les autres comptes. */
export async function syncAllOnline(
  api: Pick<Api, "onlineCalendarStatus" | "syncOnlineCalendar">,
  accounts: number[],
): Promise<OnlineCalendarReportDto | null> {
  let total = null as OnlineCalendarReportDto | null;
  let failure: unknown = null;
  for (const account of accounts) {
    try {
      const status = await api.onlineCalendarStatus(account);
      if (status.link === null) continue;
      const report = await api.syncOnlineCalendar(account);
      total = {
        pulled: (total?.pulled ?? 0) + report.pulled,
        pushed: (total?.pushed ?? 0) + report.pushed,
        skipped: (total?.skipped ?? 0) + report.skipped,
      };
    } catch (e) {
      failure ??= e;
    }
  }
  if (failure !== null) throw failure;
  return total;
}

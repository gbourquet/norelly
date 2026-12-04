// Agenda en ligne d'un compte (runes Svelte 5, ADR-019) : adresse du
// serveur et identifiant proposés par Rust, mot de passe du courrier par
// défaut (Rust le reprend au trousseau, l'interface ne le voit jamais ;
// jamais proposé pour un compte OAuth), hôte à confirmer avant que Rust
// lui envoie le mot de passe (l'hôte confirmé est celui que Rust a gardé ;
// « Ne pas envoyer » l'écarte et la recherche continue),
// choix des agendas trouvés, tous cochés, puis état de la dernière
// synchronisation, « Synchroniser maintenant » et « Délier ». Toute
// décision (adresses suivies, agendas reliés, conflits) est prise en Rust ;
// un mot de passe saisi n'est gardé ici que le temps de la saisie.

import type {
  Api,
  OnlineCalendarChoiceDto,
  OnlineCalendarReportDto,
  OnlineCalendarSearchDto,
  OnlineCalendarStatus,
} from "./ipc/api";
import { errorText, IpcFailure } from "./errors";

export type OnlineCalendarApi = Pick<
  Api,
  | "proposeOnlineCalendar"
  | "onlineCalendarStatus"
  | "findOnlineCalendars"
  | "confirmOnlineCalendarHost"
  | "skipOnlineCalendarHost"
  | "forgetOnlineCalendarSearch"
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
  /** Compte connecté par son fournisseur (OAuth) : il n'a pas de mot de
   * passe de courrier, la case n'est pas proposée. */
  oauth = $state(false);
  /** Mot de passe du courrier repris ; décoché pour un compte connecté
   * sans mot de passe (OAuth). */
  sameAsMail = $state(true);
  password = $state("");
  /** Hôte qui demande le mot de passe et ne le recevra qu'une fois
   * confirmé ; `null` sans question en attente. */
  hostToConfirm = $state<string | null>(null);
  /** Identifiant opaque de l'étape qui montre `hostToConfirm`, rendu tel
   * quel avec la réponse. */
  #stepToConfirm: string | null = null;
  /** Agendas trouvés ; `null` tant qu'aucune recherche n'a abouti. */
  choices = $state<OnlineCalendarChoiceDto[] | null>(null);
  /** Adresses des agendas cochés. */
  chosen = $state<string[]>([]);
  /** Listes de tâches trouvées (une collection mixte figure aussi parmi
   * les agendas) ; `null` tant qu'aucune recherche n'a abouti. */
  listChoices = $state<OnlineCalendarChoiceDto[] | null>(null);
  /** Adresses des listes de tâches cochées. */
  chosenLists = $state<string[]>([]);
  busy = $state(false);
  error = $state<string | null>(null);
  readonly linked = $derived(this.status?.link != null);
  readonly canSearch = $derived(
    !this.busy &&
      this.account !== null &&
      this.server.trim() !== "" &&
      this.username.trim() !== "" &&
      this.hostToConfirm === null &&
      (this.sameAsMail || this.password !== ""),
  );
  readonly canLink = $derived(
    !this.busy && this.choices !== null && (this.chosen.length > 0 || this.chosenLists.length > 0),
  );
  /** Numéro de l'ouverture en cours : une réponse arrivée après une
   * ouverture suivante (autre compte, ou le même rouvert) ne touche ni
   * l'affichage, ni `busy`, ni `status`. */
  #opening = 0;

  constructor(api: OnlineCalendarApi) {
    this.#api = api;
  }

  /** Fenêtre ouverte pour `account` : état relu, formulaire prérempli. */
  async open(account: number): Promise<void> {
    const opening = ++this.#opening;
    this.account = account;
    this.status = null;
    this.password = "";
    this.oauth = false;
    this.hostToConfirm = null;
    this.#stepToConfirm = null;
    this.choices = null;
    this.chosen = [];
    this.listChoices = null;
    this.chosenLists = [];
    this.error = null;
    this.busy = false;
    try {
      const status = await this.#api.onlineCalendarStatus(account);
      if (opening !== this.#opening) return;
      this.status = status;
      const proposal = await this.#api.proposeOnlineCalendar(account);
      if (opening !== this.#opening) return;
      this.server = proposal.server;
      this.username = proposal.username;
      this.oauth = proposal.oauth;
      this.sameAsMail = !proposal.oauth;
    } catch (e) {
      if (opening === this.#opening) this.error = errorText(e);
    }
  }

  /** Adresse, identifiant ou mot de passe modifiés : les agendas trouvés
   * ne valent plus. */
  edited(): void {
    this.hostToConfirm = null;
    this.#stepToConfirm = null;
    this.choices = null;
    this.chosen = [];
    this.listChoices = null;
    this.chosenLists = [];
  }

  /** Coche ou décoche une liste de tâches trouvée. */
  toggleList(url: string): void {
    this.chosenLists = this.chosenLists.includes(url)
      ? this.chosenLists.filter((u) => u !== url)
      : (this.listChoices ?? [])
          .map((c) => c.url)
          .filter((u) => u === url || this.chosenLists.includes(u));
  }

  /** Coche ou décoche un agenda trouvé. */
  toggle(url: string): void {
    this.chosen = this.chosen.includes(url)
      ? this.chosen.filter((u) => u !== url)
      : (this.choices ?? []).map((c) => c.url).filter((u) => u === url || this.chosen.includes(u));
  }

  /** Cherche les agendas du serveur ; tous sont cochés. Un résultat arrivé
   * après une ouverture suivante de la fenêtre est ignoré. */
  async search(): Promise<void> {
    const account = this.account;
    const opening = this.#opening;
    if (!this.canSearch || account === null) return;
    this.busy = true;
    this.error = null;
    try {
      const found = await this.#api.findOnlineCalendars(
        account,
        this.server,
        this.username,
        this.sameAsMail,
        this.sameAsMail ? "" : this.password,
      );
      if (opening === this.#opening) this.#found(found);
    } catch (e) {
      if (opening === this.#opening) {
        this.error = errorText(e);
        this.edited();
      }
    } finally {
      if (opening === this.#opening) this.busy = false;
    }
  }

  /** L'utilisateur confirme l'hôte montré : Rust lui envoie le mot de
   * passe et la recherche continue. */
  async confirmHost(): Promise<void> {
    await this.#answerHost((account, step, host) =>
      this.#api.confirmOnlineCalendarHost(account, step, host),
    );
  }

  /** L'utilisateur refuse l'hôte montré : le mot de passe ne lui part
   * pas, Rust l'écarte et essaie l'adresse suivante. */
  async declineHost(): Promise<void> {
    await this.#answerHost((account, step, host) =>
      this.#api.skipOnlineCalendarHost(account, step, host),
    );
  }

  /** Réponse à l'hôte montré ; l'étape et l'hôte accompagnent la réponse
   * pour que Rust les compare à ceux qu'il a gardés (jamais une adresse).
   * Réponse refusée comme expirée : Rust a pu garder la recherche (étape
   * ou hôte différent), elle est oubliée comme l'interface l'annonce. Une
   * réponse arrivée après une ouverture suivante de la fenêtre ne change
   * rien à celle-ci ; la recherche oubliée reste celle du compte répondu. */
  async #answerHost(
    answer: (account: number, step: string, host: string) => Promise<OnlineCalendarSearchDto>,
  ): Promise<void> {
    const account = this.account;
    const host = this.hostToConfirm;
    const step = this.#stepToConfirm;
    const opening = this.#opening;
    if (account === null || host === null || step === null || this.busy) return;
    this.busy = true;
    this.error = null;
    try {
      const found = await answer(account, step, host);
      if (opening === this.#opening) this.#found(found);
    } catch (e) {
      if (opening === this.#opening) {
        this.error = errorText(e);
        this.edited();
      }
      if (e instanceof IpcFailure && e.code === "online_calendar_search_expired")
        await this.#forget(account);
    } finally {
      if (opening === this.#opening) this.busy = false;
    }
  }

  /** Étape de la recherche : hôte à confirmer, ou agendas trouvés, tous
   * cochés. */
  #found(found: OnlineCalendarSearchDto): void {
    if (found.confirm_host !== null) {
      this.hostToConfirm = found.confirm_host;
      this.#stepToConfirm = found.confirm_step;
      this.choices = null;
      this.chosen = [];
      this.listChoices = null;
      this.chosenLists = [];
      return;
    }
    this.hostToConfirm = null;
    this.#stepToConfirm = null;
    this.choices = found.calendars;
    this.chosen = found.calendars.map((c) => c.url);
    this.listChoices = found.task_lists;
    this.chosenLists = found.task_lists.map((c) => c.url);
  }

  /** Rust oublie la recherche en cours du compte `account` (mot de passe
   * compris) : celui capturé avant l'attente, jamais relu ensuite. */
  async #forget(account: number): Promise<void> {
    try {
      await this.#api.forgetOnlineCalendarSearch(account);
    } catch {
      // Oubliée de toute façon à son échéance.
    }
  }

  /** Relie les agendas et les listes de tâches cochés (Rust synchronise
   * aussitôt) ; `fallbackName` nomme un agenda que le serveur ne nomme
   * pas, `listFallbackName` une liste. Vrai si relié et si la fenêtre n'a
   * pas été rouverte entre-temps. */
  async link(fallbackName: string, listFallbackName: string): Promise<boolean> {
    const account = this.account;
    const opening = this.#opening;
    if (!this.canLink || account === null) return false;
    this.busy = true;
    this.error = null;
    try {
      const status = await this.#api.linkOnlineCalendars(
        account,
        this.chosen,
        fallbackName,
        this.chosenLists,
        listFallbackName,
      );
      if (opening !== this.#opening) return false;
      this.status = status;
      this.password = "";
      this.edited();
      return true;
    } catch (e) {
      if (opening === this.#opening) this.error = errorText(e);
      return false;
    } finally {
      if (opening === this.#opening) this.busy = false;
    }
  }

  /** Synchronise maintenant ; renvoie le bilan, sinon `null` (message
   * affiché, état enregistré relu ; ou fenêtre rouverte entre-temps). */
  async sync(): Promise<OnlineCalendarReportDto | null> {
    const account = this.account;
    const opening = this.#opening;
    if (account === null || this.busy) return null;
    this.busy = true;
    this.error = null;
    let report: OnlineCalendarReportDto | null = null;
    try {
      report = await this.#api.syncOnlineCalendar(account);
    } catch (e) {
      if (opening !== this.#opening) return null;
      this.error = errorText(e);
    }
    if (opening !== this.#opening) return null;
    try {
      const status = await this.#api.onlineCalendarStatus(account);
      if (opening !== this.#opening) return null;
      this.status = status;
    } catch (e) {
      if (opening !== this.#opening) return null;
      this.error ??= errorText(e);
    } finally {
      if (opening === this.#opening) this.busy = false;
    }
    return report;
  }

  /** Relit l'état (synchronisation faite en arrière-plan). */
  async refresh(): Promise<void> {
    const account = this.account;
    const opening = this.#opening;
    if (account === null || this.busy) return;
    try {
      const status = await this.#api.onlineCalendarStatus(account);
      if (opening === this.#opening) this.status = status;
    } catch {
      // État gardé : la prochaine ouverture le relira.
    }
  }

  /** Délie l'agenda en ligne (les événements restent ici). */
  async unlink(): Promise<void> {
    const account = this.account;
    const opening = this.#opening;
    if (account === null || this.busy) return;
    this.busy = true;
    this.error = null;
    try {
      await this.#api.unlinkOnlineCalendar(account);
      if (opening !== this.#opening) return;
      const status = await this.#api.onlineCalendarStatus(account);
      if (opening === this.#opening) this.status = status;
    } catch (e) {
      if (opening === this.#opening) this.error = errorText(e);
    } finally {
      if (opening === this.#opening) this.busy = false;
    }
  }

  /** Fenêtre fermée : le mot de passe saisi est oublié, et la recherche
   * gardée par Rust aussi. */
  close(): void {
    this.password = "";
    this.edited();
    this.error = null;
    if (this.account !== null) void this.#forget(this.account);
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

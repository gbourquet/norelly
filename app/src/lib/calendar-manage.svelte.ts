// Gestion des agendas (runes Svelte 5, ADR-018) : liste groupée par
// propriétaire, création, nom, couleur, affichage, suppression avec le
// nombre d'événements perdus ; abonnement à un agenda publié par lien,
// rafraîchissement, désabonnement. Rust revalide tout (lien, nom,
// couleur, compte, agenda principal, lecture seule) ; aucune décision ici.

import type {
  AccountDto,
  Api,
  CalendarDto,
  CalendarFeedFailureDto,
  CalendarOwnerDto,
} from "./ipc/api";
import { errorText } from "./errors";
import { m } from "./paraglide/messages.js";

export type CalendarManageApi = Pick<
  Api,
  | "createCalendar"
  | "renameCalendar"
  | "setCalendarColor"
  | "setCalendarVisible"
  | "calendarEventCount"
  | "deleteCalendar"
  | "exportCalendar"
  | "subscribeCalendar"
  | "refreshCalendarSubscription"
  | "unsubscribeCalendar"
>;

/** Ce que la gestion relit après un changement : la liste des agendas et
 * la période affichée (couleurs, agendas masqués). */
export interface CalendarReload {
  loadCalendars(): Promise<void>;
  load(): Promise<void>;
}

/** Couleurs proposées : celles des agendas principaux (domaine,
 * `PRIMARY_CALENDAR_COLORS`), lisibles en thème clair et sombre avec le
 * texte que Rust choisit dessus. */
export const CALENDAR_COLORS: readonly { hex: string; label: () => string }[] = [
  { hex: "#3366cc", label: m.calendar_color_blue },
  { hex: "#2e8540", label: m.calendar_color_green },
  { hex: "#d9822b", label: m.calendar_color_orange },
  { hex: "#7d4cdb", label: m.calendar_color_purple },
  { hex: "#c0392b", label: m.calendar_color_red },
  { hex: "#138d90", label: m.calendar_color_teal },
  { hex: "#c2185b", label: m.calendar_color_pink },
  { hex: "#8d6e63", label: m.calendar_color_brown },
];

/** Agenda abonné par lien : en lecture seule, rempli par son lien. */
export function isSubscribed(calendar: CalendarDto): boolean {
  return calendar.subscription != null;
}

/** Agendas où un événement peut être créé, déplacé ou importé : pas
 * ceux que Rust marque en lecture seule (abonnés, ou en ligne sans droit
 * d'écriture), qu'il refuse aussi. */
export function writableCalendars(calendars: CalendarDto[]): CalendarDto[] {
  return calendars.filter((c) => !c.read_only);
}

/** Texte de la cause du dernier échec d'un abonnement (mêmes textes que
 * les erreurs de l'abonnement). */
export function feedFailureText(failure: CalendarFeedFailureDto): string {
  switch (failure) {
    case "certificate":
      return m.err_calendar_feed_certificate();
    case "not_found":
      return m.err_calendar_feed_not_found();
    case "unauthorized":
      return m.err_calendar_feed_refused();
    case "server":
      return m.err_calendar_feed_server_error();
    case "too_large":
    case "not_icalendar":
    case "too_many_events":
      return m.err_calendar_feed_invalid();
    case "unreachable":
    case "timeout":
    case "redirect":
      return m.err_calendar_feed_unreachable();
    case "link_unavailable":
      return m.err_calendar_feed_link_unavailable();
  }
}

/** Agendas d'un propriétaire, sous son titre (`null` : « Sur cet
 * ordinateur » ; vide : compte inconnu de la liste des comptes). */
export interface CalendarGroup {
  owner: CalendarOwnerDto;
  title: string | null;
  calendars: CalendarDto[];
}

/** Clé d'un propriétaire, pour un `<select>` et les comparaisons. */
export function ownerKey(owner: CalendarOwnerDto): string {
  return owner.kind === "this_computer" ? "this_computer" : `account:${owner.account}`;
}

/** Agendas groupés : cet ordinateur d'abord, puis chaque compte dans
 * l'ordre des comptes, puis les comptes inconnus ; l'ordre des agendas
 * (principal d'abord) est celui de Rust. Un propriétaire sans agenda
 * n'a pas de groupe. */
export function groupCalendars(calendars: CalendarDto[], accounts: AccountDto[]): CalendarGroup[] {
  const owners: CalendarOwnerDto[] = [
    { kind: "this_computer" },
    ...accounts.map((a): CalendarOwnerDto => ({ kind: "account", account: a.id })),
  ];
  for (const c of calendars) {
    if (!owners.some((o) => ownerKey(o) === ownerKey(c.owner))) owners.push(c.owner);
  }
  return owners
    .map((owner) => ({
      owner,
      title:
        owner.kind === "this_computer"
          ? null
          : (accounts.find((a) => a.id === owner.account)?.address ?? ""),
      calendars: calendars.filter((c) => ownerKey(c.owner) === ownerKey(owner)),
    }))
    .filter((g) => g.calendars.length > 0);
}

/** Formulaire d'un agenda : nouveau (propriétaire au choix), existant
 * (nom et couleur) ou abonnement à un lien (lien, nom facultatif,
 * couleur). */
export class CalendarForm {
  readonly mode: "new" | "edit" | "subscribe";
  /** Agenda modifié (`edit`). */
  readonly target: CalendarDto | null;
  /** Lien de l'agenda publié (`subscribe`). */
  url = $state("");
  name = $state("");
  color = $state(CALENDAR_COLORS[0]?.hex ?? "#3366cc");
  owner = $state<CalendarOwnerDto>({ kind: "this_computer" });
  busy = $state(false);
  error = $state<string | null>(null);

  constructor(
    mode: "new" | "edit" | "subscribe",
    target: CalendarDto | null,
    owner?: CalendarOwnerDto,
  ) {
    this.mode = mode;
    this.target = target;
    if (target !== null) {
      this.name = target.name;
      this.color = target.color.background;
      this.owner = target.owner;
    } else if (owner !== undefined) {
      this.owner = owner;
    }
  }

  /** Un abonnement demande un lien, le nom est facultatif (Rust prend le
   * nom du site) ; un agenda demande un nom. */
  get canSubmit(): boolean {
    if (this.busy) return false;
    if (this.mode === "subscribe") return this.url.trim() !== "";
    return this.name.trim() !== "";
  }
}

/** Suppression demandée : nombre d'événements perdus (`null` pendant le
 * comptage). */
export class CalendarDeletion {
  readonly id: number;
  readonly name: string;
  /** Désabonnement d'un agenda abonné, plutôt qu'une suppression. */
  readonly unsubscribe: boolean;
  count = $state<number | null>(null);
  busy = $state(false);
  error = $state<string | null>(null);

  constructor(calendar: CalendarDto) {
    this.id = calendar.id;
    this.name = calendar.name;
    this.unsubscribe = isSubscribed(calendar);
  }
}

export class CalendarManager {
  readonly #api: CalendarManageApi;
  readonly #view: CalendarReload;

  form = $state<CalendarForm | null>(null);
  deletion = $state<CalendarDeletion | null>(null);
  /** Échec d'un changement immédiat (afficher ou masquer, exporter,
   * rafraîchir). */
  error = $state<string | null>(null);
  /** Bilan du dernier export enregistré. */
  notice = $state<string | null>(null);
  /** Agenda abonné en cours de rafraîchissement. */
  refreshing = $state<number | null>(null);

  constructor(api: CalendarManageApi, view: CalendarReload) {
    this.#api = api;
    this.#view = view;
  }

  /** Ouvre la création d'un agenda, pour `owner` (cet ordinateur par
   * défaut). */
  startCreate(owner?: CalendarOwnerDto): void {
    this.form = new CalendarForm("new", null, owner);
  }

  /** Ouvre l'abonnement à un agenda publié par lien. */
  startSubscribe(): void {
    this.form = new CalendarForm("subscribe", null);
  }

  /** Ouvre la modification (nom, couleur) de `calendar`. */
  startEdit(calendar: CalendarDto): void {
    this.form = new CalendarForm("edit", calendar);
  }

  /** Enregistre le formulaire ; `true` s'il est fermé. Un refus reste
   * affiché dans le formulaire. */
  async save(): Promise<boolean> {
    const form = this.form;
    if (form === null || !form.canSubmit) return false;
    form.busy = true;
    form.error = null;
    const name = form.name.trim();
    try {
      if (form.mode === "subscribe") {
        await this.#api.subscribeCalendar(form.url.trim(), name, form.color);
        await Promise.all([this.#view.loadCalendars(), this.#view.load()]);
      } else if (form.target === null) {
        await this.#api.createCalendar(form.owner, name, form.color);
        await this.#view.loadCalendars();
      } else {
        const target = form.target;
        if (name !== target.name) await this.#api.renameCalendar(target.id, name);
        if (form.color !== target.color.background) {
          await this.#api.setCalendarColor(target.id, form.color);
        }
        await Promise.all([this.#view.loadCalendars(), this.#view.load()]);
      }
      this.form = null;
      return true;
    } catch (e) {
      form.error = errorText(e);
      return false;
    } finally {
      form.busy = false;
    }
  }

  /** Masque un agenda affiché, ou affiche un agenda masqué ; la liste et
   * la période sont relues. */
  async toggle(calendar: CalendarDto): Promise<void> {
    try {
      await this.#api.setCalendarVisible(calendar.id, !calendar.visible);
      this.error = null;
    } catch (e) {
      this.error = errorText(e);
    }
    await Promise.all([this.#view.loadCalendars(), this.#view.load()]);
  }

  /** Rafraîchit maintenant l'agenda abonné `calendar` ; la liste (date et
   * cause d'un échec) et la période sont relues. */
  async refresh(calendar: CalendarDto): Promise<void> {
    if (!isSubscribed(calendar) || this.refreshing !== null) return;
    this.refreshing = calendar.id;
    try {
      await this.#api.refreshCalendarSubscription(calendar.id);
      this.error = null;
    } catch (e) {
      this.error = errorText(e);
    } finally {
      this.refreshing = null;
    }
    await Promise.all([this.#view.loadCalendars(), this.#view.load()]);
  }

  /** Ouvre la confirmation de suppression et compte les événements de
   * l'agenda. Un agenda principal ne se supprime pas : rien n'est
   * ouvert. */
  async startDelete(calendar: CalendarDto): Promise<void> {
    if (calendar.primary) return;
    const deletion = new CalendarDeletion(calendar);
    this.deletion = deletion;
    try {
      deletion.count = await this.#api.calendarEventCount(calendar.id);
    } catch (e) {
      deletion.error = errorText(e);
    }
  }

  /** Supprime l'agenda visé ; `true` si la confirmation est fermée. */
  async confirmDelete(): Promise<boolean> {
    const deletion = this.deletion;
    if (deletion === null || deletion.busy) return false;
    deletion.busy = true;
    deletion.error = null;
    try {
      if (deletion.unsubscribe) await this.#api.unsubscribeCalendar(deletion.id);
      else await this.#api.deleteCalendar(deletion.id);
      this.deletion = null;
      await Promise.all([this.#view.loadCalendars(), this.#view.load()]);
      return true;
    } catch (e) {
      deletion.error = errorText(e);
      return false;
    } finally {
      deletion.busy = false;
    }
  }

  /** Exporte `calendar` entier dans un fichier choisi dans le sélecteur
   * d'enregistrement du système ; le bilan (ou le refus) s'affiche sous
   * la liste. Annulé : rien n'est dit. */
  async exportCalendar(calendar: CalendarDto): Promise<void> {
    this.error = null;
    this.notice = null;
    try {
      const outcome = await this.#api.exportCalendar(
        calendar.id,
        m.calendar_export_pick_title({ name: calendar.name }),
        m.calendar_export_filter(),
      );
      if (outcome !== null) {
        this.notice = m.calendar_export_notice({
          name: calendar.name,
          file: outcome.file_name,
          count: outcome.events,
        });
      }
    } catch (e) {
      this.error = errorText(e);
    }
  }

  cancel(): void {
    this.form = null;
    this.deletion = null;
  }
}

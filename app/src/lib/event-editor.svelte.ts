// Événement de l'agenda (runes Svelte 5) : création rapide depuis un
// créneau, fiche de lecture, dialogue complet (titre, agenda, début et fin
// avec fuseau, journée entière, répétition, lieu, description, lien de
// visio, occupé ou libre), suppression confirmée. Une occurrence d'un
// événement répété s'ouvre à sa date ; la modifier ou la supprimer pose
// d'abord la question « cet événement / celui-ci et les suivants / tous
// les événements » (`scope`). Présentation seulement : le brouillon est
// envoyé tel quel à Rust, qui le revalide par le domaine et décide
// (découpage de la série, lien de visio accepté) ; le lien de visio
// s'ouvre par `open_external`, qui le revalide (ADR-018).
//
// Points d'extension : un champ du formulaire (`EventForm`) et du
// brouillon (`draftOf`) par propriété ajoutée (rappels) ;
// `newEvent(…, prefill)` pour créer depuis un mail (le lien vers le mail
// d'origine passe par `mail`, la fiche le rouvre par `openMail`) ; `formOf` puis
// `draftOf` pour déplacer ou redimensionner un événement lu sans ouvrir
// le dialogue, `scope.ask("edit")` pour la portée d'une occurrence.

import type {
  Api,
  AttendeeNoticeDto,
  CalendarEventDto,
  EventDraftDto,
  EventTimeDto,
  InvitationRouteDto,
  MailLinkDto,
  MeetingDto,
  RecipientDto,
  RecipientSuggestion,
  ReminderDto,
} from "./ipc/api";
import { MAX_REMINDERS, defaultReminders, nextReminder, reminderOfKey } from "./event-reminders";
import { addDays, daysBetween, parseIsoDate } from "./calendar-dates";
import { errorText } from "./errors";
import { formatDay, formatTime } from "./calendar-format";
import { m } from "./paraglide/messages.js";
import { invitationSubject, invitationText, noticeOf } from "./meeting";
import { getLocale } from "./paraglide/runtime.js";
import { ScopeQuestion, type EditScope } from "./recurring-scope.svelte";
import { NoticeQuestion, notifiable } from "./attendee-notice.svelte";
import {
  emptyRepeat,
  repeatFormOf,
  repeatInputOf,
  withPreset,
  type RepeatForm,
  type RepeatPreset,
} from "./repeat";

export type EventEditorApi = Pick<
  Api,
  | "createCalendarEvent"
  | "getCalendarEvent"
  | "updateCalendarEvent"
  | "deleteCalendarEvent"
  | "getCalendarOccurrence"
  | "updateCalendarOccurrence"
  | "deleteCalendarOccurrence"
  | "openExternal"
>;

/** Ce qui est ouvert : rien, la création rapide, la fiche, le dialogue. */
export type EditorMode = "closed" | "quick" | "details" | "edit";

/** Saisie du dialogue. Dates `AAAA-MM-JJ`, heures `HH:MM`. Une journée
 * entière va de `startDate` à `endDate` compris. */
export interface EventForm {
  title: string;
  calendar: number | null;
  allDay: boolean;
  startDate: string;
  startTime: string;
  endDate: string;
  endTime: string;
  /** Fuseau IANA du début. */
  zone: string;
  /** Fuseau IANA de la fin (le même, sauf événement qui change de
   * fuseau, un vol par exemple). */
  endZone: string;
  location: string;
  description: string;
  conference: string;
  transparency: "busy" | "free";
  /** Mail d'où l'événement est créé ; gardé par Rust à la modification. */
  mail: MailLinkDto | null;
  repeat: RepeatForm;
  /** Rappels (au plus dix, revalidés par Rust). */
  reminders: ReminderDto[];
  /** Invités d'une réunion (adresses relues par Rust). */
  attendees: RecipientDto[];
  /** Compte qui envoie les invitations ; `null` : celui proposé d'après
   * l'agenda. */
  sender: number | null;
}

export interface EventEditorOptions {
  /** Fuseau IANA de l'utilisateur. */
  zone: () => string;
  /** Agenda proposé pour un nouvel événement. */
  defaultCalendar: () => number | null;
  /** Rappel proposé pour un nouvel événement à l'heure (minutes avant
   * son début, réglages) ; `null` ou absent : aucun. */
  defaultReminder?: () => number | null;
  /** Après un enregistrement ou une suppression : relire la grille. */
  onSaved: () => Promise<void> | void;
  /** Rouvre le mail d'origine dans le courrier ; faux s'il n'est plus là. */
  openMail?: (link: MailLinkDto) => Promise<boolean>;
  /** Réunions : invités et invitations ; absent, le dialogue n'en
   * propose pas. */
  meeting?: MeetingOptions;
  /** Envoi d'un événement par mail ; absent, la fiche ne le propose pas. */
  mail?: EventMailOptions;
}

/** Envoi d'un événement par mail depuis sa fiche. */
export interface EventMailOptions {
  /** L'envoi est possible (au moins un compte). */
  available: () => boolean;
  /** Ouvre un nouveau message portant l'événement `uid` de l'agenda
   * `calendar` en pièce jointe. */
  send: (calendar: number, uid: string) => Promise<void>;
}

/** Réunions organisées depuis le dialogue. */
export interface MeetingOptions {
  /** Lecture d'une adresse saisie et suggestions, par Rust. */
  api: Pick<Api, "parseRecipient" | "suggestContacts">;
  /** Compte proposé pour envoyer les invitations d'un événement de
   * l'agenda `calendar` ; `null` sans compte. */
  defaultSender: (calendar: number | null) => number | null;
  /** Langue de l'invitation (celle de l'interface). */
  locale: () => string;
  /** Voie d'envoi des invitations d'une réunion de l'agenda `calendar`
   * organisée par le compte `account`, décidée par Rust ; absente : par
   * mail. */
  invitationRoute?: (calendar: number, account: number) => Promise<InvitationRouteDto>;
}

/** Durée par défaut d'un nouvel événement, en minutes. */
export const DEFAULT_EVENT_MINUTES = 60;
/** Pas des créneaux de la grille, en minutes. */
export const SLOT_MINUTES = 30;
const MINUTES_PER_DAY = 1440;

const pad = (n: number): string => String(n).padStart(2, "0");

/** Heure `HH:MM` de `minutes` depuis minuit (0 à 1439). */
export function clockTime(minutes: number): string {
  return `${pad(Math.floor(minutes / 60))}:${pad(minutes % 60)}`;
}

/** Minutes depuis minuit d'une heure `HH:MM` (`null` si illisible). */
export function clockMinutes(time: string): number | null {
  const match = /^(\d{2}):(\d{2})/.exec(time);
  if (match === null) return null;
  const [h, mi] = [Number(match[1]), Number(match[2])];
  return h < 24 && mi < 60 ? h * 60 + mi : null;
}

/** Date et heure `minutes` après minuit du jour `day` (au-delà de minuit :
 * jours suivants). */
function shifted(day: string, minutes: number): { date: string; time: string } {
  const days = Math.floor(minutes / MINUTES_PER_DAY);
  return {
    date: addDays(day, days),
    time: clockTime(minutes - days * MINUTES_PER_DAY),
  };
}

function emptyForm(): EventForm {
  return {
    title: "",
    calendar: null,
    allDay: false,
    startDate: "",
    startTime: "",
    endDate: "",
    endTime: "",
    zone: "",
    endZone: "",
    location: "",
    description: "",
    conference: "",
    transparency: "busy",
    mail: null,
    repeat: emptyRepeat(),
    reminders: [],
    attendees: [],
    sender: null,
  };
}

/** Saisie d'un événement lu (fiche → dialogue). */
export function formOf(event: CalendarEventDto): EventForm {
  const times = event.times;
  const base = {
    title: event.title,
    calendar: event.calendar,
    location: event.location,
    description: event.description,
    conference: event.conference,
    transparency: event.transparency,
    mail: event.mail ?? null,
    repeat: repeatFormOf(
      event.repeat,
      times.kind === "all_day" ? times.first : times.start.slice(0, 10),
    ),
    reminders: event.reminders.map((r) => ({ ...r })),
    attendees: event.attendees.map((a) => ({ name: a.name, address: a.address })),
    sender: event.organizer_account,
  };
  if (times.kind === "all_day") {
    return {
      ...base,
      allDay: true,
      startDate: times.first,
      endDate: times.last,
      // Heures proposées si l'on décoche « Journée entière ».
      startTime: "09:00",
      endTime: "10:00",
      zone: "",
      endZone: "",
    };
  }
  return {
    ...base,
    allDay: false,
    startDate: times.start.slice(0, 10),
    startTime: times.start.slice(11, 16),
    endDate: times.end.slice(0, 10),
    endTime: times.end.slice(11, 16),
    zone: times.start_zone,
    endZone: times.end_zone,
  };
}

/** Heure murale saisie, lue pour Rust (qui la revalide). */
function wallOf(
  date: string,
  time: string,
): { date: ReturnType<typeof parseIsoDate>; hour: number; minute: number } {
  const minutes = clockMinutes(time) ?? 0;
  return { date: parseIsoDate(date), hour: Math.floor(minutes / 60), minute: minutes % 60 };
}

/** Brouillon envoyé à Rust ; lève `RangeError` sur une date illisible. */
export function draftOf(form: EventForm, userZone: string): EventDraftDto {
  const zone = form.zone || userZone;
  return {
    title: form.title,
    times: form.allDay
      ? {
          kind: "all_day",
          first: parseIsoDate(form.startDate),
          last: parseIsoDate(form.endDate),
        }
      : {
          kind: "timed",
          start: wallOf(form.startDate, form.startTime),
          start_zone: zone,
          end: wallOf(form.endDate, form.endTime),
          end_zone: form.endZone || zone,
        },
    location: form.location,
    description: form.description,
    conference: form.conference,
    transparency: form.transparency,
    mail: form.mail,
    repeat: repeatInputOf(form.repeat),
    reminders: form.reminders.map((r) => ({ ...r })),
  };
}

const LONG_DAY: Intl.DateTimeFormatOptions = {
  weekday: "long",
  day: "numeric",
  month: "long",
  year: "numeric",
};
const SHORT_DAY: Intl.DateTimeFormatOptions = { day: "numeric", month: "long", year: "numeric" };

/** Quand a lieu l'événement, en toutes lettres dans la langue `locale` :
 * jour et heures, ou bornes sur plusieurs jours ; journée entière. */
export function eventWhen(times: CalendarEventDto["times"], locale: string): string {
  if (times.kind === "all_day") {
    if (times.first === times.last) {
      return m.event_all_day_on({ day: formatDay(times.first, locale, LONG_DAY) });
    }
    return m.event_all_day_range({
      start: formatDay(times.first, locale, SHORT_DAY),
      end: formatDay(times.last, locale, SHORT_DAY),
    });
  }
  const [startDay, endDay] = [times.start.slice(0, 10), times.end.slice(0, 10)];
  if (startDay === endDay) {
    return m.event_timed({
      day: formatDay(startDay, locale, LONG_DAY),
      start: formatTime(times.start, locale),
      end: formatTime(times.end, locale),
    });
  }
  return m.event_timed_range({
    start: `${formatDay(startDay, locale, SHORT_DAY)} ${formatTime(times.start, locale)}`,
    end: `${formatDay(endDay, locale, SHORT_DAY)} ${formatTime(times.end, locale)}`,
  });
}

/** Quand a lieu l'événement saisi (création rapide) ; vide sans date. */
export function formWhen(form: EventForm, locale: string): string {
  if (form.startDate === "" || form.endDate === "") return "";
  try {
    return eventWhen(
      form.allDay
        ? { kind: "all_day", first: form.startDate, last: form.endDate }
        : {
            kind: "timed",
            start: `${form.startDate}T${form.startTime}:00`,
            start_zone: form.zone,
            end: `${form.endDate}T${form.endTime}:00`,
            end_zone: form.endZone,
          },
      locale,
    );
  } catch {
    return "";
  }
}

/** Fuseaux IANA proposés : ceux que connaît le système (la webview),
 * `UTC`, et ceux de `current` (l'événement, l'utilisateur), sans doublon,
 * triés. Rust revalide le fuseau choisi. */
export function timeZoneChoices(current: string[]): string[] {
  let known: string[] = [];
  try {
    known = Intl.supportedValuesOf("timeZone");
  } catch {
    // Webview sans la liste : seulement les fuseaux en cours.
  }
  return [...known, "UTC", ...current.filter((z) => z !== "")]
    .sort()
    .filter((zone, i, all) => i === 0 || all[i - 1] !== zone);
}

export class EventEditorState {
  readonly #api: EventEditorApi;
  readonly #options: EventEditorOptions;

  mode = $state<EditorMode>("closed");
  form = $state<EventForm>(emptyForm());
  /** Événement de la fiche (et celui qu'on modifie). */
  event = $state<CalendarEventDto | null>(null);
  /** Événement modifié par le dialogue ; `null` : création. */
  editing = $state<{ calendar: number; uid: string } | null>(null);
  /** La fiche demande confirmation de la suppression. */
  confirmingDelete = $state(false);
  busy = $state(false);
  error = $state<string | null>(null);
  /** Le mail d'origine de la fiche n'a pas été retrouvé (supprimé). */
  mailMissing = $state(false);
  /** Question « cet événement / celui-ci et les suivants / tous » posée
   * avant de modifier ou supprimer une occurrence. */
  readonly scope = new ScopeQuestion();
  /** Question « Prévenir les participants ? » d'une réunion organisée. */
  readonly notice = new NoticeQuestion();
  /** Adresses proposées pendant la saisie d'un invité. */
  attendeeSuggestions = $state<RecipientSuggestion[]>([]);
  /** Répétition saisie à l'ouverture du dialogue (pour savoir si elle a
   * changé). */
  #openedRepeat = "";
  /** Numéro de la dernière demande de suggestions d'invités. */
  #attendeeQuery = 0;
  /** Le serveur de l'agenda choisi envoie les invitations du compte qui
   * invite (le dialogue l'indique à la place de l'envoi par mail). */
  invitationsByServer = $state(false);
  /** Numéro de la dernière demande de voie d'envoi. */
  #routeQuery = 0;

  constructor(api: EventEditorApi, options: EventEditorOptions) {
    this.#api = api;
    this.#options = options;
  }

  /** L'événement de la fiche se modifie et se supprime (pas une
   * occurrence reçue sans sa série). */
  get canEdit(): boolean {
    return this.event?.editable === true;
  }

  /** Occurrence d'un événement répété ouverte dans la fiche : sa clé. */
  get occurrence(): EventTimeDto | null {
    const event = this.event;
    return event !== null && event.repeat.kind !== "never" ? event.occurrence : null;
  }

  /** Le dialogue propose d'inviter : nouvel événement, événement
   * personnel ou réunion organisée par l'un des comptes (pas une
   * occurrence seule, ni une invitation reçue). */
  get canInvite(): boolean {
    if (this.#options.meeting === undefined) return false;
    if (this.editing === null) return true;
    const event = this.event;
    return (
      event !== null &&
      this.occurrence === null &&
      (event.organizer === null || event.organizer_account !== null)
    );
  }

  /** Organisateur d'une invitation reçue (participants en lecture
   * seule) ; `null` sinon. */
  get organizerName(): string | null {
    const organizer = this.event?.organizer ?? null;
    if (this.editing === null || organizer === null || this.event?.organizer_account !== null) {
      return null;
    }
    return organizer.name || organizer.address;
  }

  /** Compte qui envoie les invitations : celui choisi, sinon celui
   * proposé d'après l'agenda ; `null` sans compte. */
  get sender(): number | null {
    return this.form.sender ?? this.#options.meeting?.defaultSender(this.form.calendar) ?? null;
  }

  /** Compte figé : réunion déjà organisée par ce compte. */
  get senderLocked(): boolean {
    return this.editing !== null && (this.event?.organizer_account ?? null) !== null;
  }

  /** Ajoute l'invité saisi, relu par Rust ; `false` s'il est refusé ou
   * déjà invité. */
  async addAttendee(raw: string): Promise<boolean> {
    const meeting = this.#options.meeting;
    if (meeting === undefined || raw.trim() === "") return false;
    let read: RecipientDto;
    try {
      read = await meeting.api.parseRecipient(raw);
    } catch {
      return false;
    }
    const address = read.address.toLowerCase();
    if (this.form.attendees.some((a) => a.address.toLowerCase() === address)) return false;
    this.form.attendees.push({ name: read.name, address: read.address });
    this.attendeeSuggestions = [];
    return true;
  }

  /** Relit la voie d'envoi des invitations pour l'agenda et le compte
   * choisis, quand il y a des invités ; sans réponse : par mail. Une
   * réponse périmée (choix changé entre-temps) est ignorée. */
  async refreshInvitationRoute(): Promise<void> {
    const ticket = ++this.#routeQuery;
    const route = this.#options.meeting?.invitationRoute;
    const calendar = this.form.calendar;
    const account = this.sender;
    if (
      route === undefined ||
      !this.canInvite ||
      this.form.attendees.length === 0 ||
      calendar === null ||
      account === null
    ) {
      this.invitationsByServer = false;
      return;
    }
    let byServer = false;
    try {
      byServer = (await route(calendar, account)) === "server";
    } catch {
      // Voie inconnue : la note de l'envoi par mail reste.
    }
    if (ticket === this.#routeQuery) this.invitationsByServer = byServer;
  }

  removeAttendee(index: number): void {
    this.form.attendees.splice(index, 1);
  }

  /** Suggestions pour la saisie `text`, du compte qui envoie ; une réponse
   * périmée (saisie poursuivie) est ignorée. */
  async queryAttendees(text: string): Promise<void> {
    const ticket = ++this.#attendeeQuery;
    const account = this.sender;
    const meeting = this.#options.meeting;
    if (meeting === undefined || account === null || text.trim() === "") {
      this.attendeeSuggestions = [];
      return;
    }
    let found: RecipientSuggestion[] = [];
    try {
      found = await meeting.api.suggestContacts(account, text);
    } catch {
      // Suggestions indisponibles : la saisie reste possible.
    }
    if (ticket === this.#attendeeQuery) this.attendeeSuggestions = found;
  }

  /** Réunion envoyée avec l'enregistrement : invités, compte et
   * invitation écrite dans la langue de l'interface ; `null` sans réunion
   * (aucun invité, ni avant ni maintenant ; invitation reçue ; occurrence
   * seule) ; `undefined` si aucun compte ne peut envoyer les invitations. */
  #meeting(): MeetingDto | null | undefined {
    const options = this.#options.meeting;
    if (options === undefined || !this.canInvite) return null;
    const before = this.editing === null ? 0 : (this.event?.attendees.length ?? 0);
    if (this.form.attendees.length === 0 && before === 0) return null;
    const account = this.sender;
    if (account === null) return undefined;
    const locale = options.locale();
    return {
      account,
      attendees: this.form.attendees.map((a) => ({ name: a.name, address: a.address })),
      subject: invitationSubject(this.form, locale),
      text: invitationText(this.form, locale),
    };
  }

  /** Choisit la répétition dans la liste « Répéter ». */
  setRepeatPreset(preset: RepeatPreset): void {
    this.form.repeat = withPreset(this.form.repeat, preset, this.form.startDate);
  }

  #start(prefill: Partial<EventForm> = {}): void {
    const zone = this.#options.zone();
    const form: EventForm = {
      ...emptyForm(),
      calendar: this.#options.defaultCalendar(),
      zone,
      endZone: zone,
      ...prefill,
    };
    if (prefill.reminders === undefined) {
      form.reminders = defaultReminders(this.#options.defaultReminder?.() ?? null, form.allDay);
    }
    this.form = form;
    this.event = null;
    this.editing = null;
    this.confirmingDelete = false;
    this.error = null;
  }

  #timed(day: string, minutes: number): Partial<EventForm> {
    const end = shifted(day, minutes + DEFAULT_EVENT_MINUTES);
    return {
      allDay: false,
      startDate: day,
      startTime: clockTime(minutes),
      endDate: end.date,
      endTime: end.time,
    };
  }

  /** Création rapide sur le créneau du jour `day` qui contient `minutes`
   * (depuis minuit) : début au pas de la grille, une heure. */
  quickCreate(day: string, minutes: number): void {
    const slot = Math.floor(Math.min(Math.max(minutes, 0), MINUTES_PER_DAY - 1) / SLOT_MINUTES);
    this.#start(this.#timed(day, slot * SLOT_MINUTES));
    this.mode = "quick";
  }

  /** Création rapide d'une journée entière (bandeau du jour `day`). */
  quickCreateAllDay(day: string): void {
    this.#start({
      ...this.#timed(day, 9 * 60),
      allDay: true,
      startDate: day,
      endDate: day,
    });
    this.mode = "quick";
  }

  /** Dialogue d'un nouvel événement le jour `day`, à l'heure pleine qui
   * suit `minutes` (l'heure actuelle) ; `prefill` pré-remplit la saisie
   * (création depuis un mail). */
  newEvent(day: string, minutes: number, prefill: Partial<EventForm> = {}): void {
    const next = Math.min(Math.floor(minutes / 60) + 1, 23) * 60;
    this.#start({ ...this.#timed(day, next), ...prefill });
    this.mode = "edit";
  }

  /** De la création rapide au dialogue complet, saisie gardée. */
  moreOptions(): void {
    this.error = null;
    this.mode = "edit";
  }

  /** Change le début ; la fin suit, durée gardée. */
  setStart(date: string, time: string): void {
    const form = this.form;
    const startMinutes = clockMinutes(form.startTime) ?? 0;
    const endMinutes = clockMinutes(form.endTime) ?? startMinutes;
    const minutes = clockMinutes(time) ?? startMinutes;
    let days: number;
    try {
      days = Math.max(daysBetween(form.startDate, form.endDate), 0);
      parseIsoDate(date);
    } catch {
      // Date en cours de saisie : la fin ne suit pas.
      form.startDate = date;
      form.startTime = clockTime(minutes);
      return;
    }
    form.startDate = date;
    form.startTime = clockTime(minutes);
    if (form.allDay) {
      form.endDate = addDays(date, days);
      return;
    }
    const duration = Math.max(days * MINUTES_PER_DAY + endMinutes - startMinutes, 0);
    const end = shifted(date, minutes + duration);
    form.endDate = end.date;
    form.endTime = end.time;
  }

  /** Règle la réunion sur le créneau `slot` (heures murales du fuseau de
   * l'utilisateur, `AAAA-MM-JJTHH:MM:SS`), choisi parmi les créneaux
   * libres proposés. */
  setSlot(slot: { start: string; end: string }): void {
    const form = this.form;
    const zone = this.#options.zone();
    form.allDay = false;
    form.startDate = slot.start.slice(0, 10);
    form.startTime = slot.start.slice(11, 16);
    form.endDate = slot.end.slice(0, 10);
    form.endTime = slot.end.slice(11, 16);
    form.zone = zone;
    form.endZone = zone;
  }

  /** Ajoute le premier rappel proposé pas encore pris (au plus dix). */
  addReminder(): void {
    const next = nextReminder(this.form.allDay, this.form.reminders);
    if (next !== null && this.form.reminders.length < MAX_REMINDERS) {
      this.form.reminders.push(next);
    }
  }

  /** Remplace le rappel `index` par celui de la clé de choix `key`. */
  setReminder(index: number, key: string): void {
    const reminder = reminderOfKey(key);
    if (reminder !== null && index >= 0 && index < this.form.reminders.length) {
      this.form.reminders[index] = reminder;
    }
  }

  removeReminder(index: number): void {
    this.form.reminders.splice(index, 1);
  }

  /** Ouvre la fiche de l'événement `uid` de l'agenda `calendar` ; pour un
   * événement répété, l'occurrence de clé `occurrence` (son
   * `recurrence_id`), à sa date. */
  async show(calendar: number, uid: string, occurrence: EventTimeDto | null = null): Promise<void> {
    this.error = null;
    this.confirmingDelete = false;
    this.mailMissing = false;
    const zone = this.#options.zone();
    try {
      this.event =
        occurrence === null
          ? await this.#api.getCalendarEvent(calendar, uid, zone)
          : await this.#api.getCalendarOccurrence(calendar, uid, occurrence, zone);
      this.mode = "details";
    } catch (e) {
      // La fiche s'ouvre sur l'erreur seule (événement supprimé ailleurs).
      this.event = null;
      this.mode = "details";
      this.error = errorText(e);
    }
  }

  /** De la fiche au dialogue, valeurs lues. Lecture seule : rien. */
  edit(): void {
    const event = this.event;
    if (event === null || !event.editable) return;
    this.form = formOf(event);
    if (this.form.zone === "") {
      this.form.zone = this.#options.zone();
      this.form.endZone = this.form.zone;
    }
    this.#openedRepeat = JSON.stringify(repeatInputOf(this.form.repeat));
    this.editing = { calendar: event.calendar, uid: event.uid };
    this.confirmingDelete = false;
    this.error = null;
    this.mode = "edit";
  }

  /** Langue des messages envoyés : celle de l'interface. */
  #locale(): string {
    return this.#options.meeting?.locale() ?? getLocale();
  }

  /** Bouton Supprimer de la fiche : confirmation ; pour une occurrence la
   * question de portée, pour une réunion organisée la question « Prévenir
   * les participants ? » (qui valent confirmation). */
  askDelete(): void {
    if (!this.canEdit) return;
    // La question « Prévenir les participants ? » vaut confirmation.
    if (this.occurrence !== null || notifiable(this.event)) void this.remove();
    else this.confirmingDelete = true;
  }

  cancelDelete(): void {
    this.confirmingDelete = false;
  }

  /** Portées proposées pour enregistrer l'occurrence : sans « cet
   * événement » si la répétition ou l'agenda changent (toute la série). */
  #editScopes(target: number): EditScope[] {
    const editing = this.editing;
    let repeat = "";
    try {
      repeat = JSON.stringify(repeatInputOf(this.form.repeat));
    } catch {
      // Date de fin illisible : la répétition a changé.
    }
    const whole = repeat !== this.#openedRepeat || editing?.calendar !== target;
    return whole ? ["following", "all"] : ["this", "following", "all"];
  }

  /** Enregistre la création ou la modification ; ferme et relit la
   * grille si Rust l'accepte, sinon garde la saisie et affiche le refus.
   * Une occurrence demande d'abord la portée (annulée : rien). */
  async save(): Promise<boolean> {
    if (this.busy) return false;
    const calendar = this.form.calendar;
    if (calendar === null) {
      this.error = m.event_no_calendar();
      return false;
    }
    let draft: EventDraftDto;
    try {
      draft = draftOf(this.form, this.#options.zone());
    } catch {
      this.error = m.event_invalid_date();
      return false;
    }
    const editing = this.editing;
    const occurrence = editing === null ? null : this.occurrence;
    const meeting = this.#meeting();
    if (meeting === undefined) {
      this.error = m.event_no_sender();
      return false;
    }
    let scope: EditScope | null = null;
    if (occurrence !== null) {
      scope = await this.scope.ask("edit", this.#editScopes(calendar));
      if (scope === null) return false;
    }
    let notice: AttendeeNoticeDto | null = null;
    if (editing !== null && notifiable(this.event)) {
      const choice = await this.notice.ask("edit");
      if (choice === null) return false;
      if (choice === "send") notice = noticeOf(this.form, this.#locale());
    }
    this.busy = true;
    this.error = null;
    try {
      if (editing === null && meeting !== null)
        await this.#api.createCalendarEvent(calendar, draft, meeting);
      else if (editing === null) await this.#api.createCalendarEvent(calendar, draft);
      else if (occurrence !== null && scope !== null && notice !== null)
        await this.#api.updateCalendarOccurrence(
          editing.calendar,
          editing.uid,
          { occurrence, scope },
          calendar,
          this.#options.zone(),
          draft,
          notice,
        );
      else if (occurrence !== null && scope !== null)
        await this.#api.updateCalendarOccurrence(
          editing.calendar,
          editing.uid,
          { occurrence, scope },
          calendar,
          this.#options.zone(),
          draft,
        );
      else if (notice !== null)
        await this.#api.updateCalendarEvent(
          editing.calendar,
          editing.uid,
          calendar,
          draft,
          meeting,
          notice,
        );
      else if (meeting !== null)
        await this.#api.updateCalendarEvent(
          editing.calendar,
          editing.uid,
          calendar,
          draft,
          meeting,
        );
      else await this.#api.updateCalendarEvent(editing.calendar, editing.uid, calendar, draft);
      this.close();
      await this.#options.onSaved();
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /** Supprime l'événement de la fiche, après confirmation ; une
   * occurrence, après la question de portée (annulée : rien). */
  async remove(): Promise<boolean> {
    const event = this.event;
    if (event === null || !event.editable || this.busy) return false;
    const occurrence = this.occurrence;
    let scope: EditScope | null = null;
    if (occurrence !== null) {
      scope = await this.scope.ask("delete");
      if (scope === null) return false;
    }
    let notice: AttendeeNoticeDto | null = null;
    if (notifiable(event)) {
      const choice = await this.notice.ask("delete");
      if (choice === null) return false;
      if (choice === "send") notice = noticeOf(formOf(event), this.#locale());
    }
    this.busy = true;
    this.error = null;
    try {
      if (occurrence !== null && scope !== null && notice !== null)
        await this.#api.deleteCalendarOccurrence(
          event.calendar,
          event.uid,
          { occurrence, scope },
          notice,
        );
      else if (occurrence !== null && scope !== null)
        await this.#api.deleteCalendarOccurrence(event.calendar, event.uid, {
          occurrence,
          scope,
        });
      else if (notice !== null)
        await this.#api.deleteCalendarEvent(event.calendar, event.uid, notice);
      else await this.#api.deleteCalendarEvent(event.calendar, event.uid);
      this.close();
      await this.#options.onSaved();
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /** Rouvre le mail d'origine de la fiche dans le courrier (la fiche se
   * ferme) ; s'il n'est plus là, la fiche le signale, sans erreur. */
  async openOriginalMail(): Promise<void> {
    const link = this.event?.mail ?? null;
    const open = this.#options.openMail;
    if (link === null || open === undefined) return;
    this.error = null;
    try {
      if (await open(link)) this.close();
      else this.mailMissing = true;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Ouvre un lien de l'événement (visio, adresse) dans le navigateur du
   * système ; Rust le revalide. */
  async openLink(url: string): Promise<void> {
    try {
      await this.#api.openExternal(url);
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** La fiche propose d'envoyer l'événement par mail. */
  get canMail(): boolean {
    return this.event !== null && this.#options.mail?.available() === true;
  }

  /** Ouvre un nouveau message portant l'événement de la fiche en pièce
   * jointe (la fiche se ferme) ; un refus reste affiché dans la fiche. */
  async sendByMail(): Promise<void> {
    const event = this.event;
    const mail = this.#options.mail;
    if (event === null || mail === undefined || this.busy) return;
    this.busy = true;
    this.error = null;
    try {
      await mail.send(event.calendar, event.uid);
      this.close();
    } catch (e) {
      this.error = errorText(e);
    } finally {
      this.busy = false;
    }
  }

  close(): void {
    this.mode = "closed";
    this.event = null;
    this.editing = null;
    this.confirmingDelete = false;
    this.error = null;
    this.mailMissing = false;
  }
}

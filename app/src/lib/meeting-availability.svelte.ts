// Disponibilités d'une réunion (runes Svelte 5) : demandées à Rust pour
// la semaine qui commence le jour de la réunion, puis présentées en un
// bandeau par personne (vous, puis chaque participant) pour le jour de la
// réunion, et en créneaux libres proposés. Rust décide de tout (ce qui
// occupe, heures de travail, créneaux, serveur interrogé) ; ici, seulement
// la mise en page et les textes, dont celui du mail « Mes disponibilités ».
// Les heures reçues sont des heures murales du fuseau de l'utilisateur
// (`AAAA-MM-JJTHH:MM:SS`).

import type { Api, AvailabilityDto, AvailabilitySourceDto, TimeSlotDto } from "./ipc/api";
import { clockMinutes, type EventForm } from "./event-editor.svelte";
import { daysBetween, parseIsoDate } from "./calendar-dates";
import { formatDay, formatTime } from "./calendar-format";
import { errorText } from "./errors";
import { m } from "./paraglide/messages.js";

/** Jours examinés, à partir du jour de la réunion. */
export const AVAILABILITY_DAYS = 7;
/** Durée prise pour une journée entière ou une saisie incomplète. */
const DEFAULT_MINUTES = 60;
/** Durée d'une réunion, en minutes, bornée comme en Rust. */
const MIN_MINUTES = 5;
const MAX_MINUTES = 600;
/** Heures affichées par le bandeau : de 8 h à 19 h. */
export const BAND_FROM_MINUTES = 8 * 60;
export const BAND_TO_MINUTES = 19 * 60;
const MINUTES_PER_DAY = 1440;

export type AvailabilityApi = Pick<Api, "calendarAvailability">;

/** Période occupée dans le bandeau, en pourcentage de sa largeur. */
export interface BusyBlock {
  left: number;
  width: number;
  /** Heures de début et de fin de la période (infobulle). */
  start: string;
  end: string;
}

/** Une rangée du bandeau : vous, ou un participant. */
export interface AvailabilityRow {
  label: string;
  /** Disponibilités connues ; sinon, la rangée l'indique. */
  known: boolean;
  blocks: BusyBlock[];
}

/** Durée de la réunion saisie, en minutes (de 5 à 600) ; une heure pour
 * une journée entière ou une fin illisible ou avant le début. */
export function meetingMinutes(form: EventForm): number {
  const start = clockMinutes(form.startTime);
  const end = clockMinutes(form.endTime);
  if (form.allDay || start === null || end === null) return DEFAULT_MINUTES;
  let days: number;
  try {
    days = daysBetween(form.startDate, form.endDate);
  } catch {
    return DEFAULT_MINUTES;
  }
  const minutes = days * MINUTES_PER_DAY + end - start;
  if (minutes <= 0) return DEFAULT_MINUTES;
  return Math.min(Math.max(minutes, MIN_MINUTES), MAX_MINUTES);
}

/** Minutes depuis minuit du jour `day` d'une heure murale (négatives la
 * veille, au-delà de 1440 le lendemain). */
function minutesFrom(day: string, local: string): number {
  const days = daysBetween(day, local.slice(0, 10));
  return days * MINUTES_PER_DAY + (clockMinutes(local.slice(11, 16)) ?? 0);
}

/** Périodes `slots` qui recoupent les heures du bandeau du jour `day`,
 * placées en pourcentage (de 8 h à 19 h). */
export function busyBlocks(slots: TimeSlotDto[], day: string): BusyBlock[] {
  const span = BAND_TO_MINUTES - BAND_FROM_MINUTES;
  const blocks: BusyBlock[] = [];
  for (const slot of slots) {
    let start: number;
    let end: number;
    try {
      start = Math.max(minutesFrom(day, slot.start), BAND_FROM_MINUTES);
      end = Math.min(minutesFrom(day, slot.end), BAND_TO_MINUTES);
    } catch {
      continue;
    }
    if (end <= start) continue;
    blocks.push({
      left: ((start - BAND_FROM_MINUTES) / span) * 100,
      width: ((end - start) / span) * 100,
      start: slot.start,
      end: slot.end,
    });
  }
  return blocks;
}

/** Libellé d'un créneau : jour, heure de début et de fin. */
export function slotLabel(slot: TimeSlotDto, locale: string): string {
  return m.availability_slot({
    day: formatDay(slot.start.slice(0, 10), locale, {
      weekday: "long",
      day: "numeric",
      month: "long",
    }),
    start: formatTime(slot.start, locale),
    end: formatTime(slot.end, locale),
  });
}

/** Ce que l'utilisateur doit savoir d'où viennent les disponibilités ;
 * `null` quand le serveur a répondu ou qu'il n'y a personne à interroger. */
export function sourceNotice(source: AvailabilitySourceDto): string | null {
  switch (source) {
    case "not_linked":
      return m.availability_not_linked();
    case "not_supported":
      return m.availability_not_supported();
    case "unavailable":
      return m.availability_unavailable();
    default:
      return null;
  }
}

/** Mail « Mes disponibilités » : sujet et texte, un jour par ligne avec
 * ses moments libres, puis le fuseau des heures s'il est donné. */
export function availabilityMail(
  free: TimeSlotDto[],
  locale: string,
  zone = "",
): { subject: string; text: string } {
  // Dates « AAAA-MM-JJ » : clés non numériques, gardées dans l'ordre.
  const days: Record<string, string[]> = {};
  for (const slot of free) {
    const day = slot.start.slice(0, 10);
    const range = m.availability_mail_range({
      start: formatTime(slot.start, locale),
      end: formatTime(slot.end, locale),
    });
    days[day] = [...(days[day] ?? []), range];
  }
  const lines: string[] = [];
  const entries = Object.entries(days);
  if (entries.length === 0) {
    lines.push(m.availability_mail_none());
  } else {
    lines.push(m.availability_mail_intro(), "");
    for (const [day, ranges] of entries) {
      const label = formatDay(day, locale, { weekday: "long", day: "numeric", month: "long" });
      lines.push(m.availability_mail_line({ day: label, times: ranges.join(", ") }));
    }
    if (zone !== "") lines.push("", m.availability_mail_zone({ zone }));
  }
  return { subject: m.availability_mail_subject(), text: lines.join("\n") };
}

/** Disponibilités demandées depuis le dialogue d'une réunion. */
export class MeetingAvailability {
  readonly #api: AvailabilityApi;
  readonly #zone: () => string;
  /** Dernière réponse ; `null` avant la première ou après un échec. */
  result = $state<AvailabilityDto | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** Numéro de la dernière demande : une réponse plus ancienne est
   * ignorée. */
  #ticket = 0;

  constructor(api: AvailabilityApi, zone: () => string) {
    this.#api = api;
    this.#zone = zone;
  }

  /** Demande les disponibilités de la réunion saisie `form` (participants,
   * durée), sur la semaine qui commence le jour de la réunion, pour le
   * compte `account` qui organise. Rien si la date est illisible. */
  async load(
    form: EventForm,
    account: number | null,
    exclude: string | null = null,
  ): Promise<void> {
    let first;
    try {
      first = parseIsoDate(form.startDate);
    } catch {
      return;
    }
    const ticket = ++this.#ticket;
    this.loading = true;
    this.error = null;
    try {
      const result = await this.#api.calendarAvailability({
        first,
        days: AVAILABILITY_DAYS,
        zone: this.#zone(),
        minutes: meetingMinutes(form),
        account,
        attendees: form.attendees.map((a) => a.address),
        exclude,
      });
      if (ticket === this.#ticket) this.result = result;
    } catch (e) {
      if (ticket === this.#ticket) {
        this.result = null;
        this.error = errorText(e);
      }
    } finally {
      if (ticket === this.#ticket) this.loading = false;
    }
  }

  /** Oublie la dernière réponse (dialogue refermé). */
  reset(): void {
    this.#ticket++;
    this.result = null;
    this.error = null;
    this.loading = false;
  }

  /** Rangées du bandeau du jour `day` : vous, puis chaque participant. */
  rows(day: string): AvailabilityRow[] {
    const result = this.result;
    if (result === null) return [];
    return [
      { label: m.availability_you(), known: true, blocks: busyBlocks(result.own, day) },
      ...result.attendees.map((a) => ({
        label: a.address,
        known: a.busy !== null,
        blocks: a.busy === null ? [] : busyBlocks(a.busy, day),
      })),
    ];
  }
}

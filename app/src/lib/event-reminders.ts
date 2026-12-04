// Rappels d'un événement (ADR-018), côté présentation : choix proposés
// dans le dialogue, libellés, rappel par défaut d'un nouvel événement.
// Rust revalide chaque rappel (au plus dix, quatre semaines au plus).

import type { ReminderDto } from "./ipc/api";
import { formatTime } from "./calendar-format";
import { m } from "./paraglide/messages.js";
import { getLocale } from "./paraglide/runtime.js";

/** Saisie dont le champ « Rappels » règle les rappels : celle d'un
 * événement, ou celle d'une tâche (décalages depuis son échéance). */
export interface ReminderEditor {
  /** Point de départ des décalages ; le début d'un événement sinon. */
  readonly anchor?: ReminderAnchor;
  readonly form: { allDay: boolean; reminders: ReminderDto[] };
  addReminder(): void;
  setReminder(index: number, key: string): void;
  removeReminder(index: number): void;
}

/** Point de départ des décalages : le début d'un événement, ou
 * l'échéance d'une tâche (`RELATED=END`). */
export type ReminderAnchor = "start" | "due";

/** Rappels au plus par événement (borne du domaine). */
export const MAX_REMINDERS = 10;

const MINUTE = 60;
const HOUR = 3600;
const DAY = 86400;
const WEEK = 7 * DAY;

/** Minutes avant le début proposées pour un événement à l'heure. */
const TIMED_MINUTES = [0, 5, 10, 15, 30, 60, 120, 1440, 2880, 10080];
/** Décalages proposés pour une journée entière (depuis minuit du jour) :
 * le jour même, la veille, deux jours et une semaine avant, à 9 h. */
const ALL_DAY_SECONDS = [9 * HOUR, 9 * HOUR - DAY, 9 * HOUR - 2 * DAY, 9 * HOUR - WEEK];

const relative = (seconds: number, fromEnd = false): ReminderDto => ({
  kind: "relative",
  seconds,
  from_end: fromEnd,
});

/** Clé d'un rappel dans une liste de choix. */
export function reminderKey(reminder: ReminderDto): string {
  return reminder.kind === "relative"
    ? `r:${reminder.seconds}:${reminder.from_end ? 1 : 0}`
    : `a:${reminder.utc}`;
}

/** Rappel d'une clé de choix ; `null` si illisible. */
export function reminderOfKey(key: string): ReminderDto | null {
  const absolute = /^a:(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})$/.exec(key);
  if (absolute !== null) return { kind: "absolute", utc: absolute[1] ?? "" };
  const match = /^r:(-?\d+):([01])$/.exec(key);
  if (match === null) return null;
  return relative(Number(match[1]), match[2] === "1");
}

/** Rappel `minutes` minutes avant le début. */
export function beforeStart(minutes: number): ReminderDto {
  return relative(minutes === 0 ? 0 : -minutes * MINUTE);
}

/** Choix proposés pour un événement (à l'heure, ou journée entière) ;
 * les rappels en cours hors de la liste y sont ajoutés, pour rester
 * affichés. */
export function reminderChoices(
  allDay: boolean,
  current: ReminderDto[],
  anchor: ReminderAnchor = "start",
): ReminderDto[] {
  const due = anchor === "due";
  const offered = allDay
    ? ALL_DAY_SECONDS.map((seconds) => relative(seconds, due))
    : TIMED_MINUTES.map((minutes) => relative(minutes === 0 ? 0 : -minutes * MINUTE, due));
  const keys = new Set(offered.map(reminderKey));
  for (const reminder of current) {
    const key = reminderKey(reminder);
    if (!keys.has(key)) {
      keys.add(key);
      offered.push(reminder);
    }
  }
  return offered;
}

/** Durée écrite en toutes lettres : semaines, jours, heures ou minutes
 * si elle en est un multiple, sinon secondes. */
function duration(seconds: number): string {
  const unit = (size: number, one: () => string, many: (p: { count: number }) => string) => {
    const count = seconds / size;
    return count === 1 ? one() : many({ count });
  };
  if (seconds % WEEK === 0) return unit(WEEK, m.reminder_week_one, m.reminder_weeks);
  if (seconds % DAY === 0) return unit(DAY, m.reminder_day_one, m.reminder_days);
  if (seconds % HOUR === 0 && seconds < DAY) {
    return unit(HOUR, m.reminder_hour_one, m.reminder_hours);
  }
  if (seconds % MINUTE === 0) return unit(MINUTE, m.reminder_minute_one, m.reminder_minutes);
  return m.reminder_seconds({ count: seconds });
}

/** Heure `HH:MM` (secondes depuis minuit) dans la langue active. */
function clock(seconds: number): string {
  const h = String(Math.floor(seconds / HOUR)).padStart(2, "0");
  const mi = String(Math.floor((seconds % HOUR) / MINUTE)).padStart(2, "0");
  return formatTime(`2000-01-01T${h}:${mi}:00`, getLocale());
}

/** Libellé d'un rappel, dans la langue active. */
export function reminderLabel(
  reminder: ReminderDto,
  allDay: boolean,
  anchor: ReminderAnchor = "start",
): string {
  if (reminder.kind === "absolute") {
    const when = new Date(`${reminder.utc}Z`);
    const text = Number.isNaN(when.getTime())
      ? reminder.utc
      : new Intl.DateTimeFormat(getLocale(), { dateStyle: "long", timeStyle: "short" }).format(
          when,
        );
    return m.reminder_absolute({ when: text });
  }
  const { seconds, from_end: fromEnd } = reminder;
  // L'échéance d'une tâche est son seul point de départ : un décalage
  // se lit comme depuis le début d'un événement.
  const due = anchor === "due" && fromEnd;
  if (allDay && (due || !fromEnd) && seconds < DAY) {
    if (seconds >= 0) return m.reminder_same_day_at({ time: clock(seconds) });
    const days = Math.ceil(-seconds / DAY);
    const time = clock(seconds + days * DAY);
    return days === 1
      ? m.reminder_day_before_at({ time })
      : m.reminder_days_before_at({ count: days, time });
  }
  if (seconds === 0) {
    if (due) return m.reminder_at_due();
    return fromEnd ? m.reminder_at_end() : m.reminder_at_start();
  }
  const text = duration(Math.abs(seconds));
  if (due) {
    return seconds < 0
      ? m.reminder_before({ duration: text })
      : m.reminder_after_due({ duration: text });
  }
  if (fromEnd) {
    return seconds < 0
      ? m.reminder_before_end({ duration: text })
      : m.reminder_after_end({ duration: text });
  }
  return seconds < 0
    ? m.reminder_before({ duration: text })
    : m.reminder_after_start({ duration: text });
}

/** Rappels d'un nouvel événement : le rappel par défaut des réglages
 * (minutes avant le début) pour un événement à l'heure ; aucun pour une
 * journée entière ou sans réglage. */
export function defaultReminders(minutes: number | null, allDay: boolean): ReminderDto[] {
  return minutes === null || allDay ? [] : [beforeStart(minutes)];
}

/** Rappel à ajouter : le premier choix pas encore pris ; `null` à la
 * borne ou quand tous les choix sont pris. */
export function nextReminder(
  allDay: boolean,
  current: ReminderDto[],
  anchor: ReminderAnchor = "start",
): ReminderDto | null {
  if (current.length >= MAX_REMINDERS) return null;
  const taken = new Set(current.map(reminderKey));
  return reminderChoices(allDay, [], anchor).find((r) => !taken.has(reminderKey(r))) ?? null;
}

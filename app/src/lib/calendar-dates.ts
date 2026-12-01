// Dates civiles de l'agenda (sans fuseau), écrites `AAAA-MM-JJ` : jours
// affichés, semaines, grille du mini-calendrier. Calcul pur, sur le
// calendrier seul (UTC, sans heure d'été) : les instants sont convertis
// en heures murales par Rust, dans le fuseau de l'utilisateur (ADR-018).

import type { CivilDateDto } from "./ipc/bindings";

/** Jour de la semaine : 1 lundi … 7 dimanche (ISO 8601). */
export type Weekday = 1 | 2 | 3 | 4 | 5 | 6 | 7;

const DAY_MS = 86_400_000;

const pad = (n: number, width = 2): string => String(n).padStart(width, "0");

/** Date `AAAA-MM-JJ` lue ; lève si elle n'existe pas. */
export function parseIsoDate(iso: string): CivilDateDto {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (match === null) throw new RangeError(`date invalide : ${iso}`);
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const check = new Date(Date.UTC(year, month - 1, day));
  if (check.getUTCMonth() !== month - 1 || check.getUTCDate() !== day) {
    throw new RangeError(`date invalide : ${iso}`);
  }
  return { year, month, day };
}

export function isoDate(date: CivilDateDto): string {
  return `${pad(date.year, 4)}-${pad(date.month)}-${pad(date.day)}`;
}

/** Jour (UTC à minuit) d'une date civile, en millisecondes. */
function utcDay(iso: string): number {
  const { year, month, day } = parseIsoDate(iso);
  const date = new Date(0);
  date.setUTCFullYear(year, month - 1, day);
  return date.getTime();
}

function fromUtcDay(ms: number): string {
  const d = new Date(ms);
  return isoDate({ year: d.getUTCFullYear(), month: d.getUTCMonth() + 1, day: d.getUTCDate() });
}

/** Date civile d'un instant dans le fuseau du système (« aujourd'hui »). */
export function civilDate(instant: Date): string {
  return isoDate({
    year: instant.getFullYear(),
    month: instant.getMonth() + 1,
    day: instant.getDate(),
  });
}

export function addDays(iso: string, days: number): string {
  return fromUtcDay(utcDay(iso) + days * DAY_MS);
}

/** Jours de `from` à `to` (négatif si `to` est avant). */
export function daysBetween(from: string, to: string): number {
  return Math.round((utcDay(to) - utcDay(from)) / DAY_MS);
}

/** Premier jour du mois de `iso`. */
export function startOfMonth(iso: string): string {
  const { year, month } = parseIsoDate(iso);
  return isoDate({ year, month, day: 1 });
}

/** Premier jour du mois situé `months` mois après celui de `iso`. */
export function addMonths(iso: string, months: number): string {
  const { year, month } = parseIsoDate(iso);
  const index = year * 12 + (month - 1) + months;
  return isoDate({ year: Math.floor(index / 12), month: (((index % 12) + 12) % 12) + 1, day: 1 });
}

export function weekdayOf(iso: string): Weekday {
  const sunday0 = new Date(utcDay(iso)).getUTCDay();
  return (sunday0 === 0 ? 7 : sunday0) as Weekday;
}

/** Premier jour de la semaine de `iso`, qui commence le jour `first`. */
export function startOfWeek(iso: string, first: Weekday): string {
  const back = (weekdayOf(iso) - first + 7) % 7;
  return addDays(iso, -back);
}

/** Pays où la semaine commence le dimanche (repli quand `Intl` ne le dit
 * pas) ; ailleurs, le lundi. */
const SUNDAY_REGIONS = new Set(["US", "CA", "JP", "BR", "MX", "IL", "PH", "KR", "TW", "HK", "IN"]);

/** Premier jour de la semaine d'une langue (`fr` : lundi, `en` : celui
 * des États-Unis, dimanche). */
export function firstDayOfWeek(locale: string): Weekday {
  try {
    const intl = new Intl.Locale(locale).maximize() as Intl.Locale & {
      getWeekInfo?: () => { firstDay: number };
      weekInfo?: { firstDay: number };
    };
    const info = intl.getWeekInfo?.() ?? intl.weekInfo;
    if (info !== undefined && info.firstDay >= 1 && info.firstDay <= 7) {
      return info.firstDay as Weekday;
    }
    return SUNDAY_REGIONS.has(intl.region ?? "") ? 7 : 1;
  } catch {
    return 1;
  }
}

/** Grille du mois de `month` : six semaines complètes qui commencent le
 * jour `first`. */
export function monthGrid(month: string, first: Weekday): string[][] {
  const start = startOfWeek(startOfMonth(month), first);
  return Array.from({ length: 6 }, (_, week) =>
    Array.from({ length: 7 }, (_, day) => addDays(start, week * 7 + day)),
  );
}

/** Minutes depuis minuit d'une heure murale `AAAA-MM-JJTHH:MM:SS`. */
export function minutesOfDay(local: string): number {
  const match = /T(\d{2}):(\d{2})/.exec(local);
  if (match === null) return 0;
  return Number(match[1]) * 60 + Number(match[2]);
}

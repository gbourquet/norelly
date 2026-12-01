// Textes de l'agenda dans la langue active : heures (sur 12 ou 24 heures
// selon la langue), jours, titre de la période ; fuseau et horloge du
// système. Les heures murales reçues de Rust sont déjà dans le fuseau de
// l'utilisateur : elles sont écrites telles quelles (lues en UTC).

import { m } from "./paraglide/messages.js";
import { isLocale } from "./paraglide/runtime.js";
import { parseIsoDate } from "./calendar-dates";

/** Horloge du système. */
export function systemClock(): Date {
  return new Date();
}

/** Fuseau IANA du système (celui de la webview). */
export function systemTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
}

/** Instant d'une heure murale, lu comme une date UTC pour `Intl` (les
 * heures sont déjà dans le fuseau de l'utilisateur). */
function wall(local: string): Date {
  const date = parseIsoDate(local.slice(0, 10));
  const [h, m] = [Number(local.slice(11, 13)) || 0, Number(local.slice(14, 16)) || 0];
  const d = new Date(0);
  d.setUTCFullYear(date.year, date.month - 1, date.day);
  d.setUTCHours(h, m, 0, 0);
  return d;
}

/** L'heure s'écrit sur 12 heures dans cette langue (anglais). */
function twelveHours(locale: string): boolean {
  const cycle = new Intl.DateTimeFormat(locale, { hour: "numeric" }).resolvedOptions().hourCycle;
  return cycle === "h11" || cycle === "h12";
}

/** Heure d'une heure murale `AAAA-MM-JJTHH:MM:SS`, au format de la langue. */
export function formatTime(local: string, locale: string): string {
  return new Intl.DateTimeFormat(locale, {
    hour: "numeric",
    minute: "2-digit",
    timeZone: "UTC",
  }).format(wall(local));
}

/** Libellé d'une heure pleine de la grille. */
export function formatHour(hour: number, locale: string): string {
  const options: Intl.DateTimeFormatOptions = twelveHours(locale)
    ? { hour: "numeric", timeZone: "UTC" }
    : { hour: "2-digit", minute: "2-digit", timeZone: "UTC" };
  return new Intl.DateTimeFormat(locale, options).format(new Date(Date.UTC(2000, 0, 1, hour, 0)));
}

/** Le mois est écrit en lettres (« décembre », « déc. »). */
function monthInWords(options: Intl.DateTimeFormatOptions): boolean {
  return options.month === "long" || options.month === "short" || options.month === "narrow";
}

/** Assemble les morceaux d'une date : le premier du mois suit l'usage de
 * la langue quand le mois est en lettres (« 1er décembre » en français),
 * le chiffre seul d'une pastille ou d'une case reste « 1 ». */
function joinParts(
  parts: Intl.DateTimeFormatPart[],
  locale: string,
  options: Intl.DateTimeFormatOptions,
): string {
  const ordinal = monthInWords(options);
  return parts
    .map((part) =>
      ordinal && part.type === "day" && Number(part.value) === 1
        ? m.calendar_first_of_month({}, isLocale(locale) ? { locale } : {})
        : part.value,
    )
    .join("");
}

/** Date `AAAA-MM-JJ` écrite dans la langue (`options` d'`Intl`). */
export function formatDay(
  day: string,
  locale: string,
  options: Intl.DateTimeFormatOptions,
): string {
  const format = new Intl.DateTimeFormat(locale, { ...options, timeZone: "UTC" });
  return joinParts(format.formatToParts(wall(`${day}T00:00:00`)), locale, options);
}

/** Libellé d'un jour du planning : jour de la semaine et date
 * (« mardi 1er décembre », « Tuesday, December 1 ») ; l'année n'est
 * écrite que pour un jour d'une autre année que celle d'aujourd'hui. */
export function formatDayHeading(day: string, today: string, locale: string): string {
  const options: Intl.DateTimeFormatOptions = { weekday: "long", day: "numeric", month: "long" };
  if (day.slice(0, 4) !== today.slice(0, 4)) options.year = "numeric";
  return formatDay(day, locale, options);
}

/** Titre de la période affichée : le jour en toutes lettres, ou les
 * bornes de la semaine. */
export function periodTitle(days: string[], locale: string): string {
  const first = days[0];
  const last = days.at(-1);
  if (first === undefined || last === undefined) return "";
  if (first === last) {
    return formatDay(first, locale, {
      weekday: "long",
      day: "numeric",
      month: "long",
      year: "numeric",
    });
  }
  const options: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", year: "numeric" };
  const format = new Intl.DateTimeFormat(locale, { ...options, timeZone: "UTC" });
  const parts = format.formatRangeToParts(wall(`${first}T00:00:00`), wall(`${last}T00:00:00`));
  return joinParts(parts, locale, options);
}

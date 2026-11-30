// Textes de l'agenda dans la langue active : heures (sur 12 ou 24 heures
// selon la langue), jours, titre de la période ; fuseau et horloge du
// système. Les heures murales reçues de Rust sont déjà dans le fuseau de
// l'utilisateur : elles sont écrites telles quelles (lues en UTC).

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

/** Date `AAAA-MM-JJ` écrite dans la langue (`options` d'`Intl`). */
export function formatDay(
  day: string,
  locale: string,
  options: Intl.DateTimeFormatOptions,
): string {
  return new Intl.DateTimeFormat(locale, { ...options, timeZone: "UTC" }).format(
    wall(`${day}T00:00:00`),
  );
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
  const format = new Intl.DateTimeFormat(locale, {
    day: "numeric",
    month: "short",
    year: "numeric",
    timeZone: "UTC",
  });
  return format.formatRange(wall(`${first}T00:00:00`), wall(`${last}T00:00:00`));
}


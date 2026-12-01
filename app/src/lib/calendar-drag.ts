// Déplacer et redimensionner un événement à la souris dans les vues jour
// et semaine : créneau d'arrivée au quart d'heure depuis la position du
// pointeur, nouvelle fin, décalage appliqué à la saisie de l'événement.
// Calcul pur, sur les heures murales rendues par Rust
// (`AAAA-MM-JJTHH:MM:SS`).

import { addDays, daysBetween, minutesOfDay } from "./calendar-dates";
import type { EventForm } from "./event-editor.svelte";

/** Pas du glisser, en minutes. */
export const SNAP_MINUTES = 15;
/** Durée minimale laissée par le redimensionnement, en minutes. */
export const MIN_DURATION_MINUTES = 15;

/** Point de la grille : un jour, et des minutes depuis minuit. */
export interface GridPoint {
  day: string;
  minutes: number;
}

/** Début et fin d'un événement, heures murales (fin exclue). */
export interface Span {
  start: string;
  end: string;
}

/** Colonne d'un jour à l'écran (rectangle de la colonne). */
export interface ColumnBox {
  day: string;
  left: number;
  right: number;
  top: number;
  height: number;
}

const MINUTES_PER_DAY = 1440;

const pad = (n: number): string => String(n).padStart(2, "0");

/** `minutes` arrondies au quart d'heure le plus proche. */
export function snapToQuarter(minutes: number): number {
  return Math.round(minutes / SNAP_MINUTES) * SNAP_MINUTES || 0;
}

/** Heure murale `minutes` après minuit du jour `day` (au-delà : jours
 * suivants ; négatif : jours précédents). */
function wallAt(day: string, minutes: number): string {
  const days = Math.floor(minutes / MINUTES_PER_DAY);
  const rest = minutes - days * MINUTES_PER_DAY;
  return `${addDays(day, days)}T${pad(Math.floor(rest / 60))}:${pad(rest % 60)}:00`;
}

/** Heure murale décalée de `minutes`. */
export function addMinutes(local: string, minutes: number): string {
  return wallAt(local.slice(0, 10), minutesOfDay(local) + minutes);
}

/** Minutes du point `to` depuis le point `from`. */
function pointDelta(from: GridPoint, to: GridPoint): number {
  return daysBetween(from.day, to.day) * MINUTES_PER_DAY + to.minutes - from.minutes;
}

/** Événement saisi au point `grab` et lâché au point `point` : décalé
 * d'autant, son début calé sur le quart d'heure le plus proche, durée
 * gardée (qu'il passe minuit ou non). */
export function movedSpan(o: Span, grab: GridPoint, point: GridPoint): Span {
  const delta = pointDelta(grab, point);
  if (delta === 0) return { ...o };
  const start = minutesOfDay(o.start) + delta;
  const snapped = delta + snapToQuarter(start) - start;
  return { start: addMinutes(o.start, snapped), end: addMinutes(o.end, snapped) };
}

/** Bord bas tiré jusqu'au point `point` : fin au quart d'heure le plus
 * proche, au moins un quart d'heure après le début. */
export function resizedSpan(o: Span, point: GridPoint): Span {
  const end = wallAt(point.day, snapToQuarter(point.minutes));
  const earliest = addMinutes(o.start, MIN_DURATION_MINUTES);
  return { start: o.start, end: end < earliest ? earliest : end };
}

/** Barre du bandeau saisie le jour `grabDay` et lâchée le jour
 * `pointDay` : décalée d'autant de jours, heures gardées. */
export function movedBandSpan(o: Span, grabDay: string, pointDay: string): Span {
  const delta = daysBetween(grabDay, pointDay) * MINUTES_PER_DAY;
  return { start: addMinutes(o.start, delta), end: addMinutes(o.end, delta) };
}

/** Point de la grille sous le pointeur (`x`, `y`) : la colonne qui le
 * contient (la plus proche s'il en sort), les minutes à sa hauteur
 * (bornées à la journée) ; `null` sans colonne. */
export function gridPointAt(x: number, y: number, columns: ColumnBox[]): GridPoint | null {
  const first = columns[0];
  if (first === undefined) return null;
  const column =
    columns.find((c) => x >= c.left && x < c.right) ??
    (x < first.left ? first : (columns.at(-1) ?? first));
  const ratio = column.height > 0 ? (y - column.top) / column.height : 0;
  const minutes = Math.min(Math.max(ratio * MINUTES_PER_DAY, 0), MINUTES_PER_DAY);
  return { day: column.day, minutes: Math.round(minutes) };
}

/** Jour du bandeau sous le pointeur `x` (le plus proche s'il en sort) ;
 * `null` sans jour. */
export function bandDayAt(
  x: number,
  box: { left: number; right: number },
  days: string[],
): string | null {
  if (days.length === 0) return null;
  const width = box.right - box.left;
  const index = width > 0 ? Math.floor(((x - box.left) / width) * days.length) : 0;
  return days[Math.min(Math.max(index, 0), days.length - 1)] ?? null;
}

/** Décalage, en minutes, du début et de la fin de `from` à `to`. */
export function spanDelta(from: Span, to: Span): { start: number; end: number } {
  const between = (a: string, b: string): number =>
    daysBetween(a.slice(0, 10), b.slice(0, 10)) * MINUTES_PER_DAY +
    minutesOfDay(b) -
    minutesOfDay(a);
  return { start: between(from.start, to.start), end: between(from.end, to.end) };
}

/** Saisie de l'événement décalée : début de `startDelta` minutes, fin de
 * `endDelta` minutes, chacun dans son fuseau ; une journée entière, par
 * jours entiers. Le reste de la saisie est gardé. */
export function shiftedForm(form: EventForm, startDelta: number, endDelta: number): EventForm {
  if (form.allDay) {
    return {
      ...form,
      startDate: addDays(form.startDate, Math.round(startDelta / MINUTES_PER_DAY)),
      endDate: addDays(form.endDate, Math.round(endDelta / MINUTES_PER_DAY)),
    };
  }
  const start = addMinutes(`${form.startDate}T${form.startTime}:00`, startDelta);
  const end = addMinutes(`${form.endDate}T${form.endTime}:00`, endDelta);
  return {
    ...form,
    startDate: start.slice(0, 10),
    startTime: start.slice(11, 16),
    endDate: end.slice(0, 10),
    endTime: end.slice(11, 16),
  };
}

// Placement des événements dans les vues jour et semaine : colonnes des
// événements qui se chevauchent, découpage aux minuits, barres du bandeau
// de la journée entière. Calcul pur, sur les heures murales rendues par
// Rust (`AAAA-MM-JJTHH:MM:SS`, comparables comme des textes).

import { addDays, daysBetween, minutesOfDay } from "./calendar-dates";

/** Durée minimale comptée pour un événement plus court (lisible à
 * l'écran) : deux événements qui se touchent visuellement se partagent la
 * largeur. */
export const MIN_EVENT_MINUTES = 20;

const MINUTES_PER_DAY = 1440;

/** Événement d'une journée : minutes depuis minuit, fin exclue. */
export interface TimedItem {
  key: string;
  start: number;
  end: number;
}

/** Place d'un événement : sa colonne parmi `columns` colonnes égales de
 * son groupe, et `span` colonnes occupées vers la droite (colonnes
 * libres pendant toute sa durée). */
export interface Placement {
  key: string;
  column: number;
  columns: number;
  span: number;
}

const visibleEnd = (item: TimedItem): number => Math.max(item.end, item.start + MIN_EVENT_MINUTES);

const overlaps = (a: TimedItem, b: TimedItem): boolean =>
  a.start < visibleEnd(b) && b.start < visibleEnd(a);

/** Colonnes des événements d'une journée : un groupe d'événements qui se
 * chevauchent (de proche en proche) se partage la largeur ; chacun prend
 * la première colonne libre à son début, puis s'étend sur les colonnes
 * voisines restées libres. Le résultat ne dépend pas de l'ordre reçu. */
export function layoutColumns(items: TimedItem[]): Placement[] {
  const sorted = [...items].sort(
    (a, b) =>
      a.start - b.start ||
      visibleEnd(b) - visibleEnd(a) ||
      (a.key < b.key ? -1 : a.key > b.key ? 1 : 0),
  );
  const placements: Placement[] = [];
  let group: { item: TimedItem; column: number }[] = [];
  let groupEnd = -Infinity;

  const close = (): void => {
    const columns = group.reduce((n, g) => Math.max(n, g.column + 1), 0);
    for (const { item, column } of group) {
      let span = 1;
      while (
        column + span < columns &&
        !group.some((g) => g.column === column + span && overlaps(g.item, item))
      ) {
        span += 1;
      }
      placements.push({ key: item.key, column, columns, span });
    }
    group = [];
    groupEnd = -Infinity;
  };

  for (const item of sorted) {
    if (item.start >= groupEnd && group.length > 0) close();
    const ends: number[] = [];
    for (const g of group)
      ends[g.column] = Math.max(ends[g.column] ?? -Infinity, visibleEnd(g.item));
    let column = 0;
    while (ends[column] !== undefined && (ends[column] ?? 0) > item.start) column += 1;
    group.push({ item, column });
    groupEnd = Math.max(groupEnd, visibleEnd(item));
  }
  if (group.length > 0) close();
  return placements;
}

/** Tâche à heure fixe d'une journée : minutes depuis minuit de son
 * échéance. */
export interface TimedTask {
  key: string;
  due: number;
}

/** Durée comptée pour la pastille d'une tâche à heure fixe : au moins sa
 * hauteur à l'écran, pour qu'elle ne recouvre ni un événement ni une
 * autre tâche qui commence pendant ce temps. */
export const TASK_MINUTES = 30;

/** Colonnes d'une journée, événements et tâches à heure fixe ensemble :
 * une tâche se place comme un événement de `TASK_MINUTES` à partir de son
 * échéance (borné à minuit), et partage la largeur avec ce qu'elle
 * chevauche. */
export function layoutDay(events: TimedItem[], tasks: TimedTask[]): Placement[] {
  return layoutColumns([
    ...events,
    ...tasks.map((t) => ({
      key: t.key,
      start: t.due,
      end: Math.min(t.due + TASK_MINUTES, MINUTES_PER_DAY),
    })),
  ]);
}

/** Morceau d'un événement dans un jour affiché : minutes depuis minuit,
 * et s'il continue avant ou après ce jour. */
export interface Segment {
  day: string;
  start: number;
  end: number;
  startsBefore: boolean;
  endsAfter: boolean;
}

/** Morceaux d'un événement dans chacun des jours `days` qu'il recoupe ;
 * un événement de durée nulle compte dans le jour où il commence. */
export function timedSegments(o: { start: string; end: string }, days: string[]): Segment[] {
  const segments: Segment[] = [];
  for (const day of days) {
    const dayStart = `${day}T00:00:00`;
    const dayEnd = `${addDays(day, 1)}T00:00:00`;
    const inside =
      o.start === o.end
        ? o.start >= dayStart && o.start < dayEnd
        : o.start < dayEnd && o.end > dayStart;
    if (!inside) continue;
    const startsBefore = o.start < dayStart;
    const endsAfter = o.end > dayEnd;
    segments.push({
      day,
      start: startsBefore ? 0 : minutesOfDay(o.start),
      end: o.end >= dayEnd ? MINUTES_PER_DAY : minutesOfDay(o.end),
      startsBefore,
      endsAfter,
    });
  }
  return segments;
}

const datePart = (local: string): string => local.slice(0, 10);

/** Durée en minutes entre deux heures murales. */
function minutesBetween(start: string, end: string): number {
  return (
    daysBetween(datePart(start), datePart(end)) * MINUTES_PER_DAY +
    minutesOfDay(end) -
    minutesOfDay(start)
  );
}

/** Va dans le bandeau du haut : une journée entière, ou un événement
 * d'au moins 24 heures. */
export function inBand(o: { all_day: boolean; start: string; end: string }): boolean {
  return o.all_day || minutesBetween(o.start, o.end) >= MINUTES_PER_DAY;
}

/** Barre du bandeau : premier et dernier jour affichés (rangs dans les
 * jours), et si elle continue avant ou après. */
export interface BandSpan {
  first: number;
  last: number;
  startsBefore: boolean;
  endsAfter: boolean;
}

/** Jours couverts par une barre du bandeau parmi `days` (fin exclue : une
 * fin à minuit n'occupe pas ce jour) ; `null` hors des jours affichés. */
export function bandSpan(
  o: { all_day: boolean; start: string; end: string },
  days: string[],
): BandSpan | null {
  const firstDay = days[0];
  if (firstDay === undefined) return null;
  const startDate = datePart(o.start);
  let endDate = datePart(o.end);
  if (minutesOfDay(o.end) === 0 && endDate > startDate) endDate = addDays(endDate, -1);
  const first = daysBetween(firstDay, startDate);
  const last = daysBetween(firstDay, endDate);
  if (last < 0 || first > days.length - 1) return null;
  return {
    first: Math.max(first, 0),
    last: Math.min(last, days.length - 1),
    startsBefore: first < 0,
    endsAfter: last > days.length - 1,
  };
}

/** Lignes du bandeau : une barre prend la première ligne libre sur tous
 * ses jours (les plus longues d'abord). */
export function bandRows<T extends { key: string; first: number; last: number }>(
  items: T[],
): (T & { row: number })[] {
  const sorted = [...items].sort(
    (a, b) =>
      a.first - b.first ||
      b.last - b.first - (a.last - a.first) ||
      (a.key < b.key ? -1 : a.key > b.key ? 1 : 0),
  );
  const rowEnds: number[] = [];
  return sorted.map((item) => {
    let row = 0;
    while ((rowEnds[row] ?? -1) >= item.first) row += 1;
    rowEnds[row] = item.last;
    return { ...item, row };
  });
}

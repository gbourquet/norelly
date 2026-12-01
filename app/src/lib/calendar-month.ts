// Placement des événements dans la vue mois : une ligne par semaine, des
// barres pour les journées entières et les événements de 24 heures ou
// plus, une étiquette dans son jour pour les autres ; « +N autres » quand
// un jour ne peut pas tout montrer. Calcul pur, sur les heures murales
// rendues par Rust.

import { bandSpan, inBand } from "./calendar-layout";

/** Événement placé dans la vue mois. */
export interface MonthEvent {
  key: string;
  start: string;
  end: string;
  all_day: boolean;
}

/** Place d'un événement dans une semaine : premier et dernier jour
 * (rangs 0 à 6), ligne, et s'il est affiché ou compté dans « +N ». */
export interface MonthItem<T extends MonthEvent = MonthEvent> {
  key: string;
  event: T;
  first: number;
  last: number;
  row: number;
  /** Barre (journée entière, 24 heures ou plus) ou étiquette d'un jour. */
  bar: boolean;
  startsBefore: boolean;
  endsAfter: boolean;
  visible: boolean;
}

export interface MonthWeekLayout<T extends MonthEvent = MonthEvent> {
  items: MonthItem<T>[];
  /** Pour chaque jour, le nombre d'événements cachés (« +N autres »). */
  more: number[];
}

/** Placement des événements `events` dans la semaine `days`, avec au plus
 * `rows` lignes par jour. */
export function monthWeekLayout<T extends MonthEvent>(
  events: T[],
  days: string[],
  rows: number,
): MonthWeekLayout<T> {
  const placed: Omit<MonthItem<T>, "row" | "visible">[] = [];
  for (const event of events) {
    if (inBand(event)) {
      const span = bandSpan(event, days);
      if (span !== null) placed.push({ key: event.key, event, bar: true, ...span });
      continue;
    }
    const first = days.indexOf(event.start.slice(0, 10));
    if (first >= 0) {
      placed.push({
        key: event.key,
        event,
        bar: false,
        first,
        last: first,
        startsBefore: false,
        endsAfter: false,
      });
    }
  }
  // Barres d'abord (par premier jour, les plus longues d'abord), puis les
  // étiquettes par jour et par heure de début.
  placed.sort(
    (a, b) =>
      Number(b.bar) - Number(a.bar) ||
      a.first - b.first ||
      b.last - b.first - (a.last - a.first) ||
      (a.event.start < b.event.start ? -1 : a.event.start > b.event.start ? 1 : 0) ||
      (a.key < b.key ? -1 : a.key > b.key ? 1 : 0),
  );
  // Chaque événement prend la première ligne libre sur tous ses jours.
  const taken: Set<number>[] = days.map(() => new Set());
  const withRows = placed.map((item) => {
    let row = 0;
    const free = (r: number): boolean => {
      for (let d = item.first; d <= item.last; d += 1) if (taken[d]?.has(r)) return false;
      return true;
    };
    while (!free(row)) row += 1;
    for (let d = item.first; d <= item.last; d += 1) taken[d]?.add(row);
    return { ...item, row };
  });
  // Un jour qui déborde réserve sa dernière ligne à « +N autres ».
  const limit = days.map((_, d) => {
    const overflow = withRows.some((i) => i.first <= d && d <= i.last && i.row >= rows);
    return overflow ? Math.max(rows - 1, 0) : rows;
  });
  const items = withRows.map((item) => {
    let visible = true;
    for (let d = item.first; d <= item.last; d += 1) {
      if (item.row >= (limit[d] ?? 0)) visible = false;
    }
    return { ...item, visible };
  });
  const more = days.map(
    (_, d) => items.filter((i) => !i.visible && i.first <= d && d <= i.last).length,
  );
  return { items, more };
}

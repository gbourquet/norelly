// Planning de l'agenda : les occurrences rendues par Rust, déjà dans
// l'ordre, regroupées jour par jour. Calcul pur.

/** Un jour du planning et ses événements, dans l'ordre reçu. */
export interface PlanningDay<T> {
  day: string;
  items: T[];
}

/** Occurrences `items` (dans l'ordre du planning) regroupées par jour de
 * début ; celles déjà commencées avant `from` vont au jour `from`. */
export function planningDays<T extends { start: string }>(
  items: T[],
  from: string,
): PlanningDay<T>[] {
  const groups: PlanningDay<T>[] = [];
  for (const item of items) {
    const start = item.start.slice(0, 10);
    const day = start < from ? from : start;
    const last = groups.at(-1);
    if (last?.day === day) last.items.push(item);
    else groups.push({ day, items: [item] });
  }
  return groups;
}

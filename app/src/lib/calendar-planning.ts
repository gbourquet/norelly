// Planning de l'agenda : les occurrences rendues par Rust, déjà dans
// l'ordre, regroupées jour par jour. Calcul pur.

/** Élément du planning : un événement, ou une tâche à son échéance. */
export type PlanningItem<E, T> =
  { kind: "event"; start: string; item: E } | { kind: "task"; start: string; item: T };

/** Événements `events` (dans l'ordre du planning) et tâches `tasks`
 * mêlés par heure de début ou d'échéance ; à heure égale, l'événement
 * d'abord. */
export function withTasks<E extends { start: string }, T extends { due: string }>(
  events: E[],
  tasks: T[],
): PlanningItem<E, T>[] {
  const merged: PlanningItem<E, T>[] = [];
  let t = 0;
  for (const event of events) {
    for (; t < tasks.length && (tasks[t]?.due ?? "") < event.start; t += 1) {
      const task = tasks[t];
      if (task !== undefined) merged.push({ kind: "task", start: task.due, item: task });
    }
    merged.push({ kind: "event", start: event.start, item: event });
  }
  for (const task of tasks.slice(t)) merged.push({ kind: "task", start: task.due, item: task });
  return merged;
}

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

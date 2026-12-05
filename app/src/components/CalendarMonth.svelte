<script lang="ts">
  // Agenda, vue mois : six semaines, les journées entières et les longs
  // événements en barres, les autres dans leur jour, « +N autres » quand
  // un jour ne peut pas tout montrer. Un clic sur un numéro de jour ou
  // sur « +N autres » ouvre ce jour dans la vue jour ; un clic sur un
  // événement l'ouvre (`onOpen`). Les tâches à échéance paraissent dans
  // leur jour, à cocher ou à ouvrir (`onOpenTask`). Tout le texte d'un
  // événement est affiché échappé.
  import { m } from "../lib/paraglide/messages.js";
  import type { CalendarState } from "../lib/calendar.svelte";
  import type { CalendarOccurrence, CalendarTaskDto } from "../lib/ipc/api";
  import CalendarTask from "./CalendarTask.svelte";
  import { monthWeekLayout } from "../lib/calendar-month";
  import { addDays, startOfMonth } from "../lib/calendar-dates";
  import { formatDay, formatTime } from "../lib/calendar-format";

  interface Props {
    calendar: CalendarState;
    /** Clic sur un événement. */
    onOpen?: (occurrence: CalendarOccurrence) => void;
    /** Clic sur une tâche. */
    onOpenTask?: (task: CalendarTaskDto) => void;
  }

  let { calendar, onOpen, onOpenTask }: Props = $props();

  const locale = $derived(calendar.locale);
  const weeks = $derived(calendar.gridWeeks);
  const month = $derived(startOfMonth(calendar.anchor).slice(0, 7));

  const titleOf = (o: CalendarOccurrence): string => o.title.trim() || m.calendar_no_title();
  /** Titre lu par les lecteurs d'écran : une invitation en attente de
   * réponse (hachurée à l'écran) le dit. */
  const nameOf = (o: CalendarOccurrence): string =>
    o.pending ? m.calendar_pending_invitation({ title: titleOf(o) }) : titleOf(o);

  /** Hauteur d'une semaine et d'une ligne d'événement, mesurées. */
  let weekHeight = $state(0);
  let headHeight = $state(0);
  let rowHeight = $state(0);
  /** Lignes d'événements qui tiennent dans une semaine. */
  const rows = $derived(
    rowHeight > 0 ? Math.max(Math.floor((weekHeight - headHeight) / rowHeight), 1) : 3,
  );

  /** L'occurrence d'origine est gardée telle quelle : c'est elle qu'on
   * ouvre. */
  type MonthEntry =
    | {
        key: string;
        start: string;
        end: string;
        all_day: boolean;
        occurrence: CalendarOccurrence;
        task?: undefined;
      }
    | {
        key: string;
        start: string;
        end: string;
        all_day: boolean;
        task: CalendarTaskDto;
        occurrence?: undefined;
      };
  const events = $derived<MonthEntry[]>([
    ...calendar.occurrences.map((occurrence, i) => ({
      key: String(i),
      start: occurrence.start,
      end: occurrence.end,
      all_day: occurrence.all_day,
      occurrence,
    })),
    // Une tâche est une étiquette de son jour, jamais une barre.
    ...calendar.tasks.map((task) => ({
      key: `t${task.id}`,
      start: task.due,
      end: task.due,
      all_day: false,
      task,
    })),
  ]);
  const layouts = $derived(weeks.map((days) => monthWeekLayout(events, days, rows)));

  function colorOf(o: CalendarOccurrence): { background: string; text: string } | null {
    return calendar.calendarOf(o.calendar)?.color ?? null;
  }

  const longDay = (day: string): string =>
    formatDay(day, locale, { weekday: "long", day: "numeric", month: "long", year: "numeric" });

  /** Titre, jours ou heures, lieu ; `withDay` ajoute le jour d'un
   * événement qui tient dans une journée. */
  function label(o: CalendarOccurrence, withDay = false): string {
    const first = o.start.slice(0, 10);
    let last = o.end.slice(0, 10);
    if (o.end.endsWith("T00:00:00") && last > first) last = addDays(last, -1);
    const parts = [nameOf(o)];
    if (withDay && last === first) parts.push(longDay(first));
    if (last !== first) {
      parts.push(
        m.calendar_event_day_range({
          start: formatDay(first, locale, { day: "numeric", month: "long" }),
          end: formatDay(last, locale, { day: "numeric", month: "long" }),
        }),
      );
    } else if (o.all_day) {
      parts.push(m.calendar_all_day());
    } else {
      parts.push(
        m.calendar_event_range({
          start: formatTime(o.start, locale),
          end: formatTime(o.end, locale),
        }),
      );
    }
    if (o.location.trim() !== "") parts.push(o.location);
    return parts.join(", ");
  }
</script>

<div class="month" style:--rows={rows}>
  <div class="weekdays" aria-hidden="true">
    {#each weeks[0] ?? [] as day (day)}
      <span class="weekday">{formatDay(day, locale, { weekday: "short" })}</span>
    {/each}
  </div>
  <div class="weeks">
    {#each weeks as days, w (days[0])}
      {@const layout = layouts[w]}
      <div class="week" bind:clientHeight={weekHeight}>
        {#each days as day, d (day)}
          {@const today = day === calendar.today}
          <div
            class="cell"
            class:outside={day.slice(0, 7) !== month}
            class:today
            style:grid-column={d + 1}
          ></div>
          <div class="day-head" style:grid-column={d + 1} bind:clientHeight={headHeight}>
            <button
              class="number"
              class:today
              type="button"
              title={m.calendar_open_day({ day: longDay(day) })}
              aria-label={m.calendar_open_day({ day: longDay(day) })}
              aria-current={today ? "date" : undefined}
              onclick={() => void calendar.openDay(day)}
              >{formatDay(day, locale, { day: "numeric" })}</button
            >
          </div>
        {/each}
        <ul class="events">
          {#each layout?.items.filter((i) => i.visible) ?? [] as item (item.key)}
            {#if item.event.task !== undefined}
              <li
                class="item task-item"
                style:grid-column="{item.first + 1} / {item.last + 2}"
                style:grid-row={item.row + 1}
              >
                <CalendarTask
                  task={item.event.task}
                  {locale}
                  onToggle={(t) => void calendar.toggleTask(t)}
                  onOpen={(t) => onOpenTask?.(t)}
                />
              </li>
            {:else if item.event.occurrence !== undefined}
              {@const o = item.event.occurrence}
              {@const color = colorOf(o)}
              <li
                class="item"
                class:bar={item.bar}
                class:starts-before={item.startsBefore}
                class:ends-after={item.endsAfter}
                style:grid-column="{item.first + 1} / {item.last + 2}"
                style:grid-row={item.row + 1}
                style:--event-bg={color?.background ?? "var(--color-accent)"}
                style:--event-text={color?.text ?? "var(--color-text-on-accent)"}
              >
                <button
                  class="event-button"
                  class:pending={o.pending}
                  type="button"
                  title={label(o)}
                  aria-label={m.event_open({ event: label(o, true) })}
                  onclick={() => onOpen?.(o)}
                >
                  {#if !item.bar}
                    <span class="dot" aria-hidden="true"></span>
                    <span class="time">{formatTime(o.start, locale)}</span>
                  {/if}
                  <span class="event-title">{titleOf(o)}</span>
                </button>
              </li>
            {/if}
          {/each}
          {#each layout?.more ?? [] as count, d (d)}
            {#if count > 0}
              {@const day = days[d] ?? ""}
              <li class="more-cell" style:grid-column={d + 1} style:grid-row={rows}>
                <button
                  class="more"
                  type="button"
                  title={m.calendar_more_label({ count, day: longDay(day) })}
                  aria-label={m.calendar_more_label({ count, day: longDay(day) })}
                  onclick={() => void calendar.openDay(day)}>{m.calendar_more({ count })}</button
                >
              </li>
            {/if}
          {/each}
        </ul>
      </div>
    {/each}
  </div>
  <div class="probe" aria-hidden="true" bind:clientHeight={rowHeight}></div>
</div>

<style>
  .month {
    --month-row: calc(var(--space-5) + 2px);
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1 1 auto;
    min-height: 0;
  }

  .weekdays {
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    border-bottom: var(--border-width) solid var(--color-border-strong);
  }

  .weekday {
    padding: var(--space-1) var(--space-2);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    text-transform: uppercase;
  }

  .weeks {
    display: grid;
    grid-template-rows: repeat(6, minmax(0, 1fr));
    flex: 1 1 auto;
    min-height: 0;
  }

  .week {
    position: relative;
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    grid-template-rows: auto minmax(0, 1fr);
    min-height: 0;
    overflow: hidden;
    border-bottom: var(--border-width) solid var(--color-border);
  }

  .cell {
    grid-row: 1 / -1;
    border-left: var(--border-width) solid var(--color-border);
  }

  .cell:first-child {
    border-left: none;
  }

  .cell.outside {
    background: var(--color-surface);
  }

  .cell.today {
    background: var(--color-selected);
  }

  .day-head {
    grid-row: 1;
    z-index: 1;
    padding: 2px var(--space-1) 0;
  }

  .number {
    min-width: calc(var(--space-5) + var(--space-1));
    padding: 0 var(--space-1);
    border: var(--border-width) solid transparent;
    border-radius: var(--radius-lg);
    background: transparent;
    color: inherit;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
  }

  .cell.outside + .day-head .number {
    color: var(--color-text-muted);
  }

  .number:hover {
    background: var(--color-hover);
  }

  .number.today {
    background: var(--color-accent);
    color: var(--color-text-on-accent);
  }

  .events {
    grid-row: 2;
    grid-column: 1 / -1;
    z-index: 1;
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    grid-template-rows: repeat(var(--rows), var(--month-row));
    align-content: start;
    margin: 0;
    padding: 0;
    list-style: none;
    min-height: 0;
  }

  .item {
    display: flex;
    min-width: 0;
    margin: 1px 2px;
    border-radius: var(--radius-sm);
    font-size: var(--font-size-xs);
    white-space: nowrap;
    overflow: hidden;
  }

  .item:hover {
    background: var(--color-hover);
  }

  .item.task-item:hover {
    background: transparent;
  }

  .event-button {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    margin: 0;
    padding: 0 var(--space-1);
    border: none;
    border-radius: inherit;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    cursor: pointer;
  }

  .item.bar,
  .item.bar:hover {
    background: var(--event-bg);
    color: var(--event-text);
    font-weight: var(--font-weight-medium);
  }

  .item.bar.starts-before {
    margin-left: 0;
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
  }

  .item.bar.ends-after {
    margin-right: 0;
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }

  .dot {
    flex: none;
    width: var(--space-2);
    height: var(--space-2);
    border-radius: 50%;
    background: var(--event-bg);
  }

  .time {
    flex: none;
    color: var(--color-text-muted);
  }

  .event-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .more-cell {
    display: flex;
    align-items: center;
    min-width: 0;
    padding: 0 2px;
  }

  .more {
    max-width: 100%;
    padding: 0 var(--space-1);
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--color-text);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-bold);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
  }

  .more:hover {
    background: var(--color-hover);
  }

  .probe {
    position: absolute;
    visibility: hidden;
    height: var(--month-row);
    pointer-events: none;
  }

  /* Invitation reçue, en attente de réponse : hachurée. */
  .event-button.pending {
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 6px,
      color-mix(in srgb, var(--color-surface) 55%, transparent) 6px 12px
    );
  }
</style>

<script lang="ts">
  // Agenda, planning : les prochains événements jour par jour, à partir
  // du jour affiché. La suite se lit au défilement, ou par le bouton
  // « Afficher la suite ». Un clic sur un événement l'ouvre (`onOpen`).
  // Les tâches à échéance paraissent à leur jour et à leur heure, à
  // cocher ou à ouvrir (`onOpenTask`). Tout le texte d'un événement est
  // affiché échappé.
  import { m } from "../lib/paraglide/messages.js";
  import type { CalendarState } from "../lib/calendar.svelte";
  import type { CalendarOccurrence, CalendarTaskDto } from "../lib/ipc/api";
  import { planningDays, withTasks } from "../lib/calendar-planning";
  import CalendarTask from "./CalendarTask.svelte";
  import { addDays } from "../lib/calendar-dates";
  import { formatDay, formatDayHeading, formatTime } from "../lib/calendar-format";

  interface Props {
    calendar: CalendarState;
    /** Clic sur un événement. */
    onOpen?: (occurrence: CalendarOccurrence) => void;
    /** Clic sur une tâche. */
    onOpenTask?: (task: CalendarTaskDto) => void;
  }

  let { calendar, onOpen, onOpenTask }: Props = $props();

  const locale = $derived(calendar.locale);
  const groups = $derived(
    planningDays(withTasks(calendar.planning, calendar.planningTasks), calendar.planningFrom),
  );

  const titleOf = (o: CalendarOccurrence): string => o.title.trim() || m.calendar_no_title();
  /** Titre lu par les lecteurs d'écran : une invitation en attente de
   * réponse (hachurée à l'écran) le dit. */
  const nameOf = (o: CalendarOccurrence): string =>
    o.pending ? m.calendar_pending_invitation({ title: titleOf(o) }) : titleOf(o);

  function colorOf(o: CalendarOccurrence): string {
    return calendar.calendarOf(o.calendar)?.color.background ?? "var(--color-accent)";
  }

  /** Quand : les heures, « Journée entière », ou les jours couverts. */
  function when(o: CalendarOccurrence): string {
    const first = o.start.slice(0, 10);
    let last = o.end.slice(0, 10);
    if (o.end.endsWith("T00:00:00") && last > first) last = addDays(last, -1);
    if (last !== first) {
      const day = (d: string, local: string) =>
        o.all_day
          ? formatDay(d, locale, { day: "numeric", month: "short" })
          : `${formatDay(d, locale, { day: "numeric", month: "short" })} ${formatTime(local, locale)}`;
      return m.calendar_event_day_range({ start: day(first, o.start), end: day(last, o.end) });
    }
    if (o.all_day) return m.calendar_all_day();
    return m.calendar_event_range({
      start: formatTime(o.start, locale),
      end: formatTime(o.end, locale),
    });
  }

  /** Libellé du bouton d'un événement : titre, jour, quand, lieu. */
  function label(o: CalendarOccurrence, heading: string): string {
    const parts = [nameOf(o), heading, when(o)];
    if (o.location.trim() !== "") parts.push(o.location);
    return m.event_open({ event: parts.join(", ") });
  }

  let sentinel: HTMLDivElement | undefined = $state();

  // La suite est lue quand le bas de la liste devient visible.
  $effect(() => {
    if (sentinel === undefined || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) void calendar.loadMore();
    });
    observer.observe(sentinel);
    return () => observer.disconnect();
  });
</script>

<div class="planning" aria-busy={calendar.loading}>
  {#if groups.length > 0}
    <ol class="days" aria-label={m.calendar_planning()}>
      {#each groups as group (group.day)}
        {@const today = group.day === calendar.today}
        {@const heading = formatDayHeading(group.day, calendar.today, locale)}
        <li class="day">
          <h2 class="day-title">
            <span class="date" class:today aria-current={today ? "date" : undefined}>{heading}</span
            >
          </h2>
          <ul class="events" aria-label={m.calendar_events_of({ day: heading })}>
            {#each group.items as entry, i (`${entry.kind}:${entry.start}:${i}`)}
              {#if entry.kind === "task"}
                <li class="event task-row">
                  <span class="when"
                    >{entry.item.all_day
                      ? m.calendar_task_due_day()
                      : m.calendar_task_due_at({ time: formatTime(entry.item.due, locale) })}</span
                  >
                  <CalendarTask
                    task={entry.item}
                    {locale}
                    showTime={false}
                    onToggle={(t) => void calendar.toggleTask(t)}
                    onOpen={(t) => onOpenTask?.(t)}
                  />
                </li>
              {:else}
                {@const o = entry.item}
                <li class="event">
                  <button
                    class="event-button"
                    class:pending={o.pending}
                    type="button"
                    aria-label={label(o, heading)}
                    onclick={() => onOpen?.(o)}
                  >
                    <span class="when">{when(o)}</span>
                    <span class="dot" style:background={colorOf(o)} aria-hidden="true"></span>
                    <span class="what">
                      <span class="event-title">{titleOf(o)}</span>
                      {#if o.location.trim() !== ""}<span class="place">{o.location}</span>{/if}
                    </span>
                  </button>
                </li>
              {/if}
            {/each}
          </ul>
        </li>
      {/each}
    </ol>
  {/if}

  <div class="end" bind:this={sentinel}>
    {#if calendar.loading}
      <p class="status" role="status">{m.calendar_loading()}</p>
    {:else if !calendar.planningEnded}
      <button class="btn" type="button" onclick={() => void calendar.loadMore()}
        >{m.calendar_planning_more()}</button
      >
    {:else if groups.length === 0}
      <p class="status">{m.calendar_planning_empty()}</p>
    {:else}
      <p class="status">{m.calendar_planning_end()}</p>
    {/if}
  </div>
</div>

<style>
  .planning {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding: var(--space-2) var(--space-4) var(--space-4);
  }

  .days,
  .events {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .day {
    display: grid;
    grid-template-columns: calc(var(--space-8) * 5) minmax(0, 1fr);
    gap: var(--space-4);
    padding: var(--space-3) 0;
    border-bottom: var(--border-width) solid var(--color-border);
  }

  .day-title {
    margin: 0;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  /* « mardi 1er décembre » commence par une majuscule, le mois non. */
  .date {
    display: inline-block;
    padding: 0 var(--space-2);
    border-radius: var(--radius-lg);
  }

  .date::first-letter {
    text-transform: uppercase;
  }

  .date.today {
    background: var(--color-accent);
    color: var(--color-text-on-accent);
    font-weight: var(--font-weight-bold);
  }

  .events {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .event-button {
    display: grid;
    grid-template-columns: calc(var(--space-8) * 4) auto minmax(0, 1fr);
    align-items: baseline;
    gap: var(--space-3);
    width: 100%;
    margin: 0;
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: var(--font-size-sm);
    text-align: left;
    cursor: pointer;
  }

  .event-button:hover {
    background: var(--color-hover);
  }

  .task-row {
    display: grid;
    grid-template-columns: calc(var(--space-8) * 4) minmax(0, 1fr);
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-1) var(--space-2);
    font-size: var(--font-size-sm);
  }

  .task-row :global(.task) {
    width: auto;
    max-width: 100%;
    justify-self: start;
    padding: 2px var(--space-2);
    font-size: var(--font-size-sm);
  }

  .when {
    color: var(--color-text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .dot {
    width: var(--space-3);
    height: var(--space-3);
    border-radius: 50%;
    align-self: center;
  }

  .what {
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--space-2);
    min-width: 0;
  }

  .event-title {
    font-weight: var(--font-weight-medium);
    overflow-wrap: anywhere;
  }

  .place {
    color: var(--color-text-muted);
    overflow-wrap: anywhere;
  }

  .end {
    display: flex;
    justify-content: center;
    padding: var(--space-4) 0;
  }

  .status {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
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

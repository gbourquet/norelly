<script lang="ts">
  // Agenda, planning : les prochains événements jour par jour, à partir
  // du jour affiché. La suite se lit au défilement, ou par le bouton
  // « Afficher la suite ». Tout le texte d'un événement est affiché
  // échappé.
  import { m } from "../lib/paraglide/messages.js";
  import type { CalendarState } from "../lib/calendar.svelte";
  import type { CalendarOccurrence } from "../lib/ipc/api";
  import { planningDays } from "../lib/calendar-planning";
  import { addDays } from "../lib/calendar-dates";
  import { formatDay, formatTime } from "../lib/calendar-format";

  interface Props {
    calendar: CalendarState;
  }

  let { calendar }: Props = $props();

  const locale = $derived(calendar.locale);
  const groups = $derived(planningDays(calendar.planning, calendar.planningFrom));

  const titleOf = (o: CalendarOccurrence): string => o.title.trim() || m.calendar_no_title();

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
        <li class="day">
          <h2 class="day-title" class:today>
            <span class="number" aria-current={today ? "date" : undefined}
              >{formatDay(group.day, locale, { day: "numeric" })}</span
            >
            <span class="date"
              >{formatDay(group.day, locale, {
                weekday: "long",
                month: "long",
                year: "numeric",
              })}</span
            >
          </h2>
          <ul
            class="events"
            aria-label={m.calendar_events_of({
              day: formatDay(group.day, locale, { weekday: "long", day: "numeric", month: "long" }),
            })}
          >
            {#each group.items as o, i (`${o.calendar}:${o.uid}:${o.start}:${i}`)}
              <li class="event">
                <span class="when">{when(o)}</span>
                <span class="dot" style:background={colorOf(o)} aria-hidden="true"></span>
                <span class="what">
                  <span class="event-title">{titleOf(o)}</span>
                  {#if o.location.trim() !== ""}<span class="place">{o.location}</span>{/if}
                </span>
              </li>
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
    grid-template-columns: calc(var(--space-8) * 4) minmax(0, 1fr);
    gap: var(--space-4);
    padding: var(--space-3) 0;
    border-bottom: var(--border-width) solid var(--color-border);
  }

  .day-title {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    margin: 0;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-normal);
  }

  .number {
    min-width: calc(var(--space-6) + var(--space-1));
    padding: 0 var(--space-1);
    border-radius: var(--radius-lg);
    font-size: var(--font-size-lg);
    font-weight: var(--font-weight-medium);
    text-align: center;
  }

  .date {
    color: var(--color-text-muted);
    text-transform: capitalize;
  }

  .day-title.today .number {
    background: var(--color-accent);
    color: var(--color-text-on-accent);
  }

  .day-title.today .date {
    color: var(--color-accent);
    font-weight: var(--font-weight-bold);
  }

  .events {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .event {
    display: grid;
    grid-template-columns: calc(var(--space-8) * 4) auto minmax(0, 1fr);
    align-items: baseline;
    gap: var(--space-3);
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
</style>

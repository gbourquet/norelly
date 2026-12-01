<script lang="ts">
  // Mini-calendrier du panneau de navigation : un mois, ses semaines
  // complètes ; un clic sur un jour affiche la période qui le contient.
  // Aujourd'hui et les jours affichés sont repérés.
  import ChevronLeftIcon from "@lucide/svelte/icons/chevron-left";
  import ChevronRightIcon from "@lucide/svelte/icons/chevron-right";
  import { m } from "../lib/paraglide/messages.js";
  import { formatDay } from "../lib/calendar-format";
  import type { CalendarState } from "../lib/calendar.svelte";

  interface Props {
    calendar: CalendarState;
    onPick: (day: string) => void;
  }

  let { calendar, onPick }: Props = $props();

  const title = $derived(
    formatDay(calendar.month, calendar.locale, { month: "long", year: "numeric" }),
  );
  const weeks = $derived(calendar.monthWeeks);
  const weekdays = $derived(
    (weeks[0] ?? []).map((day) => ({
      short: formatDay(day, calendar.locale, { weekday: "narrow" }),
      long: formatDay(day, calendar.locale, { weekday: "long" }),
    })),
  );
  const monthPrefix = $derived(calendar.month.slice(0, 7));
</script>

<section class="mini" aria-label={m.calendar_mini()}>
  <header>
    <button
      class="btn btn-ghost nav"
      type="button"
      title={m.calendar_mini_previous()}
      aria-label={m.calendar_mini_previous()}
      onclick={() => calendar.showMonth(-1)}
    >
      <ChevronLeftIcon size={16} aria-hidden="true" />
    </button>
    <h2 class="title" aria-live="polite">{title}</h2>
    <button
      class="btn btn-ghost nav"
      type="button"
      title={m.calendar_mini_next()}
      aria-label={m.calendar_mini_next()}
      onclick={() => calendar.showMonth(1)}
    >
      <ChevronRightIcon size={16} aria-hidden="true" />
    </button>
  </header>
  <table>
    <thead>
      <tr>
        {#each weekdays as weekday, i (i)}
          <th scope="col"><abbr title={weekday.long}>{weekday.short}</abbr></th>
        {/each}
      </tr>
    </thead>
    <tbody>
      {#each weeks as week (week[0])}
        <tr>
          {#each week as day (day)}
            {@const label = formatDay(day, calendar.locale, {
              weekday: "long",
              day: "numeric",
              month: "long",
              year: "numeric",
            })}
            <td>
              <button
                type="button"
                class="day"
                class:outside={!day.startsWith(monthPrefix)}
                class:in-period={calendar.inPeriod(day)}
                class:today={day === calendar.today}
                aria-current={day === calendar.today ? "date" : undefined}
                aria-label={m.calendar_mini_day({ day: label })}
                title={label}
                onclick={() => onPick(day)}
              >
                {Number(day.slice(8, 10))}
              </button>
            </td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
</section>

<style>
  .mini {
    padding: 0 var(--space-2);
  }

  header {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }

  .title {
    flex: 1;
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-bold);
    text-align: center;
    text-transform: capitalize;
  }

  .nav {
    padding: var(--space-1);
  }

  table {
    width: 100%;
    border-collapse: collapse;
    table-layout: fixed;
  }

  th {
    padding: var(--space-1) 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
  }

  abbr {
    text-decoration: none;
  }

  td {
    padding: 1px;
    text-align: center;
  }

  .day {
    width: 100%;
    aspect-ratio: 1;
    max-width: 28px;
    padding: 0;
    border: none;
    border-radius: 50%;
    background: none;
    font-size: var(--font-size-sm);
    cursor: pointer;
  }

  .day:hover {
    background: var(--color-hover);
  }

  .day.outside {
    color: var(--color-text-muted);
  }

  .day.in-period {
    background: var(--color-selected);
  }

  .day.today {
    background: var(--color-accent);
    color: var(--color-text-on-accent);
    font-weight: var(--font-weight-bold);
  }
</style>

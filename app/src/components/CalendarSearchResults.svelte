<script lang="ts">
  // Agenda, résultats de la recherche : à la place de la vue, les
  // événements trouvés (à venir, puis passés), chacun avec sa date et la
  // couleur de son agenda. Un clic ouvre le jour de l'événement. Tout le
  // texte d'un événement est affiché échappé.
  import { m } from "../lib/paraglide/messages.js";
  import type { CalendarState } from "../lib/calendar.svelte";
  import { searchSections, type CalendarSearchState } from "../lib/calendar-search.svelte";
  import type { CalendarOccurrence } from "../lib/ipc/api";
  import { formatDay, formatTime } from "../lib/calendar-format";

  interface Props {
    calendar: CalendarState;
    search: CalendarSearchState;
    /** Clic sur un résultat. */
    onPick: (result: CalendarOccurrence) => void;
    /** Échap dans la liste : la recherche se referme. */
    onClose: () => void;
  }

  let { calendar, search, onPick, onClose }: Props = $props();

  const locale = $derived(calendar.locale);
  const now = $derived(
    `${calendar.today}T${String(Math.floor(calendar.nowMinutes / 60)).padStart(2, "0")}:${String(calendar.nowMinutes % 60).padStart(2, "0")}:00`,
  );
  const sections = $derived(searchSections(search.results, now));

  const titleOf = (o: CalendarOccurrence): string => o.title.trim() || m.calendar_no_title();

  /** Date (et heure) du début. */
  function when(o: CalendarOccurrence): string {
    const day = formatDay(o.start.slice(0, 10), locale, {
      weekday: "short",
      day: "numeric",
      month: "short",
      year: "numeric",
    });
    return o.all_day ? day : `${day} ${formatTime(o.start, locale)}`;
  }

  function onKey(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  }

  function onScroll(e: Event): void {
    const el = e.currentTarget as HTMLElement;
    if (el.scrollTop + el.clientHeight >= el.scrollHeight - 200) void search.loadMore();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  class="results"
  aria-label={m.calendar_search_results()}
  onkeydown={onKey}
  onscroll={onScroll}
>
  {#if search.error !== null}
    <p class="status error" role="alert">{search.error}</p>
  {:else if search.searched && search.results.length === 0}
    <p class="status" role="status">{m.calendar_search_none()}</p>
  {/if}
  {#each sections as section, s (s)}
    <h2 class="heading">
      {section.past ? m.calendar_search_past() : m.calendar_search_upcoming()}
    </h2>
    <ul class="list">
      {#each section.items as o, i (`${o.calendar}:${o.uid}:${i}`)}
        {@const owner = calendar.calendarOf(o.calendar)}
        <li>
          <button
            class="result"
            type="button"
            title={titleOf(o)}
            aria-label={owner === null
              ? m.calendar_search_result_no_calendar({ event: titleOf(o), when: when(o) })
              : m.calendar_search_result({
                  event: titleOf(o),
                  when: when(o),
                  calendar: owner.name,
                })}
            onclick={() => onPick(o)}
          >
            <span class="when">{when(o)}</span>
            <span
              class="dot"
              style:background={owner?.color.background ?? "var(--color-accent)"}
              aria-hidden="true"
            ></span>
            <span class="what">
              <span class="event-title">{titleOf(o)}</span>
              {#if o.location.trim() !== ""}<span class="place">{o.location}</span>{/if}
            </span>
            {#if owner !== null}<span class="owner">{owner.name}</span>{/if}
          </button>
        </li>
      {/each}
    </ul>
  {/each}
  {#if search.hasMore}
    <div class="end">
      <button class="btn" type="button" onclick={() => void search.loadMore()}
        >{m.calendar_planning_more()}</button
      >
    </div>
  {/if}
</section>

<style>
  .results {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding: var(--space-2) var(--space-4) var(--space-4);
  }

  .heading {
    margin: var(--space-3) 0 var(--space-1);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-bold);
    text-transform: uppercase;
  }

  .list {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .result {
    display: grid;
    grid-template-columns: calc(var(--space-8) * 6) auto minmax(0, 1fr) auto;
    align-items: baseline;
    gap: var(--space-3);
    width: 100%;
    padding: var(--space-2);
    border: none;
    border-radius: var(--radius);
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: var(--font-size-sm);
    text-align: left;
    cursor: pointer;
  }

  .result:hover {
    background: var(--color-hover);
  }

  .when,
  .owner {
    color: var(--color-text-muted);
  }

  /* Le nom de l'agenda peut être long : tronqué ; la date jamais. */
  .owner {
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

  .status {
    margin: var(--space-3) 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .status.error {
    color: var(--color-danger);
  }

  .end {
    display: flex;
    justify-content: center;
    padding: var(--space-4) 0;
  }
</style>

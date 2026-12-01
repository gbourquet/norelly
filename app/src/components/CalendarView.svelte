<script lang="ts" generics="C">
  // Agenda : barre de navigation (aujourd'hui, précédent, suivant, choix
  // de la vue : jour, semaine, mois, planning) ; le mois et le planning
  // ont leur composant. Vues jour et semaine : en-tête des jours, bandeau des
  // événements sur la journée entière, grille des heures avec les
  // événements côte à côte quand ils se chevauchent, ligne de l'heure
  // actuelle. Tout le texte d'un événement est affiché échappé. Un clic
  // sur un créneau libre propose d'y créer un événement (`onSlot`, ou
  // `onAllDaySlot` dans le bandeau) ; un clic sur un événement l'ouvre
  // (`onOpen`). Le champ de recherche de la barre affiche les événements
  // trouvés à la place de la vue ; un clic sur un résultat ouvre son jour.
  import { onMount, untrack } from "svelte";
  import XIcon from "@lucide/svelte/icons/x";
  import CalendarMonth from "./CalendarMonth.svelte";
  import CalendarPlanning from "./CalendarPlanning.svelte";
  import CalendarSearchResults from "./CalendarSearchResults.svelte";
  import { CalendarSearchState } from "../lib/calendar-search.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { CommandRegistry } from "../lib/commands/registry";
  import { RegistryWatch } from "../lib/commands/watch.svelte";
  import { describeCommand } from "../lib/commands/describe";
  import { calendarToolbar } from "../lib/visible-actions";
  import type { CalendarState } from "../lib/calendar.svelte";
  import type { CalendarOccurrence } from "../lib/ipc/api";
  import {
    MIN_EVENT_MINUTES,
    bandRows,
    bandSpan,
    inBand,
    layoutColumns,
    timedSegments,
    type Segment,
  } from "../lib/calendar-layout";
  import { addDays, startOfMonth } from "../lib/calendar-dates";
  import { formatDay, formatHour, formatTime, periodTitle } from "../lib/calendar-format";

  interface Props {
    calendar: CalendarState;
    /** Recherche des événements (champ de la barre). */
    search: CalendarSearchState;
    registry: CommandRegistry<C>;
    context: C;
    /** Clic sur un créneau libre : le jour et les minutes depuis minuit. */
    onSlot?: (day: string, minutes: number) => void;
    /** Clic dans le bandeau des journées entières, hors d'un événement. */
    onAllDaySlot?: (day: string) => void;
    /** Clic sur un événement. */
    onOpen?: (occurrence: CalendarOccurrence) => void;
    /** Rappels en attente, affichés sur le bouton « Rappels ». */
    reminderCount?: number;
  }

  let {
    calendar,
    search,
    registry,
    context,
    onSlot,
    onAllDaySlot,
    onOpen,
    reminderCount = 0,
  }: Props = $props();

  let searchInput: HTMLInputElement | null = $state(null);

  // Focus demandé (« / », palette).
  $effect(() => {
    if (search.focusRequest > 0) searchInput?.focus();
  });

  function onSearchKey(e: KeyboardEvent): void {
    if (e.isComposing) return;
    if (e.key === "Enter") {
      e.preventDefault();
      void search.submit();
    } else if (e.key === "Escape") {
      e.preventDefault();
      search.close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      document.querySelector<HTMLButtonElement>(".calendar .result")?.focus();
    }
  }

  /** Résultat choisi : la recherche se referme sur le jour de l'événement. */
  function pick(result: CalendarOccurrence): void {
    search.close();
    void calendar.openDay(CalendarSearchState.dayOf(result));
  }

  function closeSearch(): void {
    search.close();
    searchInput?.focus();
  }

  const MINUTES_PER_DAY = 1440;
  /** Heure affichée en haut de la grille à l'ouverture (hors aujourd'hui). */
  const FIRST_HOUR = 7;

  // Le registre n'est pas réactif : relecture à chaque modification.
  const watch = new RegistryWatch(() => registry);

  function describe(id: string, label?: string) {
    void watch.version;
    return describeCommand(registry, id, context, label);
  }

  const bar = $derived(calendarToolbar(calendar.view));
  const searchAction = $derived(describe(bar.search.command, bar.search.label?.()));
  const locale = $derived(calendar.locale);
  const days = $derived(calendar.days);
  const title = $derived.by(() => {
    if (calendar.view === "month") {
      return formatDay(startOfMonth(calendar.anchor), locale, { month: "long", year: "numeric" });
    }
    if (calendar.view === "agenda") {
      return m.calendar_planning_from({
        day: formatDay(calendar.anchor, locale, { day: "numeric", month: "long", year: "numeric" }),
      });
    }
    return periodTitle(days, locale);
  });
  const hours = Array.from({ length: 24 }, (_, h) => h);

  const titleOf = (o: CalendarOccurrence): string => o.title.trim() || m.calendar_no_title();

  /** Barres du bandeau : journées entières et événements d'au moins
   * 24 heures. */
  const band = $derived(
    bandRows(
      calendar.occurrences.flatMap((o, i) => {
        if (!inBand(o)) return [];
        const span = bandSpan(o, days);
        return span === null ? [] : [{ key: String(i), occurrence: o, ...span }];
      }),
    ),
  );
  const bandHeight = $derived(band.reduce((n, b) => Math.max(n, b.row + 1), 0));

  /** Morceaux des autres événements, placés jour par jour. */
  const columns = $derived.by(() => {
    const perDay = new Map<
      string,
      { key: string; occurrence: CalendarOccurrence; segment: Segment }[]
    >(days.map((d) => [d, []]));
    calendar.occurrences.forEach((o, i) => {
      if (inBand(o)) return;
      for (const segment of timedSegments(o, days)) {
        perDay.get(segment.day)?.push({ key: `${i}:${segment.day}`, occurrence: o, segment });
      }
    });
    return days.map((day) => {
      const items = perDay.get(day) ?? [];
      const placed = new Map(
        layoutColumns(
          items.map((x) => ({ key: x.key, start: x.segment.start, end: x.segment.end })),
        ).map((p) => [p.key, p]),
      );
      return {
        day,
        events: items.map((x) => ({ ...x, place: placed.get(x.key) })),
      };
    });
  });

  function colorOf(o: CalendarOccurrence): { background: string; text: string } | null {
    return calendar.calendarOf(o.calendar)?.color ?? null;
  }

  function timedLabel(o: CalendarOccurrence): string {
    const range = m.calendar_event_range({
      start: formatTime(o.start, locale),
      end: formatTime(o.end, locale),
    });
    const parts = [titleOf(o), range];
    if (o.start.slice(0, 10) !== o.end.slice(0, 10)) {
      parts[1] = m.calendar_event_day_range({
        start: `${formatDay(o.start.slice(0, 10), locale, { day: "numeric", month: "long" })} ${formatTime(o.start, locale)}`,
        end: `${formatDay(o.end.slice(0, 10), locale, { day: "numeric", month: "long" })} ${formatTime(o.end, locale)}`,
      });
    }
    if (o.location.trim() !== "") parts.push(o.location);
    return parts.join(", ");
  }

  function bandLabel(o: CalendarOccurrence): string {
    const first = o.start.slice(0, 10);
    let last = o.end.slice(0, 10);
    if (o.end.endsWith("T00:00:00") && last > first) last = addDays(last, -1);
    const parts = [titleOf(o)];
    if (last !== first) {
      parts.push(
        m.calendar_event_day_range({
          start: formatDay(first, locale, { day: "numeric", month: "long" }),
          end: formatDay(last, locale, { day: "numeric", month: "long" }),
        }),
      );
    } else if (!o.all_day) {
      parts.push(timedLabel(o));
    } else {
      parts.push(m.calendar_all_day());
    }
    if (o.location.trim() !== "") parts.push(o.location);
    return parts.join(", ");
  }

  const pct = (minutes: number): string => `${(minutes / MINUTES_PER_DAY) * 100}%`;

  /** Pas des créneaux proposés au survol et au clic, en minutes. */
  const SLOT = 30;
  /** Heure proposée par un créneau activé au clavier. */
  const KEYBOARD_MINUTES = 9 * 60;

  /** Créneau survolé : jour et début (minutes depuis minuit). */
  let hovered = $state<{ day: string; start: number } | null>(null);

  /** Minutes depuis minuit sous le pointeur, dans la colonne d'un jour. */
  function minutesAt(e: MouseEvent): number {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const ratio = rect.height > 0 ? (e.clientY - rect.top) / rect.height : 0;
    return Math.min(Math.max(Math.floor(ratio * MINUTES_PER_DAY), 0), MINUTES_PER_DAY - 1);
  }

  function hover(day: string, e: MouseEvent): void {
    hovered = { day, start: Math.floor(minutesAt(e) / SLOT) * SLOT };
  }

  function slotClick(day: string, e: MouseEvent): void {
    // Activé au clavier (sans pointeur) : le matin.
    onSlot?.(day, e.detail === 0 ? KEYBOARD_MINUTES : minutesAt(e));
  }

  function clock(minutes: number): string {
    const h = String(Math.floor(minutes / 60)).padStart(2, "0");
    const mi = String(minutes % 60).padStart(2, "0");
    return `2000-01-01T${h}:${mi}:00`;
  }

  let scroller: HTMLDivElement | undefined = $state();

  onMount(() => {
    // Heure actuelle tenue à jour (ligne, changement de jour).
    const timer = setInterval(() => calendar.tick(), 30_000);
    return () => clearInterval(timer);
  });

  // Grille des heures affichée (ouverture, retour depuis le mois ou le
  // planning) : défilée vers l'heure actuelle, ou le début de journée.
  $effect(() => {
    const grid = scroller;
    if (grid === undefined) return;
    untrack(() => {
      const minutes = calendar.showsToday ? Math.max(calendar.nowMinutes - 60, 0) : FIRST_HOUR * 60;
      grid.scrollTop = (minutes / MINUTES_PER_DAY) * grid.scrollHeight;
    });
  });
</script>

<div class="calendar" style:--days={days.length}>
  <div class="toolbar" role="toolbar" aria-label={m.calendar_toolbar()}>
    {#each bar.navigation as action (action.command)}
      {@const d = describe(action.command, action.label?.())}
      {@const today = action.command === "calendar.today"}
      <button
        class="btn"
        class:icon-only={!today}
        type="button"
        title={d?.tooltip}
        aria-label={today ? undefined : d?.label}
        disabled={!d?.enabled}
        onclick={() => void registry.execute(action.command, context)}
      >
        <action.icon size={16} aria-hidden="true" />
        {#if today}<span>{d?.label}</span>{/if}
      </button>
    {/each}
    <h1 class="title" aria-live="polite">{title}</h1>
    <div class="views" role="group" aria-label={m.calendar_views()}>
      {#each bar.views as action (action.command)}
        {@const d = describe(action.command, action.label?.())}
        {@const pressed = action.command === `calendar.${calendar.view}`}
        <button
          class="btn view"
          class:pressed
          type="button"
          title={d?.tooltip}
          aria-pressed={pressed}
          onclick={() => void registry.execute(action.command, context)}
        >
          <action.icon size={16} aria-hidden="true" />
          <span>{d?.label}</span>
        </button>
      {/each}
    </div>
    <div class="search-box" role="search">
      <bar.search.icon size={16} aria-hidden="true" />
      <input
        bind:this={searchInput}
        type="search"
        aria-label={searchAction?.label}
        title={searchAction?.tooltip}
        placeholder={m.calendar_search_placeholder()}
        value={search.query}
        oninput={(e) => search.setQuery(e.currentTarget.value)}
        onkeydown={onSearchKey}
        autocomplete="off"
        spellcheck="false"
      />
      {#if search.query !== ""}
        <button
          class="btn-icon"
          type="button"
          aria-label={m.calendar_search_close()}
          title={m.calendar_search_close()}
          onclick={closeSearch}
        >
          <XIcon size={16} aria-hidden="true" />
        </button>
      {/if}
    </div>
    {#if bar.reminders}
      {@const d = describe(bar.reminders.command, bar.reminders.label?.())}
      <button
        class="btn"
        type="button"
        title={d?.tooltip}
        onclick={() => void registry.execute(bar.reminders.command, context)}
      >
        <bar.reminders.icon size={16} aria-hidden="true" />
        <span
          >{reminderCount > 0 ? m.reminders_button_count({ count: reminderCount }) : d?.label}</span
        >
      </button>
    {/if}
  </div>

  {#if calendar.error !== null}
    <p class="notice error" role="alert">{m.calendar_load_error({ error: calendar.error })}</p>
  {/if}
  {#if calendar.failed.length > 0}
    <p class="notice" role="status">{m.calendar_failed({ count: calendar.failed.length })}</p>
  {/if}
  {#if calendar.truncated}
    <p class="notice" role="status">{m.calendar_truncated()}</p>
  {/if}

  {#if search.active}
    <CalendarSearchResults {calendar} {search} onPick={pick} onClose={closeSearch} />
  {:else if calendar.view === "month"}
    <CalendarMonth {calendar} />
  {:else if calendar.view === "agenda"}
    <CalendarPlanning {calendar} />
  {:else}
    <div class="scroll" bind:this={scroller}>
      <div class="sticky">
        <div class="row head">
          <div class="gutter"></div>
          {#each days as day (day)}
            {@const today = day === calendar.today}
            <div class="day-head" class:today>
              <span class="weekday">{formatDay(day, locale, { weekday: "short" })}</span>
              <span class="number" aria-current={today ? "date" : undefined}
                >{formatDay(day, locale, { day: "numeric" })}</span
              >
              <span class="visually-hidden"
                >{formatDay(day, locale, { month: "long", year: "numeric" })}</span
              >
            </div>
          {/each}
        </div>
        <div class="row band-row">
          <div class="gutter band-label">{m.calendar_all_day()}</div>
          <ul
            class="band"
            aria-label={m.calendar_all_day_band()}
            style:--band-rows={Math.max(bandHeight, 1)}
          >
            {#if onAllDaySlot}
              {#each days as day, i (day)}
                <li class="band-slot" style:grid-column={i + 1} style:grid-row="1 / -1">
                  <button
                    class="slot-button"
                    type="button"
                    tabindex="-1"
                    title={m.event_create_all_day({
                      day: formatDay(day, locale, {
                        weekday: "long",
                        day: "numeric",
                        month: "long",
                      }),
                    })}
                    aria-label={m.event_create_all_day({
                      day: formatDay(day, locale, {
                        weekday: "long",
                        day: "numeric",
                        month: "long",
                      }),
                    })}
                    onclick={() => onAllDaySlot(day)}
                  ></button>
                </li>
              {/each}
            {/if}
            {#each band as bar (bar.key)}
              {@const color = colorOf(bar.occurrence)}
              <li
                class="bar"
                class:starts-before={bar.startsBefore}
                class:ends-after={bar.endsAfter}
                style:grid-column="{bar.first + 1} / {bar.last + 2}"
                style:grid-row={bar.row + 1}
                style:background={color?.background ?? "var(--color-accent)"}
                style:color={color?.text ?? "var(--color-text-on-accent)"}
              >
                <button
                  class="event-button"
                  type="button"
                  title={bandLabel(bar.occurrence)}
                  aria-label={m.event_open({ event: bandLabel(bar.occurrence) })}
                  onclick={() => onOpen?.(bar.occurrence)}
                >
                  <span class="event-title">{titleOf(bar.occurrence)}</span>
                </button>
              </li>
            {/each}
          </ul>
        </div>
      </div>

      <div class="row hours">
        <div class="gutter hour-labels" aria-hidden="true">
          {#each hours as hour (hour)}
            <span class="hour-label">{hour === 0 ? "" : formatHour(hour, locale)}</span>
          {/each}
        </div>
        {#each columns as column (column.day)}
          {@const today = column.day === calendar.today}
          <ul
            class="day-column"
            class:today
            aria-label={m.calendar_events_of({
              day: formatDay(column.day, locale, {
                weekday: "long",
                day: "numeric",
                month: "long",
              }),
            })}
          >
            {#if onSlot}
              <li class="slots">
                <button
                  class="slot-button"
                  type="button"
                  tabindex="-1"
                  aria-label={m.event_create_at({
                    day: formatDay(column.day, locale, {
                      weekday: "long",
                      day: "numeric",
                      month: "long",
                    }),
                    time: formatTime(clock(KEYBOARD_MINUTES), locale),
                  })}
                  onmousemove={(e) => hover(column.day, e)}
                  onmouseleave={() => (hovered = null)}
                  onclick={(e) => slotClick(column.day, e)}
                ></button>
              </li>
              {#if hovered !== null && hovered.day === column.day}
                <li
                  class="ghost"
                  aria-hidden="true"
                  style:top={pct(hovered.start)}
                  style:height={pct(60)}
                >
                  + {formatTime(clock(hovered.start), locale)}
                </li>
              {/if}
            {/if}
            {#each column.events as event (event.key)}
              {@const o = event.occurrence}
              {@const place = event.place}
              {@const color = colorOf(o)}
              {@const height = Math.max(event.segment.end - event.segment.start, MIN_EVENT_MINUTES)}
              <li
                class="event"
                class:short={height < 45}
                class:starts-before={event.segment.startsBefore}
                class:ends-after={event.segment.endsAfter}
                style:top={pct(event.segment.start)}
                style:height={pct(height)}
                style:left="{((place?.column ?? 0) / (place?.columns ?? 1)) * 100}%"
                style:width="{((place?.span ?? 1) / (place?.columns ?? 1)) * 100}%"
                style:background={color?.background ?? "var(--color-accent)"}
                style:color={color?.text ?? "var(--color-text-on-accent)"}
              >
                <button
                  class="event-button"
                  class:short={height < 45}
                  type="button"
                  title={timedLabel(o)}
                  aria-label={m.event_open({ event: timedLabel(o) })}
                  onclick={() => onOpen?.(o)}
                >
                  <span class="event-title">{titleOf(o)}</span>
                  <span class="event-time"
                    >{m.calendar_event_range({
                      start: formatTime(o.start, locale),
                      end: formatTime(o.end, locale),
                    })}</span
                  >
                  {#if o.location.trim() !== ""}<span class="event-place">{o.location}</span>{/if}
                </button>
              </li>
            {/each}
            {#if today}
              <li
                class="now"
                style:top={pct(calendar.nowMinutes)}
                aria-label={m.calendar_now({
                  time: formatTime(
                    `${column.day}T${String(Math.floor(calendar.nowMinutes / 60)).padStart(2, "0")}:${String(calendar.nowMinutes % 60).padStart(2, "0")}:00`,
                    locale,
                  ),
                })}
              ></li>
            {/if}
          </ul>
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .calendar {
    --gutter: calc(var(--space-8) + var(--space-6));
    --hour-height: calc(var(--space-6) * 2);
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border-bottom: var(--border-width) solid var(--color-border);
  }

  .icon-only {
    padding: var(--space-1) var(--space-2);
  }

  .title {
    flex: 1 1 auto;
    min-width: 0;
    margin: 0 var(--space-2);
    font-size: var(--font-size-xl);
    font-weight: var(--font-weight-bold);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .views {
    display: inline-flex;
  }

  .view {
    border-radius: 0;
  }

  .view:first-child {
    border-radius: var(--radius) 0 0 var(--radius);
  }

  .view:last-child {
    border-radius: 0 var(--radius) var(--radius) 0;
  }

  .view + .view {
    margin-left: calc(-1 * var(--border-width));
  }

  .view.pressed {
    background: var(--color-selected);
    font-weight: var(--font-weight-bold);
  }

  .search-box {
    display: flex;
    flex: 0 1 calc(var(--space-8) * 7);
    align-items: center;
    gap: var(--space-1);
    min-width: calc(var(--space-8) * 4);
    padding: 0 var(--space-1) 0 var(--space-2);
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius);
    background: var(--color-surface);
    color: var(--color-text-muted);
  }

  .search-box:focus-within {
    outline: 2px solid var(--color-focus);
    outline-offset: 1px;
  }

  .search-box input {
    flex: 1 1 auto;
    min-width: 0;
    padding: var(--space-1) 0;
    border: none;
    background: transparent;
    color: var(--color-text);
    font: inherit;
  }

  .search-box input:focus-visible {
    outline: none;
  }

  .notice {
    margin: 0;
    padding: var(--space-2) var(--space-4);
    background: var(--color-warning-bg);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
  }

  .notice.error {
    background: var(--color-danger-bg);
    color: var(--color-danger);
  }

  .scroll {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
  }

  .sticky {
    position: sticky;
    top: 0;
    z-index: 3;
    background: var(--color-bg);
    border-bottom: var(--border-width) solid var(--color-border-strong);
  }

  .row {
    display: grid;
    grid-template-columns: var(--gutter) repeat(var(--days), minmax(0, 1fr));
  }

  .gutter {
    min-width: 0;
  }

  .day-head {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: var(--space-2) 0 var(--space-1);
    border-left: var(--border-width) solid var(--color-border);
  }

  .weekday {
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    text-transform: uppercase;
  }

  .number {
    min-width: calc(var(--space-6) + var(--space-1));
    padding: 0 var(--space-1);
    border-radius: var(--radius-lg);
    font-size: var(--font-size-lg);
    font-weight: var(--font-weight-medium);
    text-align: center;
  }

  .day-head.today .number {
    background: var(--color-accent);
    color: var(--color-text-on-accent);
  }

  .day-head.today .weekday {
    color: var(--color-accent);
    font-weight: var(--font-weight-bold);
  }

  .band-row {
    border-top: var(--border-width) solid var(--color-border);
  }

  .band-label {
    padding: var(--space-1);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    text-align: right;
  }

  .band {
    grid-column: 2 / -1;
    display: grid;
    grid-template-columns: repeat(var(--days), minmax(0, 1fr));
    grid-template-rows: repeat(var(--band-rows), auto);
    gap: 2px 0;
    min-height: calc(var(--space-6) + var(--space-1));
    margin: 0;
    padding: 2px 0;
    list-style: none;
  }

  .band-slot {
    position: relative;
    z-index: 0;
    margin: -2px 0;
  }

  .slots {
    position: absolute;
    inset: 0;
    z-index: 0;
  }

  .slot-button {
    display: block;
    width: 100%;
    height: 100%;
    min-height: calc(var(--space-6) + var(--space-1));
    margin: 0;
    padding: 0;
    border: none;
    background: transparent;
    cursor: pointer;
  }

  /* Focus rendu au créneau après la création rapide : dans la colonne. */
  .slot-button:focus-visible {
    outline-offset: -2px;
  }

  .band-slot .slot-button:hover {
    background: var(--color-hover);
  }

  .ghost {
    position: absolute;
    left: 2px;
    right: 2px;
    z-index: 1;
    padding: 2px var(--space-1);
    border: var(--border-width) dashed var(--color-accent);
    border-radius: var(--radius-sm);
    background: var(--color-selected);
    color: var(--color-accent);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-bold);
    pointer-events: none;
  }

  .event-button {
    display: flex;
    flex-direction: column;
    gap: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    padding: 0;
    border: none;
    background: transparent;
    color: inherit;
    font: inherit;
    line-height: inherit;
    text-align: left;
    overflow: hidden;
    cursor: pointer;
  }

  .event-button.short {
    flex-direction: row;
    flex-wrap: wrap;
    column-gap: var(--space-1);
  }

  .event:hover,
  .bar:hover {
    filter: brightness(0.94);
  }

  .bar {
    position: relative;
    z-index: 1;
    margin: 0 2px;
    padding: 1px var(--space-2);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-sm);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .bar.starts-before {
    margin-left: 0;
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
  }

  .bar.ends-after {
    margin-right: 0;
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }

  .hours {
    position: relative;
  }

  .hour-labels {
    display: flex;
    flex-direction: column;
  }

  .hour-label {
    height: var(--hour-height);
    padding-right: var(--space-2);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    text-align: right;
    transform: translateY(-0.6em);
  }

  .day-column {
    position: relative;
    height: calc(24 * var(--hour-height));
    margin: 0;
    padding: 0;
    list-style: none;
    border-left: var(--border-width) solid var(--color-border);
    background-image: repeating-linear-gradient(
      to bottom,
      var(--color-border) 0 var(--border-width),
      transparent var(--border-width) var(--hour-height)
    );
  }

  .day-column.today {
    background-color: var(--color-surface);
  }

  .event {
    position: absolute;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: 0;
    padding: 2px var(--space-1);
    border-radius: var(--radius-sm);
    box-shadow: 0 0 0 1px var(--color-bg);
    font-size: var(--font-size-xs);
    line-height: 1.25;
    overflow: hidden;
  }

  .event.short {
    flex-direction: row;
    flex-wrap: wrap;
    column-gap: var(--space-1);
  }

  .event.starts-before {
    border-top-left-radius: 0;
    border-top-right-radius: 0;
  }

  .event.ends-after {
    border-bottom-left-radius: 0;
    border-bottom-right-radius: 0;
  }

  .event-title {
    font-weight: var(--font-weight-bold);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .event-time,
  .event-place {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .now {
    position: absolute;
    left: 0;
    right: 0;
    z-index: 2;
    height: 2px;
    background: var(--color-danger);
    pointer-events: none;
  }

  .now::before {
    content: "";
    position: absolute;
    left: calc(-1 * var(--space-1));
    top: -4px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--color-danger);
  }
</style>

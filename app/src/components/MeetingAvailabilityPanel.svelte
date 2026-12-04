<script lang="ts">
  // Disponibilités d'une réunion, dans son dialogue : bouton « Trouver un
  // créneau », puis un bandeau par personne (vous, puis chaque
  // participant) pour le jour de la réunion, de 8 h à 19 h, et les
  // créneaux libres proposés ; cliquer un créneau règle l'horaire de la
  // réunion. Les disponibilités sont relues quand les participants ou
  // l'horaire changent. Présentation seulement : Rust décide de tout.
  import CalendarSearchIcon from "@lucide/svelte/icons/calendar-search";
  import RefreshIcon from "@lucide/svelte/icons/refresh-cw";
  import { m } from "../lib/paraglide/messages.js";
  import type { EventEditorState } from "../lib/event-editor.svelte";
  import {
    busyBlocks,
    slotLabel,
    sourceNotice,
    type MeetingAvailability,
  } from "../lib/meeting-availability.svelte";
  import { formatDay, formatTime } from "../lib/calendar-format";

  interface Props {
    editor: EventEditorState;
    availability: MeetingAvailability;
    locale: string;
  }

  let { editor, availability, locale }: Props = $props();

  /** Délai avant de relire après une saisie. */
  const RELOAD_DELAY_MS = 400;

  let open = $state(false);
  const form = $derived(editor.form);
  const day = $derived(form.startDate);
  /** La réunion modifiée n'occupe pas son propre créneau. */
  const exclude = $derived(editor.editing?.uid ?? null);
  /** Ce qui fait relire les disponibilités. */
  const inputs = $derived(
    JSON.stringify([
      form.attendees.map((a) => a.address),
      form.allDay,
      form.startDate,
      form.startTime,
      form.endDate,
      form.endTime,
      editor.sender,
    ]),
  );
  const rows = $derived(availability.result === null ? [] : availability.rows(day));
  const meeting = $derived(
    form.allDay || form.startTime === "" || form.endTime === ""
      ? []
      : busyBlocks(
          [
            {
              start: `${form.startDate}T${form.startTime}:00`,
              end: `${form.endDate}T${form.endTime}:00`,
            },
          ],
          day,
        ),
  );
  const notice = $derived(
    availability.result === null ? null : sourceNotice(availability.result.source),
  );

  $effect(() => {
    if (!open) return;
    void inputs;
    const timer = setTimeout(
      () => void availability.load(editor.form, editor.sender, exclude),
      RELOAD_DELAY_MS,
    );
    return () => clearTimeout(timer);
  });

  // Dialogue refermé : panneau refermé, réponse oubliée.
  $effect(() => {
    if (editor.mode !== "edit") {
      open = false;
      availability.reset();
    }
  });

  /** Nom affiché d'un participant (son adresse sinon). */
  function personLabel(label: string): string {
    const attendee = form.attendees.find((a) => a.address === label);
    return attendee === undefined ? label : attendee.name || attendee.address;
  }

  function dayTitle(): string {
    try {
      return formatDay(day, locale, { weekday: "long", day: "numeric", month: "long" });
    } catch {
      return day;
    }
  }
</script>

{#if !open}
  <button class="btn find" type="button" onclick={() => (open = true)}>
    <CalendarSearchIcon size={16} aria-hidden="true" />
    {m.availability_find()}
  </button>
{:else}
  <section class="availability" aria-label={m.availability_title({ day: dayTitle() })}>
    <div class="head">
      <h3>{m.availability_title({ day: dayTitle() })}</h3>
      <button
        class="btn"
        type="button"
        disabled={availability.loading}
        onclick={() => void availability.load(editor.form, editor.sender, exclude)}
      >
        <RefreshIcon size={14} aria-hidden="true" />
        {m.availability_refresh()}
      </button>
    </div>

    {#if availability.loading && availability.result === null}
      <p class="note" role="status">{m.availability_loading()}</p>
    {/if}
    {#if availability.error !== null}
      <p class="error" role="alert">{availability.error}</p>
    {/if}

    {#if availability.result !== null}
      {#if notice !== null}
        <p class="note">{notice}</p>
      {/if}
      {#if availability.result.own_incomplete}
        <p class="note">{m.availability_incomplete()}</p>
      {/if}

      <ul class="band">
        {#each rows as row, i (i)}
          {@const name = i === 0 ? row.label : personLabel(row.label)}
          <li class="row">
            <!-- Infobulle : l'adresse seule, la seule information fiable. -->
            <span class="who" title={row.label}>{name}</span>
            <span class="track" class:unknown={!row.known}>
              {#if !row.known}
                <span class="unknown-text">{m.availability_unknown()}</span>
              {/if}
              {#each row.blocks as block, j (j)}
                <span
                  class="busy"
                  style:left="{block.left}%"
                  style:width="{block.width}%"
                  title={m.availability_busy({
                    start: formatTime(block.start, locale),
                    end: formatTime(block.end, locale),
                  })}
                ></span>
              {/each}
              {#each meeting as block, j (j)}
                <span
                  class="meeting"
                  style:left="{block.left}%"
                  style:width="{block.width}%"
                  title={m.availability_meeting({
                    start: formatTime(block.start, locale),
                    end: formatTime(block.end, locale),
                  })}
                ></span>
              {/each}
            </span>
          </li>
        {/each}
      </ul>

      <h4>{m.availability_suggestions()}</h4>
      {#if availability.result.suggestions.length === 0}
        <p class="note">{m.availability_none()}</p>
      {:else}
        <ul class="suggestions">
          {#each availability.result.suggestions as slot (slot.start)}
            <li>
              <button class="btn chip" type="button" onclick={() => editor.setSlot(slot)}>
                {slotLabel(slot, locale)}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  </section>
{/if}

<style>
  .find {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }

  .availability {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3);
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius);
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }

  .head .btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  h3,
  h4 {
    margin: 0;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  .note {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }

  .band,
  .suggestions {
    display: flex;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .band {
    flex-direction: column;
    gap: var(--space-1);
  }

  .row {
    display: grid;
    grid-template-columns: minmax(9em, min(14em, 35%)) minmax(0, 1fr);
    align-items: center;
    gap: var(--space-2);
  }

  .who {
    overflow: hidden;
    font-size: var(--font-size-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .track {
    position: relative;
    height: 1.25rem;
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius-sm);
    background: var(--color-surface);
  }

  .track.unknown {
    background: var(--color-hover);
  }

  .unknown-text {
    position: absolute;
    inset: 0;
    padding: 0 var(--space-2);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    line-height: 1.25rem;
  }

  .busy {
    position: absolute;
    top: 0;
    bottom: 0;
    border-radius: var(--radius-sm);
    background: var(--color-text-muted);
    opacity: 0.6;
  }

  .meeting {
    position: absolute;
    top: 0;
    bottom: 0;
    border: 2px solid var(--color-accent);
    border-radius: var(--radius-sm);
  }

  .suggestions {
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .chip {
    font-size: var(--font-size-sm);
  }
</style>

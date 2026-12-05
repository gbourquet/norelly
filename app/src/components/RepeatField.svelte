<script lang="ts">
  // Champ « Répéter » d'un événement ou d'une tâche : choix simple (ne se
  // répète pas, chaque jour, chaque semaine le <jour>, chaque mois,
  // chaque année), personnalisée (intervalle, jours de la semaine, fin),
  // ou répétition reçue d'ailleurs, gardée telle quelle. Rust revalide la
  // répétition.
  import { m } from "../lib/paraglide/messages.js";
  import {
    WEEKDAYS,
    presetLabel,
    repeatSummary,
    weekdayName,
    type RepeatForm,
    type RepeatPreset,
  } from "../lib/repeat";

  interface Props {
    /** Saisie de la répétition, modifiée sur place. */
    repeat: RepeatForm;
    /** Jour `AAAA-MM-JJ` d'où part la répétition (début, échéance). */
    start: string;
    /** Langue des libellés. */
    locale: string;
    /** Choix dans la liste (la personnalisée part du choix précédent). */
    onPreset: (preset: RepeatPreset) => void;
    disabled?: boolean;
  }

  let { repeat = $bindable(), start, locale, onPreset, disabled = false }: Props = $props();

  const SIMPLE_PRESETS = ["daily", "weekly", "monthly", "yearly"] as const;
</script>

<label class="field">
  <span>{m.event_field_repeat()}</span>
  <select
    class="input"
    value={repeat.preset}
    {disabled}
    onchange={(e) => onPreset(e.currentTarget.value as RepeatPreset)}
  >
    {#if repeat.kept !== null}
      <option value="kept">{repeatSummary(repeat.kept, start, locale)}</option>
    {/if}
    <option value="never">{m.repeat_never()}</option>
    {#each SIMPLE_PRESETS as preset (preset)}
      <option value={preset}>{presetLabel(preset, start, locale)}</option>
    {/each}
    <option value="custom">{m.repeat_custom()}</option>
  </select>
</label>
{#if repeat.preset === "kept"}
  <p class="note">{m.repeat_kept()}</p>
{:else if repeat.preset === "custom"}
  <div class="custom">
    <div class="row">
      <label class="field interval">
        <span>{m.repeat_interval()}</span>
        <input
          class="input"
          type="number"
          min="1"
          max="1000"
          step="1"
          required
          {disabled}
          bind:value={repeat.interval}
        />
      </label>
      <label class="field">
        <span>{m.repeat_unit()}</span>
        <select class="input" {disabled} bind:value={repeat.frequency}>
          <option value="daily">{m.repeat_unit_days()}</option>
          <option value="weekly">{m.repeat_unit_weeks()}</option>
          <option value="monthly">{m.repeat_unit_months()}</option>
          <option value="yearly">{m.repeat_unit_years()}</option>
        </select>
      </label>
    </div>
    {#if repeat.frequency === "weekly"}
      <fieldset>
        <legend>{m.repeat_on_days()}</legend>
        <div class="days">
          {#each WEEKDAYS as day (day)}
            <label class="day" title={weekdayName(day, locale, "long")}>
              <input type="checkbox" value={day} {disabled} bind:group={repeat.weekdays} />
              <span>{weekdayName(day, locale, "short")}</span>
            </label>
          {/each}
        </div>
      </fieldset>
    {/if}
    <fieldset>
      <legend>{m.repeat_ends()}</legend>
      <div class="ends">
        <label class="check">
          <input type="radio" name="repeat-end" value="never" {disabled} bind:group={repeat.end} />
          <span>{m.repeat_end_never()}</span>
        </label>
        <div class="row">
          <label class="check">
            <input
              type="radio"
              name="repeat-end"
              value="on_date"
              {disabled}
              bind:group={repeat.end}
            />
            <span>{m.repeat_end_on()}</span>
          </label>
          <input
            class="input end-input"
            type="date"
            aria-label={m.repeat_end_on_date()}
            bind:value={repeat.until}
            disabled={disabled || repeat.end !== "on_date"}
            required={repeat.end === "on_date"}
          />
        </div>
        <div class="row">
          <label class="check">
            <input
              type="radio"
              name="repeat-end"
              value="after"
              {disabled}
              bind:group={repeat.end}
            />
            <span>{m.repeat_end_after()}</span>
          </label>
          <input
            class="input count"
            type="number"
            min="1"
            max="10000"
            step="1"
            aria-label={m.repeat_end_count()}
            bind:value={repeat.count}
            disabled={disabled || repeat.end !== "after"}
            required={repeat.end === "after"}
          />
          <span>{m.repeat_times()}</span>
        </div>
      </div>
    </fieldset>
  </div>
{/if}

<style>
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  fieldset {
    margin: 0;
    padding: 0;
    border: none;
    min-width: 0;
  }

  legend {
    margin-bottom: var(--space-1);
    padding: 0;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .row .input {
    flex: 1 1 auto;
    min-width: 0;
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    cursor: pointer;
  }

  .note {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .custom {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-3);
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius);
  }

  .custom .row {
    align-items: flex-end;
    flex-wrap: wrap;
  }

  .interval {
    flex: 0 0 7em;
  }

  .days {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .day {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-1) var(--space-2);
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius);
    cursor: pointer;
  }

  .ends {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .ends .check {
    flex: 0 0 6em;
  }

  .ends .row .end-input {
    flex: 0 1 12em;
  }

  .ends .row .count {
    flex: 0 0 6em;
  }
</style>

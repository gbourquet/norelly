<script lang="ts">
  // Dialogue complet d'un événement : titre, agenda, journée entière,
  // début et fin avec leur fuseau, lieu, lien de visio, description,
  // occupé ou libre. Création ou modification ; Rust revalide tout.
  import { m } from "../lib/paraglide/messages.js";
  import Modal from "./Modal.svelte";
  import type { AccountDto, CalendarDto } from "../lib/ipc/api";
  import { timeZoneChoices, type EventEditorState } from "../lib/event-editor.svelte";

  interface Props {
    editor: EventEditorState;
    calendars: CalendarDto[];
    accounts: AccountDto[];
    /** Fuseau de l'utilisateur. */
    zone: string;
  }

  let { editor, calendars, accounts, zone }: Props = $props();

  const form = $derived(editor.form);
  const zones = $derived(timeZoneChoices([zone, form.zone, form.endZone]));
  /** Un fuseau distinct pour la fin (vol, train de nuit). */
  let otherEndZone = $state(false);

  $effect(() => {
    if (editor.mode === "edit") otherEndZone = form.endZone !== "" && form.endZone !== form.zone;
  });

  function calendarLabel(calendar: CalendarDto): string {
    const owner = calendar.owner;
    if (owner.kind !== "account") return calendar.name;
    const address = accounts.find((a) => a.id === owner.account)?.address;
    return address === undefined ? calendar.name : `${calendar.name} (${address})`;
  }

  function setZone(value: string): void {
    form.zone = value;
    if (!otherEndZone) form.endZone = value;
  }

  function setOtherEndZone(on: boolean): void {
    otherEndZone = on;
    if (!on) form.endZone = form.zone;
  }

  async function submit(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    await editor.save();
  }
</script>

<Modal
  open={editor.mode === "edit"}
  title={editor.editing === null ? m.event_new_title() : m.event_edit_title()}
  width="580px"
  locked={editor.busy}
  onClose={() => editor.close()}
>
  <form class="event-form" onsubmit={(e) => void submit(e)}>
    <label class="field">
      <span>{m.event_field_title()}</span>
      <input
        class="input"
        type="text"
        bind:value={form.title}
        placeholder={m.event_title_placeholder()}
        maxlength={1000}
      />
    </label>

    <label class="field">
      <span>{m.event_field_calendar()}</span>
      <select class="input" bind:value={form.calendar}>
        {#each calendars as calendar (calendar.id)}
          <option value={calendar.id}>{calendarLabel(calendar)}</option>
        {/each}
      </select>
    </label>

    <label class="check">
      <input type="checkbox" bind:checked={form.allDay} />
      <span>{m.event_field_all_day()}</span>
    </label>

    <div class="times">
      <fieldset>
        <legend>{m.event_field_start()}</legend>
        <div class="row">
          <input
            class="input"
            type="date"
            aria-label={m.event_start_date()}
            value={form.startDate}
            required
            onchange={(e) => editor.setStart(e.currentTarget.value, form.startTime)}
          />
          {#if !form.allDay}
            <input
              class="input time"
              type="time"
              step="300"
              aria-label={m.event_start_time()}
              value={form.startTime}
              required
              onchange={(e) => editor.setStart(form.startDate, e.currentTarget.value)}
            />
          {/if}
        </div>
      </fieldset>
      <fieldset>
        <legend>{m.event_field_end()}</legend>
        <div class="row">
          <input
            class="input"
            type="date"
            aria-label={m.event_end_date()}
            bind:value={form.endDate}
            required
          />
          {#if !form.allDay}
            <input
              class="input time"
              type="time"
              step="300"
              aria-label={m.event_end_time()}
              bind:value={form.endTime}
              required
            />
          {/if}
        </div>
      </fieldset>
    </div>

    {#if !form.allDay}
      <div class="zones">
        <label class="field">
          <span>{otherEndZone ? m.event_field_start() : m.event_field_zone()}</span>
          <select
            class="input"
            aria-label={m.event_field_zone()}
            value={form.zone}
            onchange={(e) => setZone(e.currentTarget.value)}
          >
            {#each zones as z (z)}<option value={z}>{z}</option>{/each}
          </select>
        </label>
        {#if otherEndZone}
          <label class="field">
            <span>{m.event_field_end_zone()}</span>
            <select class="input" bind:value={form.endZone}>
              {#each zones as z (z)}<option value={z}>{z}</option>{/each}
            </select>
          </label>
        {/if}
      </div>
      <label class="check">
        <input
          type="checkbox"
          checked={otherEndZone}
          onchange={(e) => setOtherEndZone(e.currentTarget.checked)}
        />
        <span>{m.event_other_end_zone()}</span>
      </label>
    {/if}

    <label class="field">
      <span>{m.event_field_location()}</span>
      <input class="input" type="text" bind:value={form.location} maxlength={1000} />
    </label>

    <label class="field">
      <span>{m.event_field_conference()}</span>
      <input
        class="input"
        type="url"
        inputmode="url"
        placeholder="https://…"
        bind:value={form.conference}
        maxlength={2048}
      />
    </label>

    <label class="field">
      <span>{m.event_field_description()}</span>
      <textarea class="input description" rows="4" bind:value={form.description}></textarea>
    </label>

    <fieldset class="availability">
      <legend>{m.event_field_availability()}</legend>
      <div class="row">
        <label class="check">
          <input type="radio" name="transparency" value="busy" bind:group={form.transparency} />
          <span>{m.event_busy()}</span>
        </label>
        <label class="check">
          <input type="radio" name="transparency" value="free" bind:group={form.transparency} />
          <span>{m.event_free()}</span>
        </label>
      </div>
    </fieldset>

    {#if editor.error !== null}
      <p class="error" role="alert">{editor.error}</p>
    {/if}

    <div class="actions">
      <button class="btn" type="button" disabled={editor.busy} onclick={() => editor.close()}
        >{m.common_cancel()}</button
      >
      <button class="btn btn-primary" type="submit" disabled={editor.busy}>
        {editor.busy ? m.event_saving() : m.event_save()}
      </button>
    </div>
  </form>
</Modal>

<style>
  .event-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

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

  .times,
  .zones {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: var(--space-3);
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

  .row .time {
    flex: 0 0 7.5em;
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    cursor: pointer;
  }

  .description {
    resize: vertical;
    font: inherit;
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>

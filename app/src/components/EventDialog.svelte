<script lang="ts">
  // Dialogue complet d'un événement : titre, agenda, journée entière,
  // début et fin avec leur fuseau, répétition (choix simple ou
  // personnalisée ; une règle reçue d'ailleurs est gardée), lieu, lien de
  // visio, description, occupé ou libre, participants d'une réunion et
  // compte qui envoie les invitations, disponibilités des participants et
  // créneaux proposés. Création ou modification ; Rust
  // revalide tout.
  import { m } from "../lib/paraglide/messages.js";
  import Modal from "./Modal.svelte";
  import type { AccountDto, CalendarDto } from "../lib/ipc/api";
  import { timeZoneChoices, type EventEditorState } from "../lib/event-editor.svelte";
  import {
    WEEKDAYS,
    presetLabel,
    repeatSummary,
    weekdayName,
    type RepeatPreset,
  } from "../lib/repeat";
  import EventReminders from "./EventReminders.svelte";
  import RecipientInput from "./RecipientInput.svelte";
  import MeetingAvailabilityPanel from "./MeetingAvailabilityPanel.svelte";
  import type { MeetingAvailability } from "../lib/meeting-availability.svelte";

  interface Props {
    editor: EventEditorState;
    calendars: CalendarDto[];
    accounts: AccountDto[];
    /** Fuseau de l'utilisateur. */
    zone: string;
    /** Langue des libellés de la répétition. */
    locale: string;
    /** Disponibilités des participants et créneaux proposés ; absent, le
     * dialogue ne les propose pas. */
    availability?: MeetingAvailability;
  }

  let { editor, calendars, accounts, zone, locale, availability }: Props = $props();

  const SIMPLE_PRESETS = ["daily", "weekly", "monthly", "yearly"] as const;

  const form = $derived(editor.form);
  const repeat = $derived(editor.form.repeat);
  const zones = $derived(timeZoneChoices([zone, form.zone, form.endZone]));
  /** Un fuseau distinct pour la fin (vol, train de nuit). */
  let otherEndZone = $state(false);

  $effect(() => {
    if (editor.mode === "edit") otherEndZone = form.endZone !== "" && form.endZone !== form.zone;
  });

  // Qui envoie les invitations : relu quand l'agenda, le compte ou la
  // présence d'invités change.
  $effect(() => {
    void [editor.mode, form.calendar, editor.sender, form.attendees.length > 0];
    void editor.refreshInvitationRoute();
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

    {#if editor.canInvite && accounts.length > 0}
      <div class="meeting">
        <RecipientInput
          stacked
          label={m.event_field_attendees()}
          recipients={form.attendees}
          suggestions={editor.attendeeSuggestions}
          onAdd={(raw) => editor.addAttendee(raw)}
          onRemove={(i) => editor.removeAttendee(i)}
          onQuery={(text) => void editor.queryAttendees(text)}
        />
        {#if form.attendees.length > 0}
          <label class="field">
            <span>{m.event_field_sender()}</span>
            <select
              class="input"
              value={editor.sender}
              disabled={editor.senderLocked}
              onchange={(e) => (form.sender = Number(e.currentTarget.value))}
            >
              {#each accounts as account (account.id)}
                <option value={account.id}>{account.address}</option>
              {/each}
            </select>
          </label>
          <p class="note">
            {editor.invitationsByServer
              ? m.event_invitations_note_server()
              : m.event_invitations_note()}
          </p>
          {#if availability !== undefined}
            <MeetingAvailabilityPanel {editor} {availability} {locale} />
          {/if}
        {/if}
      </div>
    {:else if editor.organizerName !== null}
      <div class="meeting">
        <p class="note">{m.event_organized_by({ organizer: editor.organizerName })}</p>
        {#if form.attendees.length > 0}
          <ul class="attendees" aria-label={m.event_field_attendees()}>
            {#each form.attendees as attendee (attendee.address)}
              <li title={attendee.address}>{attendee.name || attendee.address}</li>
            {/each}
          </ul>
        {/if}
      </div>
    {/if}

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
      <span>{m.event_field_repeat()}</span>
      <select
        class="input"
        value={repeat.preset}
        onchange={(e) => editor.setRepeatPreset(e.currentTarget.value as RepeatPreset)}
      >
        {#if repeat.kept !== null}
          <option value="kept">{repeatSummary(repeat.kept, form.startDate, locale)}</option>
        {/if}
        <option value="never">{m.repeat_never()}</option>
        {#each SIMPLE_PRESETS as preset (preset)}
          <option value={preset}>{presetLabel(preset, form.startDate, locale)}</option>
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
              bind:value={repeat.interval}
            />
          </label>
          <label class="field">
            <span>{m.repeat_unit()}</span>
            <select class="input" bind:value={repeat.frequency}>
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
                  <input type="checkbox" value={day} bind:group={repeat.weekdays} />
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
              <input type="radio" name="repeat-end" value="never" bind:group={repeat.end} />
              <span>{m.repeat_end_never()}</span>
            </label>
            <div class="row">
              <label class="check">
                <input type="radio" name="repeat-end" value="on_date" bind:group={repeat.end} />
                <span>{m.repeat_end_on()}</span>
              </label>
              <input
                class="input end-input"
                type="date"
                aria-label={m.repeat_end_on_date()}
                bind:value={repeat.until}
                disabled={repeat.end !== "on_date"}
                required={repeat.end === "on_date"}
              />
            </div>
            <div class="row">
              <label class="check">
                <input type="radio" name="repeat-end" value="after" bind:group={repeat.end} />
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
                disabled={repeat.end !== "after"}
                required={repeat.end === "after"}
              />
              <span>{m.repeat_times()}</span>
            </div>
          </div>
        </fieldset>
      </div>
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

    <EventReminders {editor} />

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

  .error {
    margin: 0;
    color: var(--color-danger);
  }

  .meeting {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .attendees {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .attendees li {
    padding: var(--space-1) var(--space-2);
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>

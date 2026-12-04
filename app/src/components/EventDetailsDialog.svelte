<script lang="ts">
  // Fiche d'un événement : quand, agenda, lieu, lien de visio, page de
  // l'événement, disponibilité, description, puis Modifier et Supprimer
  // (confirmation). Tout le texte est affiché échappé ; les liens
  // s'ouvrent dans le navigateur par Rust, qui les revalide. Un événement
  // créé depuis un mail propose de rouvrir ce mail dans le courrier (ou dit
  // qu'il n'est plus là). Un événement répété dit sa répétition
  // (« Chaque semaine le mardi, 10 fois ») ; le supprimer pose la question
  // de portée. Une occurrence reçue sans sa série reste en lecture seule.
  // « Envoyer par mail » ouvre un nouveau message, l'événement joint.
  import { m } from "../lib/paraglide/messages.js";
  import RepeatIcon from "@lucide/svelte/icons/repeat";
  import { repeatSummary } from "../lib/repeat";
  import Modal from "./Modal.svelte";
  import VideoIcon from "@lucide/svelte/icons/video";
  import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
  import MapPinIcon from "@lucide/svelte/icons/map-pin";
  import ClockIcon from "@lucide/svelte/icons/clock";
  import CircleDotIcon from "@lucide/svelte/icons/circle-dot";
  import BellIcon from "@lucide/svelte/icons/bell";
  import PencilIcon from "@lucide/svelte/icons/pencil";
  import TrashIcon from "@lucide/svelte/icons/trash-2";
  import MailIcon from "@lucide/svelte/icons/mail";
  import MailPlusIcon from "@lucide/svelte/icons/mail-plus";
  import UsersIcon from "@lucide/svelte/icons/users";
  import type { AttendeeResponseDto, CalendarDto } from "../lib/ipc/api";
  import { guests, responseCounts } from "../lib/attendee-notice.svelte";
  import { eventWhen, type EventEditorState } from "../lib/event-editor.svelte";
  import { reminderLabel } from "../lib/event-reminders";

  interface Props {
    editor: EventEditorState;
    calendars: CalendarDto[];
    locale: string;
    /** Fuseau de l'utilisateur : un autre fuseau est signalé. */
    zone: string;
  }

  let { editor, calendars, locale, zone }: Props = $props();

  const event = $derived(editor.event);
  const calendar = $derived(
    event === null ? null : (calendars.find((c) => c.id === event.calendar) ?? null),
  );
  const repeatText = $derived.by(() => {
    if (event === null) return "";
    const times = event.times;
    const start = times.kind === "all_day" ? times.first : times.start.slice(0, 10);
    return repeatSummary(event.repeat, start, locale);
  });
  const attendees = $derived(event === null ? [] : guests(event));
  const counts = $derived(event === null ? null : responseCounts(event));

  /** Réponse d'un participant, en toutes lettres. */
  function responseText(response: AttendeeResponseDto): string {
    switch (response) {
      case "accepted":
        return m.event_response_accepted();
      case "tentative":
        return m.event_response_tentative();
      case "declined":
        return m.event_response_declined();
      default:
        return m.event_response_waiting();
    }
  }

  const otherZone = $derived.by(() => {
    const times = event?.times;
    if (times?.kind !== "timed") return null;
    return times.start_zone !== zone ? times.start_zone : null;
  });
</script>

<Modal
  open={editor.mode === "details"}
  title={event === null ? m.event_details_title() : event.title.trim() || m.calendar_no_title()}
  width="480px"
  locked={editor.busy}
  onClose={() => editor.close()}
>
  {#if event === null}
    {#if editor.error !== null}<p class="error" role="alert">{editor.error}</p>{/if}
  {:else}
    <dl class="details">
      <div class="line">
        <dt><ClockIcon size={16} aria-label={m.event_field_start()} /></dt>
        <dd>
          {eventWhen(event.times, locale)}
          {#if otherZone !== null}<span class="muted">{m.event_zone_note({ zone: otherZone })}</span
            >{/if}
        </dd>
      </div>
      {#if repeatText !== ""}
        <div class="line">
          <dt><RepeatIcon size={16} aria-label={m.event_field_repeat()} /></dt>
          <dd>{repeatText}</dd>
        </div>
      {/if}
      {#if calendar !== null}
        <div class="line">
          <dt>
            <span
              class="swatch"
              style:background={calendar.color.background}
              aria-label={m.event_field_calendar()}
            ></span>
          </dt>
          <dd>{calendar.name}</dd>
        </div>
      {/if}
      {#if event.location.trim() !== ""}
        <div class="line">
          <dt><MapPinIcon size={16} aria-label={m.event_field_location()} /></dt>
          <dd>{event.location}</dd>
        </div>
      {/if}
      {#if event.conference !== ""}
        <div class="line">
          <dt><VideoIcon size={16} aria-label={m.event_field_conference()} /></dt>
          <dd>
            <button
              class="btn btn-primary"
              type="button"
              title={m.event_open_link_title({ url: event.conference })}
              onclick={() => void editor.openLink(event.conference)}
            >
              <VideoIcon size={16} aria-hidden="true" />
              <span>{m.event_join()}</span>
            </button>
            <span class="muted link">{event.conference}</span>
          </dd>
        </div>
      {/if}
      {#if event.url !== ""}
        <div class="line">
          <dt><ExternalLinkIcon size={16} aria-label={m.event_open_page()} /></dt>
          <dd>
            <button
              class="btn btn-ghost link-button"
              type="button"
              title={m.event_open_link_title({ url: event.url })}
              onclick={() => void editor.openLink(event.url)}
            >
              {m.event_open_page()}
            </button>
          </dd>
        </div>
      {/if}
      {#if event.mail}
        <div class="line">
          <dt><MailIcon size={16} aria-label={m.event_open_mail()} /></dt>
          <dd>
            {#if editor.mailMissing}
              <span class="muted" role="status">{m.event_mail_missing()}</span>
            {:else}
              <button
                class="btn btn-ghost link-button"
                type="button"
                onclick={() => void editor.openOriginalMail()}
              >
                {m.event_open_mail()}
              </button>
            {/if}
          </dd>
        </div>
      {/if}
      <div class="line">
        <dt><CircleDotIcon size={16} aria-label={m.event_field_availability()} /></dt>
        <dd>
          {m.event_availability_value({
            value: event.transparency === "free" ? m.event_free() : m.event_busy(),
          })}
        </dd>
      </div>
      <div class="line">
        <dt><BellIcon size={16} aria-label={m.event_field_reminders()} /></dt>
        <dd>
          {#if event.reminders.length === 0}
            {m.event_reminders_none()}
          {:else}
            {m.event_reminders_value({
              list: event.reminders
                .map((r) => reminderLabel(r, event.times.kind === "all_day"))
                .join(", "),
            })}
          {/if}
        </dd>
      </div>
      {#if attendees.length > 0 && counts !== null}
        <div class="line">
          <dt><UsersIcon size={16} aria-label={m.event_field_attendees()} /></dt>
          <dd>
            <span>{m.event_responses(counts)}</span>
            <ul class="attendees" aria-label={m.event_field_attendees()}>
              {#each attendees as attendee (attendee.address)}
                <li>
                  {m.event_attendee_response({
                    attendee: attendee.name || attendee.address,
                    response: responseText(attendee.response),
                  })}
                </li>
              {/each}
            </ul>
          </dd>
        </div>
      {/if}
    </dl>

    {#if event.description.trim() !== ""}
      <p class="description">{event.description}</p>
    {/if}

    {#if !event.editable && calendar?.subscription}
      <p class="notice" role="status">{m.calendar_read_only_event()}</p>
    {:else if !event.editable && calendar?.read_only}
      <p class="notice" role="status">{m.calendar_online_read_only_event()}</p>
    {:else if !event.editable}
      <p class="notice" role="status">{m.event_series_read_only()}</p>
    {/if}

    {#if editor.error !== null}
      <p class="error" role="alert">{editor.error}</p>
    {/if}

    {#if editor.confirmingDelete}
      <div class="confirm" role="alertdialog" aria-label={m.event_delete()}>
        <p>{m.event_delete_confirm()}</p>
        <div class="actions">
          <button
            class="btn"
            type="button"
            disabled={editor.busy}
            onclick={() => editor.cancelDelete()}>{m.common_cancel()}</button
          >
          <button
            class="btn btn-danger"
            type="button"
            disabled={editor.busy}
            onclick={() => void editor.remove()}
          >
            {editor.busy ? m.event_deleting() : m.event_delete_yes()}
          </button>
        </div>
      </div>
    {:else if editor.canEdit || editor.canMail}
      <div class="actions">
        {#if editor.canMail}
          <button
            class="btn"
            type="button"
            title={m.event_send_by_mail_title()}
            disabled={editor.busy}
            onclick={() => void editor.sendByMail()}
          >
            <MailPlusIcon size={16} aria-hidden="true" />
            <span>{m.event_send_by_mail()}</span>
          </button>
        {/if}
        {#if editor.canEdit}
          <button class="btn" type="button" onclick={() => editor.askDelete()}>
            <TrashIcon size={16} aria-hidden="true" />
            <span>{m.event_delete()}</span>
          </button>
          <button class="btn btn-primary" type="button" onclick={() => editor.edit()}>
            <PencilIcon size={16} aria-hidden="true" />
            <span>{m.event_edit()}</span>
          </button>
        {/if}
      </div>
    {/if}
  {/if}
</Modal>

<style>
  .details {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
  }

  .line {
    display: grid;
    grid-template-columns: var(--space-6) minmax(0, 1fr);
    align-items: start;
    gap: var(--space-2);
  }

  dt {
    display: flex;
    justify-content: center;
    padding-top: 2px;
    color: var(--color-text-muted);
  }

  dd {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    overflow-wrap: anywhere;
  }

  .attendees {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    width: 100%;
    margin: 0;
    padding: 0;
    list-style: none;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .swatch {
    width: 12px;
    height: 12px;
    margin-top: 3px;
    border-radius: var(--radius-sm);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .link {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .link-button {
    padding-left: 0;
    color: var(--color-accent);
    text-decoration: underline;
  }

  .description {
    margin: var(--space-3) 0 0;
    padding-top: var(--space-3);
    border-top: var(--border-width) solid var(--color-border);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .notice {
    margin: var(--space-3) 0 0;
    padding: var(--space-2);
    border-radius: var(--radius);
    background: var(--color-warning-bg);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
  }

  .error {
    color: var(--color-danger);
  }

  .confirm {
    margin-top: var(--space-4);
  }

  .confirm p {
    margin: 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-4);
  }
</style>

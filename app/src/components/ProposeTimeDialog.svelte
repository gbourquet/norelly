<script lang="ts">
  // Proposer un autre horaire pour une invitation reçue : l'horaire prévu
  // rappelé, le nouvel horaire (jour et heures, ou journée entière) et un
  // commentaire facultatif ; « Envoyer la proposition » l'envoie à
  // l'organisateur, Échap ou « Annuler » ferme sans rien envoyer.
  import { m } from "../lib/paraglide/messages.js";
  import Modal from "./Modal.svelte";
  import { invitationWhen } from "../lib/invitation";
  import { counterWhen, type CounterProposalState } from "../lib/counter-proposal.svelte";

  interface Props {
    proposal: CounterProposalState;
    locale: string;
  }

  let { proposal, locale }: Props = $props();

  const form = $derived(proposal.form);
  const current = $derived(
    proposal.card === null
      ? ""
      : (invitationWhen(proposal.card, locale) ?? m.invitation_when_unknown()),
  );
  const proposed = $derived.by(() => {
    try {
      return counterWhen(form, locale);
    } catch {
      return "";
    }
  });

  async function submit(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    await proposal.send(locale);
  }
</script>

<Modal
  open={proposal.open}
  title={m.counter_dialog_title()}
  width="480px"
  locked={proposal.busy}
  onClose={() => proposal.close()}
>
  <form class="counter-form" onsubmit={(e) => void submit(e)}>
    <p class="current">{m.counter_current({ when: current })}</p>

    <label class="check">
      <input type="checkbox" bind:checked={form.allDay} disabled={proposal.busy} />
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
            bind:value={form.startDate}
            required
            disabled={proposal.busy}
          />
          {#if !form.allDay}
            <input
              class="input time"
              type="time"
              step="300"
              aria-label={m.event_start_time()}
              bind:value={form.startTime}
              required
              disabled={proposal.busy}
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
            disabled={proposal.busy}
          />
          {#if !form.allDay}
            <input
              class="input time"
              type="time"
              step="300"
              aria-label={m.event_end_time()}
              bind:value={form.endTime}
              required
              disabled={proposal.busy}
            />
          {/if}
        </div>
      </fieldset>
    </div>

    {#if proposed !== "" && !proposal.unchanged}
      <p class="proposed">{m.counter_proposed({ when: proposed })}</p>
    {/if}

    <label class="field">
      <span>{m.counter_field_comment()}</span>
      <textarea
        class="input comment"
        rows="3"
        maxlength={2000}
        placeholder={m.counter_comment_placeholder()}
        bind:value={form.comment}
        disabled={proposal.busy}></textarea>
    </label>

    {#if proposal.error !== null}
      <p class="error" role="alert">{proposal.error}</p>
    {/if}

    <div class="actions">
      <button
        class="btn btn-ghost"
        type="button"
        disabled={proposal.busy}
        onclick={() => proposal.close()}>{m.common_cancel()}</button
      >
      <button class="btn btn-primary" type="submit" disabled={proposal.busy}>
        {proposal.busy ? m.counter_sending() : m.counter_send()}
      </button>
    </div>
  </form>
</Modal>

<style>
  .counter-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .current,
  .proposed {
    margin: 0;
    color: var(--color-text-muted);
  }

  .proposed {
    color: var(--color-text);
    font-weight: var(--font-weight-medium);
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

  .times {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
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

  .comment {
    resize: vertical;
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

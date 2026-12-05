<script lang="ts">
  // Panneau des rappels : rappels arrivés à échéance, ou manqués pendant
  // que Norelly était fermé (au lancement, tous ensemble). Pour chacun,
  // le titre et l'heure de l'événement (ou l'échéance de la tâche),
  // « Ouvrir l'événement » (ou la tâche),
  // « Reporter » (5 minutes à un jour) et « Ignorer » ; « Tout ignorer »
  // en bas. Le texte est affiché échappé.
  import { m } from "../lib/paraglide/messages.js";
  import Modal from "./Modal.svelte";
  import BellRingIcon from "@lucide/svelte/icons/bell-ring";
  import {
    SNOOZE_MINUTES,
    alertKey,
    alertTitle,
    alertWhen,
    isTaskAlert,
    snoozeLabel,
    type RemindersState,
  } from "../lib/reminders.svelte";
  import type { ReminderAlertDto } from "../lib/ipc/api";

  interface Props {
    reminders: RemindersState;
    locale: string;
    /** Ouvre la fiche de l'événement, ou la tâche, du rappel. */
    onOpenEvent: (alert: ReminderAlertDto) => void;
  }

  let { reminders, locale, onOpenEvent }: Props = $props();

  function snooze(alert: ReminderAlertDto, select: HTMLSelectElement): void {
    const minutes = Number(select.value);
    select.value = "";
    if (minutes > 0) void reminders.snooze(alert, minutes);
  }
</script>

<Modal
  open={reminders.open}
  title={reminders.missed ? m.reminders_missed_title() : m.reminders_title()}
  width="560px"
  locked={reminders.busy}
  onClose={() => reminders.close()}
>
  <div class="panel">
    {#if reminders.missed}
      <p class="muted">{m.reminders_missed_intro()}</p>
    {/if}
    {#if reminders.alerts.length === 0}
      <p class="muted" role="status">{m.reminders_empty()}</p>
    {:else}
      <ul class="alerts">
        {#each reminders.alerts as alert (alertKey(alert))}
          <li class="alert">
            <BellRingIcon size={18} aria-hidden="true" />
            <div class="text">
              <button
                class="btn btn-ghost title"
                type="button"
                title={isTaskAlert(alert) ? m.reminders_open_task() : m.reminders_open_event()}
                onclick={() => onOpenEvent(alert)}>{alertTitle(alert)}</button
              >
              <span class="muted">{alertWhen(alert, locale)}</span>
            </div>
            <div class="actions">
              <select
                class="input snooze"
                aria-label={m.reminders_snooze_label({ title: alertTitle(alert) })}
                disabled={reminders.busy}
                onchange={(e) => snooze(alert, e.currentTarget)}
              >
                <option value="" selected>{m.reminders_snooze()}</option>
                {#each SNOOZE_MINUTES as minutes (minutes)}
                  <option value={minutes}>{snoozeLabel(minutes)}</option>
                {/each}
              </select>
              <button
                class="btn"
                type="button"
                aria-label={m.reminders_dismiss_label({ title: alertTitle(alert) })}
                disabled={reminders.busy}
                onclick={() => void reminders.dismiss(alert)}>{m.reminders_dismiss()}</button
              >
            </div>
          </li>
        {/each}
      </ul>
      {#if reminders.omitted > 0}
        <p class="muted">{m.reminders_omitted({ count: reminders.omitted })}</p>
      {/if}
    {/if}

    {#if reminders.error !== null}
      <p class="error" role="alert">{reminders.error}</p>
    {/if}

    <div class="footer">
      {#if reminders.alerts.length > 0}
        <button
          class="btn"
          type="button"
          disabled={reminders.busy}
          onclick={() => void reminders.dismissAll()}>{m.reminders_dismiss_all()}</button
        >
      {/if}
      <button class="btn btn-primary" type="button" onclick={() => reminders.close()}
        >{m.common_close()}</button
      >
    </div>
  </div>
</Modal>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .alerts {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 60vh;
    overflow-y: auto;
  }

  .alert {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--color-border);
    border-radius: var(--radius);
  }

  .text {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
  }

  .title {
    justify-content: flex-start;
    padding: 0;
    overflow: hidden;
    font-weight: 600;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .actions {
    display: flex;
    flex: 0 0 auto;
    gap: var(--space-2);
  }

  .snooze {
    width: auto;
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }

  .footer {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>

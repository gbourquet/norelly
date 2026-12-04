<script lang="ts">
  // Champ « Rappels » du dialogue d'un événement, repris par la fiche
  // d'une tâche (décalages rapportés à son échéance) : un choix par rappel
  // (minutes, heures ou jours avant ; la veille à 9 h pour une journée
  // entière), un bouton pour le retirer, un bouton pour en ajouter (au
  // plus dix). Rust revalide chaque rappel.
  import { tick } from "svelte";
  import { m } from "../lib/paraglide/messages.js";
  import BellPlusIcon from "@lucide/svelte/icons/bell-plus";
  import XIcon from "@lucide/svelte/icons/x";
  import type { ReminderEditor } from "../lib/event-reminders";
  import {
    MAX_REMINDERS,
    reminderChoices,
    reminderKey,
    reminderLabel,
  } from "../lib/event-reminders";

  interface Props {
    /** Saisie d'un événement ou d'une tâche. */
    editor: ReminderEditor;
  }

  let { editor }: Props = $props();

  const form = $derived(editor.form);
  const anchor = $derived(editor.anchor ?? "start");
  const choices = $derived(reminderChoices(form.allDay, form.reminders, anchor));
  let addButton: HTMLButtonElement | null = $state(null);

  /** Retire le rappel `index`. Le bouton cliqué disparaît avec sa ligne :
   * le focus passe à « Ajouter un rappel », tout près, plutôt que d'être
   * rendu au premier champ du dialogue, qui remonterait tout en haut. */
  async function remove(index: number): Promise<void> {
    addButton?.focus();
    editor.removeReminder(index);
    // Dix rappels : le bouton, encore désactivé, ne prend le focus
    // qu'une fois le rappel retiré.
    if (document.activeElement !== addButton) {
      await tick();
      addButton?.focus();
    }
  }
</script>

<fieldset class="reminders">
  <legend>{m.event_field_reminders()}</legend>
  {#if form.reminders.length === 0}
    <p class="muted">{m.event_reminders_none()}</p>
  {/if}
  {#each form.reminders as reminder, index (index)}
    <div class="row">
      <select
        class="input"
        aria-label={m.event_reminder_choice({ index: index + 1 })}
        value={reminderKey(reminder)}
        onchange={(e) => editor.setReminder(index, e.currentTarget.value)}
      >
        {#each choices as choice (reminderKey(choice))}
          <option value={reminderKey(choice)}>{reminderLabel(choice, form.allDay, anchor)}</option>
        {/each}
      </select>
      <button
        class="btn btn-ghost icon"
        type="button"
        aria-label={m.event_reminder_remove()}
        title={m.event_reminder_remove()}
        onclick={() => void remove(index)}
      >
        <XIcon size={16} aria-hidden="true" />
      </button>
    </div>
  {/each}
  <div>
    <button
      bind:this={addButton}
      class="btn"
      type="button"
      disabled={form.reminders.length >= MAX_REMINDERS}
      onclick={() => editor.addReminder()}
    >
      <BellPlusIcon size={16} aria-hidden="true" />
      {m.event_reminder_add()}
    </button>
  </div>
</fieldset>

<style>
  .reminders {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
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

  .muted {
    margin: 0;
    color: var(--color-text-muted);
  }

  .btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
</style>

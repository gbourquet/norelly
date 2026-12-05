<script lang="ts">
  // Une tâche ouverte : titre, notes, échéance (un jour, avec une heure
  // facultative dans le fuseau de l'utilisateur), répétition, qui part de
  // l'échéance (même champ que pour un événement), rappels rapportés à
  // l'échéance (le champ « Rappels » d'un événement), priorité et case
  // « En cours » d'une tâche enregistrée. Rust revalide tout ; un refus
  // s'affiche sous le formulaire. Sans tâche enregistrée mais avec un
  // préremplissage (créée depuis un mail), la fiche crée la tâche dans la
  // liste choisie. Une tâche créée depuis un mail propose de rouvrir ce
  // mail, ou signale qu'il n'est plus là.
  import { untrack } from "svelte";
  import Modal from "./Modal.svelte";
  import EventReminders from "./EventReminders.svelte";
  import RepeatField from "./RepeatField.svelte";
  import MailIcon from "@lucide/svelte/icons/mail";
  import { m } from "../lib/paraglide/messages.js";
  import { activeLocale } from "../lib/i18n";
  import { civilDate } from "../lib/calendar-dates";
  import { IpcFailure, errorText } from "../lib/errors";
  import type { TaskDraftDto, TaskDto, TaskPriorityDto } from "../lib/ipc/api";
  import {
    emptyRepeat,
    repeatFormOf,
    repeatInputOf,
    withPreset,
    type RepeatForm,
  } from "../lib/repeat";
  import {
    TaskReminders,
    dueFields,
    dueOf,
    priorityText,
    type TasksState,
  } from "../lib/tasks.svelte";

  interface Props {
    open: boolean;
    task: TaskDto | null;
    /** Nouvelle tâche préremplie (créée depuis un mail). */
    prefill?: TaskDraftDto | null;
    /** Le mail d'origine de `task` n'est plus là. */
    mailMissing?: boolean;
    onOpenMail?: () => void;
    tasks: TasksState;
    onClose: () => void;
    /** Tâche enregistrée (l'agenda la relit). */
    onSaved?: () => void;
  }

  let {
    open,
    task,
    prefill = null,
    mailMissing = false,
    onOpenMail = () => undefined,
    tasks,
    onClose,
    onSaved,
  }: Props = $props();

  let title = $state("");
  let notes = $state("");
  let date = $state("");
  let time = $state("");
  /** Niveau choisi ; `""` : aucune priorité. */
  let priority = $state<TaskPriorityDto | "">("");
  let inProcess = $state(false);
  const LEVELS: TaskPriorityDto[] = ["high", "normal", "low"];
  let repeat = $state<RepeatForm>(emptyRepeat());
  let error = $state<string | null>(null);
  /** Jour d'où part la répétition : l'échéance, aujourd'hui sans elle. */
  const start = $derived(date !== "" ? date : civilDate(new Date()));
  let busy = $state(false);
  const reminders = new TaskReminders();

  // Rappels d'une journée entière tant que l'échéance n'a pas d'heure.
  $effect(() => {
    reminders.setAllDay(time === "");
  });

  // Champs remplis à chaque ouverture, d'après la tâche ou le
  // préremplissage.
  $effect(() => {
    const source = task ?? prefill;
    if (!open || source === null) return;
    title = source.title;
    notes = source.notes;
    const due = dueFields(source.due ?? null);
    date = due.date;
    time = due.time;
    // Lu sur la source, pas sur les champs : la saisie ne relance pas
    // cet effet (« Retirer l'échéance » serait sinon annulé).
    reminders.reset(task?.reminders ?? prefill?.reminders ?? [], due.time === "");
    priority = task?.priority ?? "";
    inProcess = task?.in_process ?? false;
    // Une tâche préremplie depuis un mail ne se répète pas d'office.
    repeat =
      task !== null
        ? repeatFormOf(
            task.repeat,
            untrack(() => start),
          )
        : emptyRepeat();
    error = null;
  });

  async function submit(): Promise<void> {
    if (busy || (task === null && prefill === null)) return;
    // Notes d'une page (leur début seulement) : jamais enregistrées à la
    // place des notes complètes ; la fiche s'ouvre sur la tâche relue.
    if (task?.notes_truncated === true) return;
    let input;
    try {
      input = repeatInputOf(repeat);
    } catch {
      error = errorText(new IpcFailure("invalid_input", "task_repeat", null));
      return;
    }
    busy = true;
    try {
      const due = dueOf(date, time);
      // Sans échéance, aucun rappel : ils s'y rapportent.
      const chosen = date === "" ? [] : reminders.form.reminders;
      error =
        task !== null
          ? await tasks.save(task.id, {
              title,
              notes,
              due,
              mail: null,
              reminders: chosen,
              repeat: input,
            })
          : await tasks.create({
              title,
              notes,
              due,
              mail: prefill?.mail ?? null,
              reminders: chosen,
              repeat: input,
            });
      // Priorité et « en cours » réglés seulement s'ils ont changé : une
      // priorité reçue d'un autre agenda reste telle quelle.
      const level = priority === "" ? null : priority;
      if (task !== null && error === null && level !== task.priority) {
        error = await tasks.setPriority(task, level);
      }
      if (task !== null && error === null && inProcess !== task.in_process) {
        error = await tasks.setInProcess(task, inProcess);
      }
      if (error === null) {
        onSaved?.();
        onClose();
      }
    } finally {
      busy = false;
    }
  }
</script>

<Modal
  {open}
  title={task === null && prefill !== null ? m.tasks_new_dialog_title() : m.tasks_dialog_title()}
  width="520px"
  {onClose}
  locked={busy}
>
  <!-- Validation par Rust, refus affiché sous le formulaire : celle du
       navigateur bloquerait l'envoi en silence (WebKitGTK juge parfois
       invalide un champ de date vide). -->
  <form
    class="task-form"
    novalidate
    onsubmit={(e) => {
      e.preventDefault();
      void submit();
    }}
  >
    <label class="field">
      <span>{m.tasks_title_label()}</span>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="input" type="text" bind:value={title} autofocus disabled={busy} />
    </label>
    <label class="field">
      <span>{m.tasks_notes_label()}</span>
      <textarea class="input notes" rows="4" bind:value={notes} disabled={busy}></textarea>
    </label>
    <div class="due">
      <label class="field">
        <span>{m.tasks_due_label()}</span>
        <input class="input" type="date" bind:value={date} disabled={busy} />
      </label>
      <label class="field">
        <span>{m.tasks_due_time_label()}</span>
        <input class="input" type="time" bind:value={time} disabled={busy || date === ""} />
      </label>
      {#if date !== ""}
        <button
          class="btn btn-ghost clear"
          type="button"
          disabled={busy}
          onclick={() => {
            date = "";
            time = "";
          }}>{m.tasks_due_clear()}</button
        >
      {/if}
    </div>
    <RepeatField
      bind:repeat
      {start}
      locale={activeLocale()}
      disabled={busy || date === ""}
      onPreset={(preset) => (repeat = withPreset(repeat, preset, start))}
    />
    {#if date === "" && repeat.preset !== "never"}
      <p class="error" role="alert">{m.tasks_repeat_needs_due()}</p>
    {:else if date === ""}
      <p class="hint">{m.tasks_repeat_needs_due()}</p>
    {/if}
    {#if task?.mail}
      {#if mailMissing}
        <p class="mail-missing" role="status">{m.task_mail_missing()}</p>
      {:else}
        <button class="btn btn-ghost mail-link" type="button" disabled={busy} onclick={onOpenMail}>
          <MailIcon size={16} aria-hidden="true" />
          {m.task_open_mail()}
        </button>
      {/if}
    {/if}
    {#if task !== null}
      <div class="state">
        <label class="field">
          <span>{m.tasks_priority_label()}</span>
          <select class="input" bind:value={priority} disabled={busy}>
            <option value="">{m.tasks_priority_none()}</option>
            {#each LEVELS as level (level)}
              <option value={level}>{priorityText(level)}</option>
            {/each}
          </select>
        </label>
        <label class="check">
          <input type="checkbox" bind:checked={inProcess} disabled={busy} />
          <span>{m.tasks_in_process()}</span>
        </label>
      </div>
    {/if}
    {#if date !== ""}
      <EventReminders editor={reminders} />
    {:else}
      <p class="muted">{m.tasks_reminders_need_due()}</p>
    {/if}
    {#if error}
      <p class="error" role="alert">{error}</p>
    {/if}
    <div class="actions">
      <button class="btn" type="button" onclick={onClose} disabled={busy}
        >{m.common_cancel()}</button
      >
      <button class="btn btn-primary" type="submit" disabled={busy || title.trim() === ""}>
        {m.tasks_save()}
      </button>
    </div>
  </form>
</Modal>

<style>
  .task-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .notes {
    resize: vertical;
    font: inherit;
  }

  .due {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--space-3);
  }

  .state {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--space-4);
  }

  .check {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 32px;
    cursor: pointer;
  }

  .check input {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--color-accent);
  }

  .check input:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: 2px;
  }

  /* Pied toujours visible : quand la fiche dépasse la hauteur de la
     fenêtre, seul le corps défile sous « Annuler » et « Enregistrer ».
     La marge négative couvre le rembourrage du bas de la fenêtre. */
  .actions {
    position: sticky;
    bottom: calc(-1 * var(--space-5));
    z-index: 1;
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin: var(--space-2) calc(-1 * var(--space-5)) calc(-1 * var(--space-5));
    padding: var(--space-3) var(--space-5) var(--space-5);
    border-top: var(--border-width) solid var(--color-border);
    background: var(--color-surface-raised);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }

  .mail-link {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
  }

  .mail-missing {
    margin: 0;
    color: var(--color-text-muted);
  }

  .hint {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }
</style>

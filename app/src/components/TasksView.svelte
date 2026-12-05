<script lang="ts">
  // Tâches de la liste choisie : champ « Ajouter une tâche » (Entrée ou
  // bouton « Ajouter »), tâches à faire avec leur case, leur échéance et
  // les boutons « Modifier », « Sous-tâche » et « Supprimer » ; un clic
  // sur le titre ouvre aussi la tâche. Étiquettes de priorité et « En
  // cours » à côté du titre. Sous la tâche, ses sous-tâches et le champ
  // ouvert par « Sous-tâche » (TaskSubtasks) ; cocher ou supprimer une
  // tâche qui a des sous-tâches passe par une confirmation
  // (TaskConfirmDialogs). Menus
  // « Afficher » (filtre) et « Trier par » au-dessus de la liste. Avec
  // « À faire », les tâches faites se consultent en dépliant leur section,
  // sous la liste. Textes affichés échappés.
  import PencilIcon from "@lucide/svelte/icons/pencil";
  import TrashIcon from "@lucide/svelte/icons/trash-2";
  import PlusIcon from "@lucide/svelte/icons/plus";
  import ListPlusIcon from "@lucide/svelte/icons/list-plus";
  import ChevronRightIcon from "@lucide/svelte/icons/chevron-right";
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
  import NotesIcon from "@lucide/svelte/icons/notebook-pen";
  import ClockIcon from "@lucide/svelte/icons/calendar-clock";
  import LockIcon from "@lucide/svelte/icons/lock";
  import RepeatIcon from "@lucide/svelte/icons/repeat";
  import { m } from "../lib/paraglide/messages.js";
  import { activeLocale } from "../lib/i18n";
  import type { TaskDto, TaskFilterDto, TaskOrderDto } from "../lib/ipc/api";
  import { repeatSummary } from "../lib/repeat";
  import { dueFields, dueText, priorityText, type TasksState } from "../lib/tasks.svelte";
  import TaskSubtasks from "./TaskSubtasks.svelte";
  import TaskConfirmDialogs from "./TaskConfirmDialogs.svelte";

  interface Props {
    tasks: TasksState;
    onOpen: (task: TaskDto) => void;
  }

  let { tasks, onOpen }: Props = $props();

  let title = $state("");
  let adding = $state(false);
  /** Tâche dont le champ « nouvelle sous-tâche » est ouvert. */
  let subtaskFor = $state<number | null>(null);
  const list = $derived(tasks.selected);
  /** Liste reliée en lecture seule : ses tâches se consultent seulement. */
  const readOnly = $derived(list?.read_only ?? false);

  const FILTERS: { value: TaskFilterDto; label: () => string }[] = [
    { value: "open", label: m.tasks_filter_open },
    { value: "today", label: m.tasks_filter_today },
    { value: "overdue", label: m.tasks_filter_overdue },
    { value: "done", label: m.tasks_filter_done },
    { value: "all", label: m.tasks_filter_all },
  ];
  const ORDERS: { value: TaskOrderDto; label: () => string }[] = [
    { value: "added", label: m.tasks_order_added },
    { value: "due", label: m.tasks_order_due },
    { value: "priority", label: m.tasks_order_priority },
  ];

  async function add(): Promise<void> {
    if (adding) return;
    adding = true;
    try {
      if (await tasks.add(title)) title = "";
    } finally {
      adding = false;
    }
  }

  /** Referme le champ d'ajout ; le focus revient au bouton qui l'a ouvert. */
  function closeSubtask(task: TaskDto): void {
    subtaskFor = null;
    document.getElementById(`subtask-add-${task.id}`)?.focus();
  }
</script>

{#snippet row(task: TaskDto)}
  {@const checkLabel = task.done
    ? m.tasks_uncheck({ title: task.title })
    : m.tasks_check({ title: task.title })}
  <li class="task" class:done={task.done}>
    <input
      class="check"
      type="checkbox"
      checked={task.done}
      title={readOnly ? m.tasks_list_read_only() : checkLabel}
      aria-label={checkLabel}
      disabled={readOnly}
      onchange={(e) => {
        // La case suit l'état lu : un dialogue peut encore l'annuler.
        e.currentTarget.checked = task.done;
        void tasks.requestDone(task);
      }}
    />
    {#snippet content()}
      <span class="heading">
        <span class="text">{task.title}</span>
        {#if task.priority !== null}
          <span
            class="badge priority {task.priority}"
            title={m.tasks_priority_badge({ level: priorityText(task.priority) })}
            >{priorityText(task.priority)}</span
          >
        {/if}
        {#if task.in_process}
          <span class="badge in-process">{m.tasks_in_process()}</span>
        {/if}
      </span>
      {#if task.due !== null || task.notes !== "" || task.notes_truncated}
        <span class="meta">
          {#if task.due !== null}
            <span class="due">
              <ClockIcon size={14} aria-hidden="true" />
              {m.tasks_due({ due: dueText(task.due, activeLocale()) })}
            </span>
            {#if task.repeat.kind !== "never"}
              <span class="repeat">
                <RepeatIcon size={14} aria-hidden="true" />
                {m.tasks_repeats({
                  repeat: repeatSummary(task.repeat, dueFields(task.due).date, activeLocale()),
                })}
              </span>
            {/if}
          {/if}
          {#if task.notes !== "" || task.notes_truncated}
            <span class="notes" title={m.tasks_has_notes()}>
              <NotesIcon size={14} aria-hidden="true" />
              <span class="notes-text">{task.notes}{task.notes_truncated ? "…" : ""}</span>
            </span>
          {/if}
        </span>
      {/if}
    {/snippet}
    {#if readOnly}
      <div class="title">{@render content()}</div>
    {:else}
      <button
        class="title"
        type="button"
        title={m.tasks_edit_task({ title: task.title })}
        onclick={() => onOpen(task)}
      >
        {@render content()}
      </button>
    {/if}
    {#if !readOnly}
      <button
        class="btn btn-ghost row-action"
        type="button"
        title={m.tasks_edit_task({ title: task.title })}
        aria-label={m.tasks_edit_task({ title: task.title })}
        onclick={() => onOpen(task)}
      >
        <PencilIcon size={16} aria-hidden="true" />
        <span class="row-label">{m.tasks_edit()}</span>
      </button>
      <button
        id="subtask-add-{task.id}"
        class="btn btn-ghost row-action"
        type="button"
        title={m.tasks_add_subtask_to({ title: task.title })}
        aria-label={m.tasks_add_subtask_to({ title: task.title })}
        onclick={() => (subtaskFor = task.id)}
      >
        <ListPlusIcon size={16} aria-hidden="true" />
        <span class="row-label">{m.tasks_add_subtask()}</span>
      </button>
      <button
        class="btn btn-ghost row-action"
        type="button"
        title={m.tasks_delete_task({ title: task.title })}
        aria-label={m.tasks_delete_task({ title: task.title })}
        onclick={() => void tasks.requestRemove(task)}
      >
        <TrashIcon size={16} aria-hidden="true" />
        <span class="row-label">{m.tasks_delete()}</span>
      </button>
    {/if}
  </li>
{/snippet}

<section class="tasks-view" aria-label={m.tasks_view({ name: list?.name ?? "" })}>
  <header>
    <h1>{list?.name ?? ""}</h1>
  </header>

  {#if readOnly}
    <p class="read-only" role="note">
      <LockIcon size={16} aria-hidden="true" />
      <span>{m.tasks_read_only_note()}</span>
    </p>
  {:else}
    <form
      class="add"
      onsubmit={(e) => {
        e.preventDefault();
        void add();
      }}
    >
      <label class="add-field">
        <span class="visually-hidden">{m.tasks_add_label()}</span>
        <input
          class="input"
          type="text"
          bind:value={title}
          placeholder={m.tasks_add_placeholder()}
          disabled={list === null}
        />
      </label>
      <button
        class="btn btn-primary"
        type="submit"
        disabled={list === null || adding || title.trim() === ""}
      >
        <PlusIcon size={16} aria-hidden="true" />
        <span>{m.tasks_add_button()}</span>
      </button>
    </form>
  {/if}

  {#if tasks.error}
    <p class="error" role="alert">{tasks.error}</p>
  {/if}

  <div class="view-options">
    <label class="option">
      <span>{m.tasks_filter_label()}</span>
      <select
        class="input"
        value={tasks.filter}
        disabled={list === null}
        onchange={(e) => void tasks.setView(e.currentTarget.value as TaskFilterDto, tasks.order)}
      >
        {#each FILTERS as filter (filter.value)}
          <option value={filter.value}>{filter.label()}</option>
        {/each}
      </select>
    </label>
    <label class="option">
      <span>{m.tasks_order_label()}</span>
      <select
        class="input"
        value={tasks.order}
        disabled={list === null}
        onchange={(e) => void tasks.setView(tasks.filter, e.currentTarget.value as TaskOrderDto)}
      >
        {#each ORDERS as order (order.value)}
          <option value={order.value}>{order.label()}</option>
        {/each}
      </select>
    </label>
  </div>

  {#if tasks.open.length === 0}
    <p class="empty">{tasks.filter === "open" ? m.tasks_empty() : m.tasks_view_empty()}</p>
  {:else}
    <ul class="list">
      {#each tasks.open as task (task.id)}
        {@render row(task)}
        <TaskSubtasks
          {tasks}
          {task}
          {onOpen}
          adding={subtaskFor === task.id}
          onCloseAdd={() => closeSubtask(task)}
        />
      {/each}
    </ul>
  {/if}

  {#if list !== null && list.done > 0 && tasks.doneSection}
    <button
      class="btn btn-ghost done-toggle"
      type="button"
      aria-expanded={tasks.showDone}
      onclick={() => void tasks.toggleDone()}
    >
      {#if tasks.showDone}
        <ChevronDownIcon size={16} aria-hidden="true" />
        <span>{m.tasks_hide_done({ count: list.done })}</span>
      {:else}
        <ChevronRightIcon size={16} aria-hidden="true" />
        <span>{m.tasks_show_done({ count: list.done })}</span>
      {/if}
    </button>
    {#if tasks.showDone}
      {#if tasks.done.length === 0}
        <p class="empty">{m.tasks_done_empty()}</p>
      {:else}
        <ul class="list">
          {#each tasks.done as task (task.id)}
            {@render row(task)}
            <TaskSubtasks
              {tasks}
              {task}
              {onOpen}
              adding={subtaskFor === task.id}
              onCloseAdd={() => closeSubtask(task)}
            />
          {/each}
        </ul>
      {/if}
    {/if}
  {/if}

  {#if tasks.hasMore}
    <button class="btn more" type="button" onclick={() => void tasks.more()}>
      {m.tasks_more()}
    </button>
  {/if}
</section>

<TaskConfirmDialogs {tasks} />

<style>
  .read-only {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    color: var(--color-text-muted);
  }

  .tasks-view {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    height: 100%;
    max-width: 860px;
    padding: var(--space-4);
    overflow-y: auto;
  }

  header h1 {
    margin: 0;
    font-size: var(--font-size-xl);
    overflow-wrap: anywhere;
  }

  .view-options {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
  }

  .option {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  /* Libellé sur une ligne : le menu ne le comprime pas. */
  .option span {
    flex: none;
    white-space: nowrap;
  }

  .heading {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .badge {
    flex: none;
    padding: 0 var(--space-2);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    line-height: 1.5;
  }

  .badge.high {
    border-color: var(--color-danger);
    color: var(--color-danger);
  }

  .badge.in-process {
    border-color: var(--color-accent);
    color: var(--color-accent);
  }

  .add {
    display: flex;
    gap: var(--space-2);
  }

  .add-field {
    flex: 1;
    display: flex;
  }

  .add-field .input {
    flex: 1;
  }

  .add .btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .list {
    margin: 0;
    padding: 0;
    list-style: none;
    border-top: 1px solid var(--color-border);
  }

  .task {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-1);
    border-bottom: 1px solid var(--color-border);
  }

  /* Le trait de séparation passe sous les sous-tâches de la tâche. */
  .task:has(+ :global(.subtasks)) {
    border-bottom: none;
  }

  .task:hover {
    background: var(--color-hover);
  }

  .check {
    flex: none;
    width: 18px;
    height: 18px;
    margin: 2px 0 0;
    accent-color: var(--color-accent);
    cursor: pointer;
  }

  .check:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: 2px;
  }

  .title {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    padding: 0;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .title:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: 2px;
  }

  .text {
    overflow-wrap: anywhere;
  }

  .task.done .text {
    color: var(--color-text-muted);
    text-decoration: line-through;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .due,
  .repeat,
  .notes {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
  }

  .notes-text {
    max-width: 320px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .row-action {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: var(--space-1);
    color: var(--color-text-muted);
  }

  .task:hover .row-action,
  .row-action:focus-visible {
    color: var(--color-text);
  }

  .done-toggle {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    align-self: flex-start;
  }

  .more {
    align-self: center;
  }

  .empty {
    margin: 0;
    color: var(--color-text-muted);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }
</style>

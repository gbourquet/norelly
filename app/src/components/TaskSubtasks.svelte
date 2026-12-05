<script lang="ts">
  // Sous-tâches d'une tâche, en retrait sous elle : l'avancement
  // (« 2 sur 5 »), chaque sous-tâche avec sa case, « Modifier » et
  // « Supprimer », puis, une fois ouvert par le bouton « Sous-tâche » de
  // la ligne de la tâche, le champ d'ajout (Entrée ou « Ajouter »,
  // « Fermer » le referme). Rien n'est affiché pour une tâche sans
  // sous-tâche ni champ ouvert. Un seul niveau est affiché (plan tiré par
  // Rust) ; au-delà des sous-tâches reçues, « + n autres sous-tâches ».
  // Textes affichés échappés.
  import PencilIcon from "@lucide/svelte/icons/pencil";
  import TrashIcon from "@lucide/svelte/icons/trash-2";
  import PlusIcon from "@lucide/svelte/icons/plus";
  import ListChecksIcon from "@lucide/svelte/icons/list-checks";
  import { m } from "../lib/paraglide/messages.js";
  import type { TaskDto } from "../lib/ipc/api";
  import type { TasksState } from "../lib/tasks.svelte";

  interface Props {
    tasks: TasksState;
    task: TaskDto;
    onOpen: (task: TaskDto) => void;
    /** Champ d'ajout ouvert. */
    adding?: boolean;
    /** « Fermer » du champ d'ajout. */
    onCloseAdd?: () => void;
  }

  let { tasks, task, onOpen, adding = false, onCloseAdd = () => undefined }: Props = $props();

  let busy = $state(false);
  let title = $state("");
  const subtasks = $derived(tasks.subtasksOf(task));
  const progress = $derived(tasks.progress(task));
  const hidden = $derived(tasks.hiddenSubtasks(task));

  async function add(): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      if (await tasks.addSubtask(task, title)) title = "";
    } finally {
      busy = false;
    }
  }
</script>

{#if progress.total > 0 || adding}
  <li class="subtasks" class:done={task.done}>
    {#if progress.total > 0}
      <p
        class="progress"
        title={m.tasks_subtasks_progress_label({ done: progress.done, total: progress.total })}
      >
        <ListChecksIcon size={14} aria-hidden="true" />
        <span class="visually-hidden"
          >{m.tasks_subtasks_progress_label({ done: progress.done, total: progress.total })}</span
        >
        <span aria-hidden="true"
          >{m.tasks_subtasks_progress({ done: progress.done, total: progress.total })}</span
        >
      </p>
      <ul class="items" aria-label={m.tasks_subtasks_of({ title: task.title })}>
        {#each subtasks as sub (sub.task.id)}
          {@const checkLabel = sub.task.done
            ? m.tasks_uncheck({ title: sub.task.title })
            : m.tasks_check({ title: sub.task.title })}
          <li class="item" class:done={sub.task.done}>
            <input
              class="check"
              type="checkbox"
              checked={sub.task.done}
              title={checkLabel}
              aria-label={checkLabel}
              onchange={() => void tasks.setDone(sub.task, !sub.task.done)}
            />
            <button
              class="title"
              type="button"
              title={m.tasks_edit_task({ title: sub.task.title })}
              onclick={() => onOpen(sub.task)}
            >
              {sub.task.title}
            </button>
            <button
              class="btn btn-ghost row-action"
              type="button"
              title={m.tasks_edit_task({ title: sub.task.title })}
              aria-label={m.tasks_edit_task({ title: sub.task.title })}
              onclick={() => onOpen(sub.task)}
            >
              <PencilIcon size={14} aria-hidden="true" />
              <span>{m.tasks_edit()}</span>
            </button>
            <button
              class="btn btn-ghost row-action"
              type="button"
              title={m.tasks_delete_task({ title: sub.task.title })}
              aria-label={m.tasks_delete_task({ title: sub.task.title })}
              onclick={() => void tasks.requestRemove(sub.task)}
            >
              <TrashIcon size={14} aria-hidden="true" />
              <span>{m.tasks_delete()}</span>
            </button>
          </li>
        {/each}
        {#if hidden > 0}
          <li class="more">
            {hidden === 1
              ? m.tasks_subtasks_more_one()
              : m.tasks_subtasks_more_many({ count: hidden })}
          </li>
        {/if}
      </ul>
    {/if}

    {#if adding}
      <form
        class="add"
        onsubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <label class="add-field">
          <span class="visually-hidden">{m.tasks_subtask_label({ title: task.title })}</span>
          <!-- svelte-ignore a11y_autofocus -->
          <input
            class="input"
            type="text"
            bind:value={title}
            placeholder={m.tasks_subtask_placeholder()}
            autofocus
          />
        </label>
        <button class="btn btn-primary" type="submit" disabled={busy || title.trim() === ""}>
          <PlusIcon size={14} aria-hidden="true" />
          <span>{m.tasks_add_button()}</span>
        </button>
        <button
          class="btn"
          type="button"
          onclick={() => {
            title = "";
            onCloseAdd();
          }}
        >
          {m.tasks_subtask_cancel()}
        </button>
      </form>
    {/if}
  </li>
{/if}

<style>
  .subtasks {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: 0 var(--space-1) var(--space-2) calc(18px + var(--space-3));
    border-bottom: 1px solid var(--color-border);
    font-size: var(--font-size-sm);
  }

  .progress {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    margin: 0;
    color: var(--color-text-muted);
  }

  .items {
    margin: 0;
    padding: 0 0 0 var(--space-2);
    list-style: none;
    border-left: 2px solid var(--color-border);
  }

  .item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1);
  }

  .more {
    padding: var(--space-1);
    color: var(--color-text-muted);
  }

  .item:hover {
    background: var(--color-hover);
  }

  .check {
    flex: none;
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--color-accent);
    cursor: pointer;
  }

  .check:focus-visible,
  .title:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: 2px;
  }

  .title {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;
  }

  .item.done .title {
    color: var(--color-text-muted);
    text-decoration: line-through;
  }

  .row-action {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: var(--space-1);
    color: var(--color-text-muted);
  }

  .item:hover .row-action,
  .row-action:focus-visible {
    color: var(--color-text);
  }

  .add {
    display: flex;
    gap: var(--space-2);
  }

  .add-field {
    display: flex;
    flex: 1;
  }

  .add-field .input {
    flex: 1;
  }

  .add .btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
</style>

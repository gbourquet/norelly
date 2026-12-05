<script lang="ts">
  // Nom d'une liste de tâches : nouvelle liste (`list` nul) ou liste
  // renommée. Rust revalide le nom (vide, trop long, déjà pris).
  import Modal from "./Modal.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { TaskListDto } from "../lib/ipc/api";
  import type { TasksState } from "../lib/tasks.svelte";

  interface Props {
    open: boolean;
    list: TaskListDto | null;
    tasks: TasksState;
    onClose: () => void;
  }

  let { open, list, tasks, onClose }: Props = $props();

  let name = $state("");
  let error = $state<string | null>(null);
  let busy = $state(false);

  $effect(() => {
    if (!open) return;
    name = list?.name ?? "";
    error = null;
  });

  async function submit(): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      error = list === null ? await tasks.createList(name) : await tasks.renameList(list.id, name);
      if (error === null) onClose();
    } finally {
      busy = false;
    }
  }
</script>

<Modal
  {open}
  title={list === null ? m.tasks_list_dialog_new() : m.tasks_list_dialog_rename()}
  {onClose}
  locked={busy}
>
  <form
    class="list-form"
    onsubmit={(e) => {
      e.preventDefault();
      void submit();
    }}
  >
    <label class="field">
      <span>{m.tasks_list_name_label()}</span>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="input" type="text" bind:value={name} autofocus disabled={busy} />
    </label>
    {#if error}
      <p class="error" role="alert">{error}</p>
    {/if}
    <div class="actions">
      <button class="btn" type="button" onclick={onClose} disabled={busy}
        >{m.common_cancel()}</button
      >
      <button class="btn btn-primary" type="submit" disabled={busy || name.trim() === ""}>
        {list === null ? m.tasks_list_create() : m.tasks_list_rename()}
      </button>
    </div>
  </form>
</Modal>

<style>
  .list-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }
</style>

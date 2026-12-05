<script lang="ts">
  // Suppression d'une liste de tâches, confirmée : ses tâches (à faire et
  // faites) partent avec elle. La liste par défaut ne se supprime pas
  // (refusé par Rust, et absent du menu).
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

  let error = $state<string | null>(null);
  let busy = $state(false);

  $effect(() => {
    if (open) error = null;
  });

  async function confirm(): Promise<void> {
    if (list === null || busy) return;
    busy = true;
    try {
      error = await tasks.deleteList(list.id);
      if (error === null) onClose();
    } finally {
      busy = false;
    }
  }
</script>

<Modal {open} title={m.tasks_delete_list_title({ name: list?.name ?? "" })} {onClose} locked={busy}>
  <div class="delete-list">
    {#if list !== null && list.open + list.done > 0}
      <p>{m.tasks_delete_list_body({ count: list.open + list.done })}</p>
    {/if}
    {#if error}
      <p class="error" role="alert">{error}</p>
    {/if}
    <div class="actions">
      <button class="btn" type="button" onclick={onClose} disabled={busy}
        >{m.common_cancel()}</button
      >
      <button
        class="btn btn-danger"
        type="button"
        disabled={busy || list === null}
        onclick={() => void confirm()}
      >
        {m.tasks_delete_list_confirm()}
      </button>
    </div>
  </div>
</Modal>

<style>
  .delete-list {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  p {
    margin: 0;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .error {
    color: var(--color-danger);
  }
</style>

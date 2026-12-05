<script lang="ts">
  // Confirmations des tâches qui ont des sous-tâches : cocher une tâche
  // dont des sous-tâches sont encore à faire (les cocher aussi, ou
  // seulement la tâche) ; supprimer une tâche, en disant combien de
  // sous-tâches partent avec elle. Une tâche répétée est cochée sans
  // question (`TasksState.requestDone`) : elle avance, ses sous-tâches
  // sont remises à faire.
  import Modal from "./Modal.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { TasksState } from "../lib/tasks.svelte";

  interface Props {
    tasks: TasksState;
  }

  let { tasks }: Props = $props();

  let busy = $state(false);
  const complete = $derived(tasks.pendingComplete);
  const remove = $derived(tasks.pendingRemove);

  async function run(action: () => Promise<void>): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      await action();
    } finally {
      busy = false;
    }
  }

  function openText(count: number): string {
    return count === 1 ? m.tasks_complete_body_one() : m.tasks_complete_body_many({ count });
  }

  function removeText(count: number): string {
    return count === 1 ? m.tasks_delete_subtasks_one() : m.tasks_delete_subtasks_many({ count });
  }
</script>

<Modal
  open={complete !== null}
  title={m.tasks_complete_title({ title: complete?.task.title ?? "" })}
  onClose={() => tasks.cancelComplete()}
  locked={busy}
>
  <div class="confirm">
    {#if complete !== null}
      <p>{openText(complete.open)}</p>
    {/if}
    <div class="actions">
      <button class="btn" type="button" disabled={busy} onclick={() => tasks.cancelComplete()}
        >{m.common_cancel()}</button
      >
      <button
        class="btn"
        type="button"
        disabled={busy}
        onclick={() => void run(() => tasks.confirmComplete(false))}
      >
        {m.tasks_complete_only()}
      </button>
      <button
        class="btn btn-primary"
        type="button"
        disabled={busy}
        onclick={() => void run(() => tasks.confirmComplete(true))}
      >
        {m.tasks_complete_all()}
      </button>
    </div>
  </div>
</Modal>

<Modal
  open={remove !== null}
  title={m.tasks_delete_title({ title: remove?.task.title ?? "" })}
  onClose={() => tasks.cancelRemove()}
  locked={busy}
>
  <div class="confirm">
    {#if remove !== null}
      <p>{removeText(remove.count)}</p>
    {/if}
    <div class="actions">
      <button class="btn" type="button" disabled={busy} onclick={() => tasks.cancelRemove()}
        >{m.common_cancel()}</button
      >
      <button
        class="btn btn-danger"
        type="button"
        disabled={busy}
        onclick={() => void run(() => tasks.confirmRemove())}
      >
        {m.tasks_delete_confirm()}
      </button>
    </div>
  </div>
</Modal>

<style>
  .confirm {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  p {
    margin: 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }
</style>

<script lang="ts">
  // Confirmation de suppression d'un agenda : dit combien d'événements
  // disparaissent avec lui. Un agenda principal n'arrive jamais ici (Rust
  // le refuse aussi). Pour un agenda abonné, c'est un désabonnement : on
  // pourra se réabonner avec le même lien.
  import Modal from "./Modal.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { CalendarManager } from "../lib/calendar-manage.svelte";

  interface Props {
    open: boolean;
    manager: CalendarManager;
    onClose: () => void;
  }

  let { open, manager, onClose }: Props = $props();

  const deletion = $derived(manager.deletion);

  const events = $derived.by(() => {
    const count = deletion?.count ?? null;
    if (count === null) return m.calendar_counting();
    if (count === 0) return m.calendar_delete_none();
    if (count === 1) return m.calendar_delete_one();
    return m.calendar_delete_many({ count });
  });

  async function confirm(): Promise<void> {
    if (await manager.confirmDelete()) onClose();
  }
</script>

<Modal
  open={open && deletion !== null}
  title={deletion?.unsubscribe
    ? m.calendar_unsubscribe_title({ name: deletion.name })
    : m.calendar_delete_title({ name: deletion?.name ?? "" })}
  {onClose}
  locked={deletion?.busy ?? false}
>
  {#if deletion !== null}
    {#if deletion.unsubscribe}
      <p>{m.calendar_unsubscribe_body()}</p>
    {:else}
      <p aria-live="polite">{events}</p>
      <p>{m.calendar_delete_irreversible()}</p>
    {/if}
    {#if deletion.error}
      <p class="error" role="alert">{deletion.error}</p>
    {/if}
    <div class="actions">
      <button class="btn" type="button" onclick={onClose} disabled={deletion.busy}
        >{m.common_cancel()}</button
      >
      <button
        class="btn btn-danger"
        type="button"
        onclick={() => void confirm()}
        disabled={deletion.busy || deletion.count === null}
      >
        {#if deletion.unsubscribe}
          {deletion.busy ? m.calendar_unsubscribing() : m.calendar_unsubscribe_confirm()}
        {:else}
          {deletion.busy ? m.calendar_deleting() : m.calendar_delete_confirm()}
        {/if}
      </button>
    </div>
  {/if}
</Modal>

<style>
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-4);
  }

  .error {
    color: var(--color-danger);
  }
</style>

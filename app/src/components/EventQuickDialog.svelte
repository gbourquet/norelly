<script lang="ts">
  // Création rapide d'un événement depuis un créneau de l'agenda : le
  // titre seul, Entrée enregistre ; « Plus d'options » ouvre le dialogue
  // complet avec la saisie gardée.
  import { m } from "../lib/paraglide/messages.js";
  import Modal from "./Modal.svelte";
  import { formWhen, type EventEditorState } from "../lib/event-editor.svelte";

  interface Props {
    editor: EventEditorState;
    locale: string;
  }

  let { editor, locale }: Props = $props();

  /** Le créneau choisi, écrit comme dans la fiche. */
  const when = $derived(formWhen(editor.form, locale));

  async function submit(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    await editor.save();
  }
</script>

<Modal
  open={editor.mode === "quick"}
  title={m.event_new_title()}
  width="420px"
  locked={editor.busy}
  onClose={() => editor.close()}
>
  <form onsubmit={(e) => void submit(e)}>
    <p class="when">{when}</p>
    <label class="field">
      <span class="visually-hidden">{m.event_field_title()}</span>
      <input
        class="input title"
        type="text"
        bind:value={editor.form.title}
        placeholder={m.event_title_placeholder()}
        aria-label={m.event_field_title()}
        maxlength={1000}
        disabled={editor.busy}
      />
    </label>
    <p class="hint">{m.event_quick_hint()}</p>
    {#if editor.error !== null}
      <p class="error" role="alert">{editor.error}</p>
    {/if}
    <div class="actions">
      <button
        class="btn btn-ghost"
        type="button"
        disabled={editor.busy}
        onclick={() => editor.moreOptions()}>{m.event_more_options()}</button
      >
      <button class="btn btn-primary" type="submit" disabled={editor.busy}>
        {editor.busy ? m.event_saving() : m.event_save()}
      </button>
    </div>
  </form>
</Modal>

<style>
  .when {
    margin: 0 0 var(--space-3);
    color: var(--color-text-muted);
  }

  .title {
    width: 100%;
    font-size: var(--font-size-lg);
  }

  .hint {
    margin: var(--space-1) 0 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .error {
    color: var(--color-danger);
  }

  .actions {
    display: flex;
    justify-content: space-between;
    gap: var(--space-2);
    margin-top: var(--space-4);
  }
</style>

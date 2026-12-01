<script lang="ts">
  // Question posée avant de modifier, déplacer ou supprimer une occurrence
  // d'un événement répété : « Cet événement », « Cet événement et les
  // suivants », « Tous les événements » (boutons radio), puis Annuler ou
  // Enregistrer / Supprimer. Réutilisable : il affiche la `ScopeQuestion`
  // reçue, que l'appelant pose par `ask`.
  import { m } from "../lib/paraglide/messages.js";
  import Modal from "./Modal.svelte";
  import type { EditScope, ScopeQuestion } from "../lib/recurring-scope.svelte";

  interface Props {
    question: ScopeQuestion;
  }

  let { question }: Props = $props();

  const LABELS: Record<EditScope, () => string> = {
    this: () => m.scope_this(),
    following: () => m.scope_following(),
    all: () => m.scope_all(),
  };

  function submit(e: SubmitEvent): void {
    e.preventDefault();
    question.confirm();
  }
</script>

<Modal
  open={question.open}
  title={question.action === "delete" ? m.scope_delete_title() : m.scope_edit_title()}
  width="400px"
  onClose={() => question.cancel()}
>
  <form class="scope" onsubmit={submit}>
    <fieldset>
      <legend class="visually-hidden">
        {question.action === "delete" ? m.scope_delete_title() : m.scope_edit_title()}
      </legend>
      {#each question.choices as scope (scope)}
        <label class="choice">
          <input type="radio" name="scope" value={scope} bind:group={question.choice} />
          <span>{LABELS[scope]()}</span>
        </label>
      {/each}
    </fieldset>
    {#if question.restricted}
      <p class="note">{m.scope_this_unavailable()}</p>
    {/if}
    <div class="actions">
      <button class="btn" type="button" onclick={() => question.cancel()}>
        {m.common_cancel()}
      </button>
      <button
        class={question.action === "delete" ? "btn btn-danger" : "btn btn-primary"}
        type="submit"
      >
        {question.action === "delete" ? m.scope_delete() : m.scope_save()}
      </button>
    </div>
  </form>
</Modal>

<style>
  .scope {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    border: 0;
  }

  .choice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    cursor: pointer;
  }

  .note {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>

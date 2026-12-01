<script lang="ts">
  // Question posée avant d'enregistrer la modification ou la suppression
  // d'une réunion que l'utilisateur organise : « Prévenir les
  // participants ? », puis Annuler, « … sans prévenir » ou « … et
  // prévenir ». Il affiche la `NoticeQuestion` reçue, que l'appelant pose
  // par `ask` ; Rust décide des messages envoyés.
  import { m } from "../lib/paraglide/messages.js";
  import Modal from "./Modal.svelte";
  import type { NoticeQuestion } from "../lib/attendee-notice.svelte";

  interface Props {
    question: NoticeQuestion;
  }

  let { question }: Props = $props();

  const deleting = $derived(question.action === "delete");
</script>

<Modal
  open={question.open}
  title={m.notice_title()}
  width="440px"
  onClose={() => question.cancel()}
>
  <div class="notice">
    <p>{deleting ? m.notice_delete_text() : m.notice_edit_text()}</p>
    <div class="actions">
      <button class="btn" type="button" onclick={() => question.cancel()}>
        {m.common_cancel()}
      </button>
      <button class="btn" type="button" onclick={() => question.answer("skip")}>
        {deleting ? m.notice_delete_skip() : m.notice_edit_skip()}
      </button>
      <button
        class={deleting ? "btn btn-danger" : "btn btn-primary"}
        type="button"
        onclick={() => question.answer("send")}
      >
        {deleting ? m.notice_delete_send() : m.notice_edit_send()}
      </button>
    </div>
  </div>
</Modal>

<style>
  .notice {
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
  }
</style>

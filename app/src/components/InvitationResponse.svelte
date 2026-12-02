<script lang="ts">
  // Réponse à une invitation reçue, sur sa carte : trois boutons
  // (Accepter, Peut-être, Refuser), un commentaire facultatif pour
  // l'organisateur et « Prévenir l'organisateur » (décoché : la réponse
  // est enregistrée sans message ; décoché d'office pour une invitation
  // douteuse, d'après Rust), avec l'adresse à qui part la réponse. La
  // réponse choisie reste marquée et se change d'un clic. Rust relit
  // l'invitation et décide (`respond_to_invitation`).
  import { untrack } from "svelte";
  import { m } from "../lib/paraglide/messages.js";
  import CheckIcon from "@lucide/svelte/icons/check";
  import CircleHelpIcon from "@lucide/svelte/icons/circle-help";
  import XIcon from "@lucide/svelte/icons/x";
  import type { Invitation } from "../lib/ipc/api";
  import { errorText } from "../lib/errors";
  import {
    type InvitationReply,
    type InvitationResponse,
    chosenResponse,
    replyRecipientNote,
    replyTexts,
    sentCommentNote,
  } from "../lib/invitation";
  import { invitationTooltip } from "../lib/invitation-actions.svelte";

  interface Props {
    card: Invitation;
    onRespond: (response: InvitationResponse, reply: InvitationReply | null) => Promise<void>;
  }

  let { card, onRespond }: Props = $props();

  let comment = $state("");
  let notify = $state(untrack(() => card.notify_by_default));
  let busy = $state(false);
  let notice = $state<string | null>(null);
  let error = $state<string | null>(null);

  const chosen = $derived(chosenResponse(card));
  const recipient = $derived(replyRecipientNote(card));
  const sentComment = $derived(sentCommentNote(card));

  const choices = [
    {
      response: "accept",
      action: "accept",
      label: m.invitation_accept,
      hint: m.invitation_accept_hint,
      icon: CheckIcon,
    },
    {
      response: "tentative",
      action: "maybe",
      label: m.invitation_maybe,
      hint: m.invitation_maybe_hint,
      icon: CircleHelpIcon,
    },
    {
      response: "decline",
      action: "decline",
      label: m.invitation_decline,
      hint: m.invitation_decline_hint,
      icon: XIcon,
    },
  ] as const;

  /** Répond (bouton ou commande du registre, avec le commentaire et le
   * choix « Prévenir l'organisateur » saisis sur la carte). */
  export async function respond(response: InvitationResponse): Promise<void> {
    if (busy) return;
    busy = true;
    error = null;
    notice = null;
    const sent = notify;
    try {
      await onRespond(response, sent ? replyTexts(card, response, comment) : null);
      comment = "";
      notice = sent ? m.invitation_responded_sent() : m.invitation_responded_silent();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="respond">
  <div class="choices" role="group" aria-label={m.invitation_respond_group()}>
    {#each choices as choice (choice.response)}
      {@const Icon = choice.icon}
      <button
        type="button"
        class="btn"
        class:btn-primary={chosen === choice.response}
        aria-pressed={chosen === choice.response}
        title={invitationTooltip(choice.action, choice.hint())}
        disabled={busy}
        onclick={() => respond(choice.response)}
      >
        <Icon size={16} aria-hidden="true" />
        {choice.label()}
      </button>
    {/each}
  </div>
  {#if sentComment}
    <p class="sent-comment">{sentComment}</p>
  {/if}
  <label class="comment">
    <span>{m.invitation_comment()}</span>
    <input type="text" bind:value={comment} disabled={busy || !notify} maxlength={2000} />
  </label>
  <label class="notify" title={m.invitation_notify_hint()}>
    <input type="checkbox" bind:checked={notify} disabled={busy} />
    <span>{m.invitation_notify()}</span>
  </label>
  {#if notify && recipient}
    <p class="recipient">{recipient}</p>
  {/if}
  {#if notice}
    <p class="notice" role="status">{notice}</p>
  {/if}
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
</div>

<style>
  .respond {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: 100%;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .choices .btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .comment {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .comment input {
    max-width: 32rem;
  }

  .notify {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }

  .notice,
  .error,
  .recipient,
  .sent-comment {
    margin: 0;
    font-size: var(--font-size-sm);
  }

  .notice,
  .recipient,
  .sent-comment {
    color: var(--color-text-muted);
  }

  .recipient,
  .sent-comment {
    overflow-wrap: anywhere;
  }

  .error {
    color: var(--color-danger);
  }
</style>

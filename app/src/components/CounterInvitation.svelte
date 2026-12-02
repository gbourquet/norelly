<script lang="ts">
  // Carte d'une proposition d'un autre horaire reçue par l'organisateur :
  // la carte d'invitation, avec qui propose, l'horaire proposé et l'horaire
  // actuel, le mot du participant, et les boutons « Accepter la
  // proposition » et « Refuser » tant qu'elle est à traiter. Rust décide
  // (participant connu, état) et envoie les messages ; l'interface en écrit
  // le sujet et le texte lisible dans la langue de l'utilisateur.
  import { m } from "../lib/paraglide/messages.js";
  import CheckIcon from "@lucide/svelte/icons/check";
  import XIcon from "@lucide/svelte/icons/x";
  import type { Api, Invitation } from "../lib/ipc/api";
  import { errorText } from "../lib/errors";
  import { invitationWhen, participantLabel } from "../lib/invitation";
  import { counterMail, counterStateText, currentWhen } from "../lib/invitation-counter";
  import { invitationTooltip } from "../lib/invitation-actions.svelte";
  import InvitationCard from "./InvitationCard.svelte";

  interface Props {
    message: number;
    card: Invitation;
    counter: NonNullable<Invitation["counter"]>;
    locale: string;
    api: Pick<Api, "acceptCounter" | "declineCounter">;
    /** Après une réponse envoyée : relire la carte. */
    onAnswered: () => void;
  }

  let { message, card, counter, locale, api, onAnswered }: Props = $props();

  let busy = $state(false);
  let failure = $state<string | null>(null);

  const proposed = $derived(invitationWhen(card, locale) ?? m.invitation_when_unknown());
  const current = $derived(currentWhen(card, locale) ?? m.invitation_when_unknown());
  const stateText = $derived(counterStateText(counter.state));

  /** Accepte ou refuse la proposition (bouton ou commande du registre). */
  export async function answer(accept: boolean): Promise<void> {
    if (busy) return;
    busy = true;
    failure = null;
    const mail = counterMail(card, locale, accept);
    try {
      if (accept) await api.acceptCounter(message, mail.subject, mail.text);
      else await api.declineCounter(message, mail.subject, mail.text);
      onAnswered();
    } catch (e) {
      failure = m.proposal_failed({ error: errorText(e) });
    } finally {
      busy = false;
    }
  }
</script>

{#snippet buttons()}
  <button
    class="btn btn-primary"
    type="button"
    disabled={busy}
    title={invitationTooltip("accept-proposal", m.proposal_accept_hint())}
    onclick={() => void answer(true)}
  >
    <CheckIcon size={16} aria-hidden="true" />
    <span>{m.proposal_accept()}</span>
  </button>
  <button
    class="btn"
    type="button"
    disabled={busy}
    title={invitationTooltip("decline-proposal", m.proposal_decline_hint())}
    onclick={() => void answer(false)}
  >
    <XIcon size={16} aria-hidden="true" />
    <span>{m.proposal_decline()}</span>
  </button>
{/snippet}

<InvitationCard {card} {locale} actions={counter.state === "pending" ? buttons : undefined}>
  <div class="counter">
    <p class="by" title={counter.proposer.address}>
      {m.proposal_proposed_by({ name: participantLabel(counter.proposer) })}
    </p>
    <dl class="times">
      <dt>{m.proposal_proposed()}</dt>
      <dd class="proposed">{proposed}</dd>
      <dt>{m.proposal_current()}</dt>
      <dd class="current">{current}</dd>
      {#if counter.comment.trim() !== ""}
        <dt>{m.proposal_comment()}</dt>
        <dd class="comment">{counter.comment}</dd>
      {/if}
    </dl>
    {#if stateText}
      <p class="state" role="status">{stateText}</p>
    {/if}
    {#if failure}
      <p class="failure" role="alert">{failure}</p>
    {/if}
  </div>
</InvitationCard>

<style>
  .counter {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-top: var(--space-2);
    border-top: var(--border-width) solid var(--color-border);
  }

  .by,
  .state,
  .failure {
    margin: 0;
    font-size: var(--font-size-sm);
  }

  .by {
    font-weight: var(--font-weight-medium);
  }

  .times {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-3);
    margin: 0;
    font-size: var(--font-size-sm);
  }

  dt {
    color: var(--color-text-muted);
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .proposed {
    font-weight: var(--font-weight-bold);
  }

  .current {
    color: var(--color-text-muted);
  }

  .comment {
    white-space: pre-wrap;
  }

  .state {
    color: var(--color-text-muted);
  }

  .failure {
    color: var(--color-danger);
  }

  .btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
</style>

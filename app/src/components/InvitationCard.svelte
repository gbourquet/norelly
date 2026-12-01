<script lang="ts">
  // Carte d'une invitation reçue, en tête du message qui la porte : titre,
  // date et heure dans le fuseau de l'utilisateur, lieu, organisateur,
  // participants, conflit avec l'agenda, avertissement sur l'expéditeur.
  // Toutes les décisions viennent de Rust (`message_invitation`) ; les
  // textes de l'invitation sont affichés échappés. `actions` accueille les
  // boutons de réponse ; `children`, un état propre à la méthode (réponse
  // envoyée, mise à jour, annulation, proposition).
  import type { Snippet } from "svelte";
  import { m } from "../lib/paraglide/messages.js";
  import CalendarIcon from "@lucide/svelte/icons/calendar";
  import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";
  import type { Invitation } from "../lib/ipc/api";
  import {
    conflictWhen,
    invitationBadge,
    invitationHeading,
    invitationWhen,
    organizerWarning,
    participantLabel,
    responseLabel,
    shownAttendees,
  } from "../lib/invitation";

  interface Props {
    card: Invitation;
    locale: string;
    actions?: Snippet;
    children?: Snippet;
  }

  let { card, locale, actions, children }: Props = $props();

  const title = $derived(card.title.trim() === "" ? m.invitation_untitled() : card.title);
  const when = $derived(invitationWhen(card, locale) ?? m.invitation_when_unknown());
  const warning = $derived(organizerWarning(card));
  const attendees = $derived(shownAttendees(card));
  const badge = $derived(invitationBadge(card));
</script>

<section class="card" aria-label={m.invitation_label({ title })}>
  {#if warning}
    <p class="warning" role="alert">
      <TriangleAlertIcon size={16} aria-hidden="true" />
      <span>{warning}</span>
    </p>
  {/if}
  <header class="head">
    <CalendarIcon size={20} aria-hidden="true" />
    <div class="titles">
      <span class="kind"
        >{invitationHeading(card)}{#if badge}<span class="tag badge">{badge}</span>{/if}</span
      >
      <h3 class="title">{title}</h3>
    </div>
  </header>
  <p class="when">
    {when}
    {#if card.recurring}<span class="tag">{m.invitation_repeats()}</span>{/if}
    {#if card.status === "tentative"}<span class="tag">{m.invitation_tentative()}</span>{/if}
  </p>
  {#if card.status === "cancelled"}
    <p class="cancelled">{m.invitation_cancelled()}</p>
  {/if}
  <dl class="facts">
    {#if card.location.trim() !== ""}
      <dt>{m.invitation_location()}</dt>
      <dd>{card.location}</dd>
    {/if}
    {#if card.organizer}
      <dt>{m.invitation_organizer()}</dt>
      <dd>
        <span title={card.organizer.address}>{participantLabel(card.organizer)}</span>
        {#if card.organizer.name.trim() !== ""}
          <span class="address">{card.organizer.address}</span>
        {/if}
      </dd>
    {/if}
    {#if card.attendees.length > 0}
      <dt>{m.invitation_attendees()}</dt>
      <dd>
        <ul class="people">
          {#each attendees.list as person, i (i)}
            <li title={person.address}>
              <span>{participantLabel(person)}</span>
              {#if person.is_self}<span class="you">({m.invitation_you()})</span>{/if}
              <span class="response">{responseLabel(person.partstat)}</span>
            </li>
          {/each}
          {#if attendees.more > 0}
            <li class="more">{m.invitation_more_attendees({ count: attendees.more })}</li>
          {/if}
        </ul>
      </dd>
    {/if}
  </dl>
  {#each card.conflicts as conflict (conflict.calendar + "/" + conflict.uid + conflict.start)}
    <p class="conflict" role="status">
      <TriangleAlertIcon size={14} aria-hidden="true" />
      <span
        >{m.invitation_conflict({
          title: conflict.title.trim() === "" ? m.invitation_untitled() : conflict.title,
          when: conflictWhen(conflict, locale),
        })}</span
      >
    </p>
  {/each}
  {#if card.own !== null}
    <p class="state">{m.invitation_your_response({ response: responseLabel(card.own) })}</p>
  {/if}
  {#if card.in_calendar !== null}
    <p class="state">{card.pending ? m.invitation_pending() : m.invitation_in_calendar()}</p>
  {/if}
  {@render children?.()}
  {#if actions}
    <div class="actions">{@render actions()}</div>
  {/if}
</section>

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border: var(--border-width) solid var(--color-border);
    border-left: 4px solid var(--color-accent);
    border-radius: var(--radius);
    background: var(--color-surface-raised);
    color: var(--color-text);
  }

  .warning {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--color-danger-bg);
    color: var(--color-danger);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    color: var(--color-accent);
  }

  .titles {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .kind {
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  .title {
    margin: 0;
    overflow-wrap: anywhere;
    color: var(--color-text);
    font-size: var(--font-size-lg);
    font-weight: var(--font-weight-bold);
  }

  .when {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    font-weight: var(--font-weight-medium);
  }

  .tag {
    padding: 0 var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--color-hover);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-normal);
  }

  .badge {
    margin-left: var(--space-2);
    background: var(--color-accent);
    color: var(--color-text-on-accent);
    letter-spacing: normal;
    text-transform: none;
  }

  .cancelled {
    margin: 0;
    color: var(--color-danger);
    font-weight: var(--font-weight-medium);
  }

  .facts {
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

  .address,
  .you,
  .response,
  .more {
    color: var(--color-text-muted);
  }

  .address::before {
    content: "<";
  }

  .address::after {
    content: ">";
  }

  .people {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .people li {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-2);
  }

  .response::before {
    content: "· ";
  }

  .conflict {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--color-warning-bg);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
  }

  .state {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  @media print {
    .actions {
      display: none;
    }
  }
</style>

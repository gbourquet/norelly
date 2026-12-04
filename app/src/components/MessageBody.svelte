<script lang="ts">
  import { m } from "../lib/paraglide/messages.js";
  import { errorText } from "../lib/errors";
  // Corps d'un message (ADR-004, « A+ ») : iframe mailview:// sandboxée
  // (allow-scripts sans allow-same-origin : origine opaque), dont seul
  // l'agent peut s'exécuter (CSP par empreinte). L'agent signale hauteur,
  // liens et touches par postMessage ; chaque message est validé
  // (parseAgentMessage) et les liens sont confiés au Rust (open_external).
  import ImageOffIcon from "@lucide/svelte/icons/image-off";
  import PaperclipIcon from "@lucide/svelte/icons/paperclip";
  import CalendarPlusIcon from "@lucide/svelte/icons/calendar-plus";
  import type {
    Api,
    AttachmentDto,
    CalendarAttachmentDto,
    Invitation,
    MessageViewDto,
  } from "../lib/ipc/api";
  import { attachmentOfferText } from "../lib/calendar-attachment";
  import { getLocale } from "../lib/paraglide/runtime.js";
  import { systemTimeZone } from "../lib/calendar-format";
  import InvitationCard from "./InvitationCard.svelte";
  import { changeLines, invitationBadge, reviewNote, withheldNote } from "../lib/invitation";
  import CounterInvitation from "./CounterInvitation.svelte";
  import InvitationResponse from "./InvitationResponse.svelte";
  import type {
    InvitationReply,
    InvitationResponse as InvitationResponseKind,
  } from "../lib/invitation";
  import ProposeTimeDialog from "./ProposeTimeDialog.svelte";
  import CalendarClockIcon from "@lucide/svelte/icons/calendar-clock";
  import {
    CounterProposalState,
    canProposeTime,
    sentCounterNote,
  } from "../lib/counter-proposal.svelte";
  import {
    type InvitationAction,
    cardActions,
    invitationActions,
    invitationTooltip,
  } from "../lib/invitation-actions.svelte";
  import type { Shortcut } from "../lib/commands/shortcut";
  import { mailviewUrl, parseAgentMessage } from "../lib/agent";
  import { attachmentName, fileSize } from "../lib/format";

  interface Props {
    message: number;
    api: Pick<
      Api,
      | "openMessage"
      | "messageInvitation"
      | "addInvitationToCalendar"
      | "removeCancelledEvent"
      | "acceptCounter"
      | "declineCounter"
      | "respondToInvitation"
      | "proposeNewTime"
      | "allowRemoteImages"
      | "setPreferPlainText"
      | "openExternal"
      | "openAttachment"
      | "saveAttachment"
      | "calendarAttachment"
    >;
    onKey: (shortcut: Shortcut) => void;
    /** « Ajouter à l'agenda » sur le fichier d'agenda joint `part`. */
    onAddToCalendar?: (part: string) => void;
  }

  let { message, api, onKey, onAddToCalendar }: Props = $props();

  /** « Proposer un autre horaire » : la carte se relit après l'envoi. */
  const counterProposal = new CounterProposalState(
    { proposeNewTime: (m, p) => api.proposeNewTime(m, p) },
    { zone: systemTimeZone, onSent: () => void loadInvitation() },
  );

  let view = $state<MessageViewDto | null>(null);
  /** Invitation portée par le message (carte en tête), s'il y en a une. */
  let invitation = $state<Invitation | null>(null);
  /** Action proposée sur la carte en cours (ajout, retrait) et son échec. */
  let following = $state(false);
  let followError = $state<string | null>(null);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let height = $state(80);
  let version = $state(0);
  let frame: HTMLIFrameElement | null = $state(null);

  /** Ce que propose chaque fichier d'agenda joint (billet, programme),
   * par chemin de partie ; absent tant qu'il n'est pas lu, `null` s'il ne
   * propose rien (invitation, fichier illisible). */
  let offers = $state<Record<string, CalendarAttachmentDto | null>>({});

  async function load(): Promise<void> {
    try {
      view = await api.openMessage(message);
      error = null;
      void loadOffers(view.attachments);
    } catch (e) {
      error = errorText(e);
    }
  }

  /** Lit les fichiers d'agenda joints déjà téléchargés : facultatif, une
   * erreur laisse la pièce jointe ordinaire. */
  async function loadOffers(attachments: AttachmentDto[]): Promise<void> {
    const shown = message;
    for (const a of attachments) {
      if (!a.calendar || !a.available || a.part in offers) continue;
      let offer: CalendarAttachmentDto | null;
      try {
        offer = await api.calendarAttachment(shown, a.part, systemTimeZone());
      } catch {
        offer = null;
      }
      if (shown === message) offers = { ...offers, [a.part]: offer };
    }
  }

  /** Carte de l'invitation : facultative, une erreur la laisse absente
   * (le message reste lisible). */
  async function loadInvitation(): Promise<void> {
    const shown = message;
    try {
      const card = await api.messageInvitation(shown, systemTimeZone());
      if (shown === message) invitation = card;
    } catch {
      if (shown === message) invitation = null;
    }
  }

  /** Suit l'action que Rust propose sur la carte (ajouter l'événement à
   * l'agenda, retirer l'événement annulé), puis relit la carte. */
  async function followProposal(proposal: "add" | "remove"): Promise<void> {
    const shown = message;
    following = true;
    followError = null;
    try {
      if (proposal === "add") await api.addInvitationToCalendar(shown);
      else await api.removeCancelledEvent(shown);
      await loadInvitation();
    } catch (e) {
      if (shown === message) followError = errorText(e);
    } finally {
      following = false;
    }
  }

  /** Répond à l'invitation du message (Rust relit l'invitation et
   * décide), puis relit la carte : la réponse choisie y reste marquée. */
  async function respond(
    response: InvitationResponseKind,
    reply: InvitationReply | null,
  ): Promise<void> {
    const shown = message;
    await api.respondToInvitation(shown, response, reply);
    await loadInvitation();
  }

  /** Réponse et proposition affichées sur la carte : les commandes du
   * registre passent par elles (commentaire saisi, état d'envoi). */
  let responder = $state<ReturnType<typeof InvitationResponse> | undefined>();
  let counterCard = $state<ReturnType<typeof CounterInvitation> | undefined>();

  /** Lance une action de la carte, comme son bouton. */
  async function runCardAction(action: InvitationAction): Promise<void> {
    const card = invitation;
    if (card === null) return;
    switch (action) {
      case "accept":
        return responder?.respond("accept");
      case "maybe":
        return responder?.respond("tentative");
      case "decline":
        return responder?.respond("decline");
      case "propose-time":
        counterProposal.start(message, card);
        return;
      case "add-to-calendar":
        return followProposal("add");
      case "remove-from-calendar":
        return followProposal("remove");
      case "accept-proposal":
        return counterCard?.answer(true);
      case "decline-proposal":
        return counterCard?.answer(false);
    }
  }

  // La carte affichée et ses actions, publiées pour les commandes du
  // registre (raccourcis, menu « Plus… » de la conversation).
  $effect(() => {
    const actions = cardActions(invitation);
    return invitationActions.publish(message, { actions, run: runCardAction });
  });

  $effect(() => {
    void message;
    view = null;
    invitation = null;
    offers = {};
    followError = null;
    void load();
    void loadInvitation();
  });

  function onMessage(event: MessageEvent): void {
    const parsed = parseAgentMessage(event, frame?.contentWindow);
    if (parsed === null) return;
    switch (parsed.type) {
      case "height":
        height = Math.max(parsed.height, 40);
        break;
      case "link":
        api.openExternal(parsed.href).catch((e: unknown) => {
          notice = m.message_link_failed({ error: errorText(e) });
        });
        break;
      case "key":
        onKey(parsed.shortcut);
        break;
    }
  }

  // Impression : le cadre garde la largeur de l'écran, pour que la hauteur
  // annoncée par l'agent reste juste (aucun script ne tourne pendant la
  // mise en page du papier). Plus large que la feuille, la page est réduite
  // à sa largeur par le moteur (WebKitGTK et WebView2 le font par défaut).
  // Réglé directement sur l'élément : l'impression suit l'événement sans
  // attendre une mise à jour de Svelte.
  function keepWidthForPrint(): void {
    if (frame !== null && frame.clientWidth > 0) frame.style.width = `${frame.clientWidth}px`;
  }

  function releasePrintWidth(): void {
    if (frame !== null) frame.style.width = "";
  }

  async function reloadAfter(action: () => Promise<void>): Promise<void> {
    try {
      await action();
      await load();
      version += 1;
    } catch (e) {
      notice = errorText(e);
    }
  }

  async function attachment(part: string, open: boolean): Promise<void> {
    notice = null;
    try {
      if (open) {
        await api.openAttachment(message, part);
      } else {
        const saved = await api.saveAttachment(message, part, m.message_save_dialog_title());
        if (saved !== null) notice = m.message_saved_as({ path: saved });
      }
      await load();
    } catch (e) {
      notice = errorText(e);
    }
  }
</script>

{#snippet proposalActions()}
  {#if invitation?.review.proposal === "add_to_calendar"}
    <button
      class="btn btn-primary"
      type="button"
      disabled={following}
      title={invitationTooltip("add-to-calendar", m.invitation_add_to_calendar_hint())}
      onclick={() => followProposal("add")}>{m.invitation_add_to_calendar()}</button
    >
  {:else if invitation?.review.proposal === "remove_from_calendar"}
    <button
      class="btn"
      type="button"
      disabled={following}
      title={invitationTooltip("remove-from-calendar", m.invitation_remove_from_calendar_hint())}
      onclick={() => followProposal("remove")}>{m.invitation_remove_from_calendar()}</button
    >
  {/if}
{/snippet}

<svelte:window
  onmessage={onMessage}
  onbeforeprint={keepWidthForPrint}
  onafterprint={releasePrintWidth}
/>

<div class="body">
  {#if error}
    <p class="error" role="alert">{m.message_unreadable({ error })}</p>
  {:else if view === null}
    <p class="loading">{m.common_loading()}</p>
  {:else}
    {#if invitation?.counter}
      <CounterInvitation
        bind:this={counterCard}
        {message}
        card={invitation}
        counter={invitation.counter}
        locale={getLocale()}
        {api}
        onAnswered={() => void loadInvitation()}
      />
    {:else if invitation}
      {@const card = invitation}
      {@const changes = changeLines(card, getLocale())}
      {@const note = reviewNote(card)}
      {@const withheld = withheldNote(card)}
      {@const counterNote = sentCounterNote(card, getLocale())}
      <InvitationCard
        {card}
        locale={getLocale()}
        actions={card.review.proposal === "nothing" && !card.respondable && !canProposeTime(card)
          ? undefined
          : cardActions}
      >
        {#if changes.length > 0}
          <div class="changes">
            <p class="changes-title">{invitationBadge(card) ?? m.invitation_changes()}</p>
            <ul>
              {#each changes as line, i (i)}
                <li>{line}</li>
              {/each}
            </ul>
          </div>
        {/if}
        {#if note}
          <p class="review-note" role="status">{note}</p>
        {/if}
        {#if withheld}
          <p class="review-note" role="status">{withheld}</p>
        {/if}
        {#if counterNote !== null}
          <p class="counter-note" class:declined={card.sent_counter?.declined} role="status">
            {counterNote}
          </p>
        {/if}
        {#if followError}
          <p class="error" role="alert">{followError}</p>
        {/if}
      </InvitationCard>
      {#snippet cardActions()}
        {@render proposalActions()}
        {#if card.respondable}
          <InvitationResponse bind:this={responder} {card} onRespond={respond} />
        {/if}
        {#if canProposeTime(card)}
          <button
            class="btn"
            type="button"
            title={invitationTooltip("propose-time", m.invitation_propose_time_hint())}
            onclick={() => counterProposal.start(message, card)}
          >
            <CalendarClockIcon size={16} aria-hidden="true" />
            <span>{m.invitation_propose_time()}</span>
          </button>
        {/if}
      {/snippet}
      <ProposeTimeDialog proposal={counterProposal} locale={getLocale()} />
    {/if}
    {#if view.blocked_images > 0}
      <div class="banner" role="status">
        <ImageOffIcon size={16} aria-hidden="true" />
        <span>{m.message_images_blocked({ count: view.blocked_images })}</span>
        <button
          class="btn"
          type="button"
          onclick={() => reloadAfter(() => api.allowRemoteImages(message))}
          >{m.message_show_images()}</button
        >
      </div>
    {/if}
    {#if view.notice}
      <p class="notice" role="status">
        {view.notice === "too_complex"
          ? m.message_notice_too_complex()
          : view.notice === "too_long"
            ? m.message_notice_too_long()
            : m.message_notice_not_available()}
      </p>
    {/if}
    {#if view.has_html}
      <div class="mode">
        <button
          class="btn btn-ghost"
          type="button"
          onclick={() => reloadAfter(() => api.setPreferPlainText(view?.mode !== "text"))}
          >{view.mode === "text" ? m.message_show_html() : m.message_show_text()}</button
        >
      </div>
    {/if}
    <iframe
      bind:this={frame}
      class="frame"
      title={m.message_frame_title()}
      src={mailviewUrl(message, version)}
      sandbox="allow-scripts"
      referrerpolicy="no-referrer"
      style:height="{height}px"
    ></iframe>
    {#if view.attachments.length > 0}
      <ul class="attachments" aria-label={m.message_attachments()}>
        {#each view.attachments as a (a.part)}
          <li>
            <PaperclipIcon size={14} aria-hidden="true" />
            <span class="name" title={a.media_type}>{attachmentName(a)}</span>
            <span class="size">{fileSize(a.size)}{a.available ? "" : m.message_to_download()}</span>
            {#if onAddToCalendar}
              {@const offer = offers[a.part]}
              {#if offer}
                <span class="offer">{attachmentOfferText(offer, getLocale())}</span>
                <button
                  class="btn"
                  type="button"
                  title={m.message_add_to_calendar_hint()}
                  onclick={() => onAddToCalendar(a.part)}
                >
                  <CalendarPlusIcon size={16} aria-hidden="true" />
                  <span>{m.message_add_to_calendar()}</span>
                </button>
              {/if}
            {/if}
            {#if a.can_open}
              <button class="btn btn-ghost" type="button" onclick={() => attachment(a.part, true)}
                >{m.message_open()}</button
              >
            {/if}
            <button class="btn btn-ghost" type="button" onclick={() => attachment(a.part, false)}
              >{m.message_save()}</button
            >
          </li>
        {/each}
      </ul>
    {/if}
    {#if notice}
      <p class="notice transient" role="status">{notice}</p>
    {/if}
  {/if}
</div>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .counter-note {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .counter-note.declined {
    color: var(--color-warning);
  }

  .frame {
    width: 100%;
    border: none;
    border-radius: var(--radius);
    background: #fff;
  }

  .banner {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius);
    background: var(--color-warning-bg);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
  }

  .mode {
    display: flex;
    justify-content: flex-end;
  }

  .changes {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--color-hover);
    font-size: var(--font-size-sm);
  }

  .changes-title {
    margin: 0 0 var(--space-1);
    font-weight: var(--font-weight-medium);
  }

  .changes ul {
    margin: 0;
    padding-left: var(--space-4);
    overflow-wrap: anywhere;
  }

  .review-note {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  /* Papier : le corps, l'avis d'affichage simplifié et le nom des pièces
     jointes, sans les boutons ni les messages d'une action. En bloc : les
     moteurs coupent mal une colonne flexible entre deux pages. */
  @media print {
    .body {
      display: block;
    }

    .banner,
    .mode,
    .transient,
    .attachments button {
      display: none;
    }
  }

  .attachments {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  /* Nom, taille et boutons sur une ligne ; l'aperçu d'un fichier d'agenda
     sur la suivante, sous le nom, pour que rien ne soit tassé. */
  .attachments li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-2);
    padding: var(--space-1) 0;
  }

  .attachments li .btn,
  .size {
    flex: none;
    white-space: nowrap;
  }

  .offer {
    order: 1;
    flex-basis: 100%;
    min-width: 0;
    padding-left: calc(14px + var(--space-2));
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .size,
  .loading,
  .notice {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .error {
    color: var(--color-danger);
  }
</style>

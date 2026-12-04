<script lang="ts" generics="C">
  // Agendas du panneau de navigation, groupés par propriétaire (« Sur cet
  // ordinateur », puis chaque compte) : case pour afficher ou masquer,
  // couleur, nom, menu « ⋯ » (renommer, couleur, exporter, supprimer ;
  // pas de suppression pour un agenda principal), puis « Nouvel agenda »,
  // « S'abonner à un agenda… » et « Plus… » (importer, synchroniser,
  // envoyer ses disponibilités). Un agenda abonné porte une icône
  // (lecture seule, mis à jour depuis son lien ; cause du dernier échec)
  // et son menu propose Rafraîchir et Se désabonner… à la place de
  // Supprimer…. Un agenda en ligne en lecture seule porte un cadenas. Un
  // agenda en ligne qui se partage propose « Partager… » ;
  // sinon une phrase non cliquable dit pourquoi. Les invitations reçues à
  // un agenda partagé suivent la liste (Accepter, Refuser).
  import { DropdownMenu } from "bits-ui";
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import PencilIcon from "@lucide/svelte/icons/pencil";
  import PaletteIcon from "@lucide/svelte/icons/palette";
  import TrashIcon from "@lucide/svelte/icons/trash-2";
  import DownloadIcon from "@lucide/svelte/icons/download";
  import RssIcon from "@lucide/svelte/icons/rss";
  import LockIcon from "@lucide/svelte/icons/lock";
  import RefreshIcon from "@lucide/svelte/icons/refresh-cw";
  import AlertIcon from "@lucide/svelte/icons/triangle-alert";
  import ShareIcon from "@lucide/svelte/icons/user-plus";
  import InfoIcon from "@lucide/svelte/icons/info";
  import { m } from "../lib/paraglide/messages.js";
  import type { AccountDto, CalendarDto } from "../lib/ipc/api";
  import type { CommandRegistry } from "../lib/commands/registry";
  import { RegistryWatch } from "../lib/commands/watch.svelte";
  import { describeCommand } from "../lib/commands/describe";
  import { calendarListActions } from "../lib/visible-actions";
  import CommandMenu from "./CommandMenu.svelte";
  import {
    feedFailureText,
    groupCalendars,
    type CalendarManager,
  } from "../lib/calendar-manage.svelte";
  import type { CalendarSharing } from "../lib/calendar-sharing.svelte";

  interface Props {
    calendars: CalendarDto[];
    accounts: AccountDto[];
    manager: CalendarManager;
    /** Partage des agendas en ligne et invitations reçues. */
    sharing: CalendarSharing;
    registry: CommandRegistry<C>;
    context: C;
    /** Renommer ou changer la couleur : dialogue de l'agenda. */
    onEdit: (calendar: CalendarDto) => void;
    /** Supprimer : confirmation avec le nombre d'événements. */
    onDelete: (calendar: CalendarDto) => void;
  }

  let { calendars, accounts, manager, sharing, registry, context, onEdit, onDelete }: Props =
    $props();

  const groups = $derived(groupCalendars(calendars, accounts));
  const actions = calendarListActions();

  // Le registre n'est pas réactif : relecture à chaque modification.
  const watch = new RegistryWatch(() => registry);

  function describe(id: string, label?: string) {
    void watch.version;
    return describeCommand(registry, id, context, label);
  }
</script>

<section class="calendars" aria-labelledby="calendar-list-title">
  <h2 id="calendar-list-title">{m.calendar_list()}</h2>
  {#each groups as group (group.title ?? "")}
    <h3 class="owner">{group.title ?? m.calendar_primary_this_computer()}</h3>
    <ul>
      {#each group.calendars as calendar (calendar.id)}
        {@const menuLabel = m.calendar_menu({ name: calendar.name })}
        <li class:hidden={!calendar.visible}>
          <label class="toggle" title={m.calendar_show({ name: calendar.name })}>
            <input
              type="checkbox"
              checked={calendar.visible}
              aria-label={m.calendar_show({ name: calendar.name })}
              style:--swatch={calendar.color.background}
              style:--swatch-text={calendar.color.text}
              onchange={() => void manager.toggle(calendar)}
            />
            <span class="name">{calendar.name}</span>
          </label>
          {#if calendar.subscription}
            {@const subscribed = m.calendar_subscribed({ host: calendar.subscription.host })}
            {#if calendar.subscription.failure}
              {@const failed = m.calendar_subscription_failed({
                reason: feedFailureText(calendar.subscription.failure),
              })}
              <span class="badge warning" role="img" title={failed} aria-label={failed}>
                <AlertIcon size={14} aria-hidden="true" />
              </span>
            {/if}
            <span class="badge" role="img" title={subscribed} aria-label={subscribed}>
              <RssIcon size={14} aria-hidden="true" />
            </span>
          {:else if calendar.read_only}
            {@const readOnly = m.calendar_online_read_only()}
            <span class="badge" role="img" title={readOnly} aria-label={readOnly}>
              <LockIcon size={14} aria-hidden="true" />
            </span>
          {/if}
          <DropdownMenu.Root>
            <DropdownMenu.Trigger>
              {#snippet child({ props })}
                <button
                  {...props}
                  class="btn btn-ghost icon calendar-menu"
                  type="button"
                  title={menuLabel}
                  aria-label={menuLabel}
                >
                  <EllipsisIcon size={16} aria-hidden="true" />
                </button>
              {/snippet}
            </DropdownMenu.Trigger>
            <DropdownMenu.Portal>
              <DropdownMenu.Content class="menu" aria-label={menuLabel} align="end" sideOffset={4}>
                {#if calendar.subscription}
                  <DropdownMenu.Item
                    class="menu-item"
                    disabled={manager.refreshing !== null}
                    onSelect={() => void manager.refresh(calendar)}
                  >
                    <RefreshIcon size={16} aria-hidden="true" />
                    <span class="menu-label">{m.calendar_refresh()}</span>
                  </DropdownMenu.Item>
                {/if}
                <DropdownMenu.Item class="menu-item" onSelect={() => onEdit(calendar)}>
                  <PencilIcon size={16} aria-hidden="true" />
                  <span class="menu-label">{m.calendar_rename()}</span>
                </DropdownMenu.Item>
                <DropdownMenu.Item class="menu-item" onSelect={() => onEdit(calendar)}>
                  <PaletteIcon size={16} aria-hidden="true" />
                  <span class="menu-label">{m.calendar_recolor()}</span>
                </DropdownMenu.Item>
                <DropdownMenu.Item
                  class="menu-item"
                  onSelect={() => void manager.exportCalendar(calendar)}
                >
                  <DownloadIcon size={16} aria-hidden="true" />
                  <span class="menu-label">{m.calendar_export()}</span>
                </DropdownMenu.Item>
                {@const unavailable = sharing.unavailableText(sharing.stateOf(calendar.id))}
                {#if unavailable === null}
                  <DropdownMenu.Item class="menu-item" onSelect={() => void sharing.open(calendar)}>
                    <ShareIcon size={16} aria-hidden="true" />
                    <span class="menu-label">{m.calendar_share()}</span>
                  </DropdownMenu.Item>
                {:else}
                  <p class="menu-note">
                    <InfoIcon size={14} aria-hidden="true" />
                    <span>{unavailable}</span>
                  </p>
                {/if}
                {#if !calendar.primary}
                  <DropdownMenu.Separator class="menu-separator" />
                  <DropdownMenu.Item class="menu-item" onSelect={() => onDelete(calendar)}>
                    <TrashIcon size={16} aria-hidden="true" />
                    <span class="menu-label"
                      >{calendar.subscription
                        ? m.calendar_unsubscribe()
                        : m.calendar_delete()}</span
                    >
                  </DropdownMenu.Item>
                {/if}
              </DropdownMenu.Content>
            </DropdownMenu.Portal>
          </DropdownMenu.Root>
        </li>
      {/each}
    </ul>
  {/each}
  {#if manager.refreshing !== null}
    <p class="status" aria-live="polite">
      {m.calendar_refreshing({
        name: calendars.find((c) => c.id === manager.refreshing)?.name ?? "",
      })}
    </p>
  {/if}
  {#if manager.error}
    <p class="error" role="alert">{manager.error}</p>
  {/if}
  {#if manager.notice}
    <p class="notice" role="status">{manager.notice}</p>
  {/if}
  {#if sharing.invitations.length > 0}
    <section class="invitations" aria-labelledby="calendar-invitations-title">
      <h3 id="calendar-invitations-title" class="owner">{m.calendar_share_invitations()}</h3>
      <ul>
        {#each sharing.invitations as invitation (`${invitation.account_id}:${invitation.uid}`)}
          {@const name = sharing.invitationName(invitation)}
          <li class="invitation">
            <span class="invitation-text"
              >{m.calendar_share_invitation({ owner: sharing.inviter(invitation), name })}</span
            >
            <span class="invitation-access"
              >{invitation.access === "read_write"
                ? m.calendar_share_read_write()
                : m.calendar_share_read()}</span
            >
            <span class="invitation-actions">
              <button
                class="btn btn-primary"
                type="button"
                disabled={sharing.replying !== null}
                title={m.calendar_share_accept_label({ name })}
                aria-label={m.calendar_share_accept_label({ name })}
                onclick={() => void sharing.reply(invitation, true)}
                >{m.calendar_share_accept()}</button
              >
              <button
                class="btn"
                type="button"
                disabled={sharing.replying !== null}
                title={m.calendar_share_decline_label({ name })}
                aria-label={m.calendar_share_decline_label({ name })}
                onclick={() => void sharing.reply(invitation, false)}
                >{m.calendar_share_decline()}</button
              >
            </span>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
  {#if sharing.error}
    <p class="error" role="alert">{sharing.error}</p>
  {/if}
  {#if sharing.notice}
    <p class="notice" role="status">{sharing.notice}</p>
  {/if}
  {#each actions.primary as action (action.command)}
    {@const d = describe(action.command, action.label?.())}
    {#if d !== null}
      <button
        class="btn btn-ghost new"
        type="button"
        title={d.tooltip}
        disabled={!d.enabled}
        onclick={() => void registry.execute(action.command, context)}
      >
        <action.icon size={16} aria-hidden="true" />
        <span>{d.label}</span>
      </button>
    {/if}
  {/each}
  <CommandMenu actions={actions.more} {registry} {context} label={m.action_more()} align="start">
    {#snippet trigger({ props })}
      <button {...props} class="btn btn-ghost new" type="button" title={m.action_more()}>
        <EllipsisIcon size={16} aria-hidden="true" />
        <span>{m.action_more()}</span>
      </button>
    {/snippet}
  </CommandMenu>
</section>

<style>
  .calendars {
    padding: 0 var(--space-2);
  }

  h2 {
    margin: var(--space-2) 0 var(--space-1);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-bold);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  h3.owner {
    margin: var(--space-2) 0 0;
    overflow: hidden;
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-normal);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    border-radius: var(--radius-sm);
  }

  li:hover {
    background: var(--color-hover);
  }

  li.hidden .name {
    color: var(--color-text-muted);
  }

  .toggle {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    padding: var(--space-1) var(--space-1);
    cursor: pointer;
  }

  /* Case à la couleur de l'agenda : pleine si affiché, cerclée sinon. */
  .toggle input {
    display: grid;
    flex: none;
    place-content: center;
    width: 16px;
    height: 16px;
    margin: 0;
    border: 2px solid var(--swatch);
    border-radius: var(--radius-sm);
    background: transparent;
    appearance: none;
    cursor: pointer;
  }

  .toggle input:checked {
    background: var(--swatch);
  }

  .toggle input:checked::after {
    width: 4px;
    height: 8px;
    margin-top: -2px;
    border: solid var(--swatch-text);
    border-width: 0 2px 2px 0;
    content: "";
    transform: rotate(45deg);
  }

  .toggle input:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: 2px;
  }

  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  /* « ⋯ » toujours visible, discret, comme celui d'un compte. */
  .calendar-menu {
    flex: none;
    color: var(--color-text-muted);
  }

  li:hover .calendar-menu,
  .calendar-menu[aria-expanded="true"] {
    color: var(--color-text);
  }

  .new {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    margin-top: var(--space-1);
    padding: var(--space-1);
    justify-content: flex-start;
    /* Libellé trop long pour le panneau : à la ligne, aligné à gauche. */
    text-align: left;
  }

  /* Agenda abonné : icône discrète ; un échec en couleur d'alerte. */
  .badge {
    display: inline-flex;
    flex: none;
    align-items: center;
    color: var(--color-text-muted);
  }

  .badge.warning {
    color: var(--color-warning);
  }

  /* Raison pour laquelle « Partager… » n'est pas proposé : texte du
     menu, discret, non cliquable (le menu est rendu hors du composant). */
  :global(.menu-note) {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    max-width: 260px;
    margin: 0;
    padding: var(--space-1) var(--space-2);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  :global(.menu-note svg) {
    flex: none;
    margin-top: 2px;
  }

  li.invitation {
    flex-direction: column;
    align-items: stretch;
    gap: var(--space-1);
    padding: var(--space-1);
  }

  li.invitation:hover {
    background: none;
  }

  .invitation-text {
    overflow-wrap: anywhere;
  }

  .invitation-access {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .invitation-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .status {
    margin: var(--space-1) 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .error {
    margin: var(--space-1) 0;
    color: var(--color-danger);
    font-size: var(--font-size-sm);
  }

  .notice {
    margin: var(--space-1) 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
</style>

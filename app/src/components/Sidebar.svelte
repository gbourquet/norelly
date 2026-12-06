<script lang="ts" generics="C">
  import LogInIcon from "@lucide/svelte/icons/log-in";
  import KeyRoundIcon from "@lucide/svelte/icons/key-round";
  import ServerCogIcon from "@lucide/svelte/icons/server-cog";
  import { m } from "../lib/paraglide/messages.js";
  import { folderLabel, folderServerName } from "../lib/folder-label";
  // Panneau de navigation : bascule Courrier / Agenda / Tâches, « Nouveau
  // message », boîte de réception unifiée, comptes et leurs dossiers
  // (chacun avec son menu d'actions), puis carnet, ajout de compte,
  // paramètres et menu « Aide » en bas. Dans l'agenda, le panneau de
  // l'agenda (`calendarPane`) remplace le courrier ; dans les tâches,
  // leurs listes (`tasksPane`).
  import InboxIcon from "@lucide/svelte/icons/inbox";
  import FolderIcon from "@lucide/svelte/icons/folder";
  import SendIcon from "@lucide/svelte/icons/send";
  import FileIcon from "@lucide/svelte/icons/file-pen";
  import ArchiveIcon from "@lucide/svelte/icons/archive";
  import TrashIcon from "@lucide/svelte/icons/trash-2";
  import BanIcon from "@lucide/svelte/icons/ban";
  import MailIcon from "@lucide/svelte/icons/mail";
  import PlusIcon from "@lucide/svelte/icons/plus";
  import WifiOffIcon from "@lucide/svelte/icons/wifi-off";
  import LoaderIcon from "@lucide/svelte/icons/loader-circle";
  import SquarePenIcon from "@lucide/svelte/icons/square-pen";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import RefreshIcon from "@lucide/svelte/icons/refresh-cw";
  import CalendarSyncIcon from "@lucide/svelte/icons/calendar-sync";
  import OutboxIcon from "@lucide/svelte/icons/send-horizontal";
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import FolderPlusIcon from "@lucide/svelte/icons/folder-plus";
  import ContactIcon from "@lucide/svelte/icons/book-user";
  import HelpIcon from "@lucide/svelte/icons/circle-question-mark";
  import { folderPayload, type DragMove } from "../lib/drag-move.svelte";
  import type { AccountDto, FolderDto, ScopeDto } from "../lib/ipc/api";
  import type { CommandRegistry } from "../lib/commands/registry";
  import { RegistryWatch } from "../lib/commands/watch.svelte";
  import { describeCommand } from "../lib/commands/describe";
  import type { Snippet } from "svelte";
  import {
    folderMenuActions,
    helpMenuActions,
    viewSwitchActions,
    viewSwitchPressed,
    calendarCreateAction,
    type VisibleAction,
  } from "../lib/visible-actions";
  import CommandMenu from "./CommandMenu.svelte";
  import CommandContextMenu from "./CommandContextMenu.svelte";

  interface Props {
    accounts: AccountDto[];
    folders: Record<number, FolderDto[]>;
    offline: Record<number, string>;
    /** Comptes en cours de synchronisation : dossiers traités sur le total. */
    syncing?: Record<number, { done: number; total: number }>;
    /** Comptes OAuth à reconnecter (bouton visible sur la ligne). */
    reauth?: Record<number, true>;
    /** Comptes dont Google refuse le mot de passe d'application. */
    appPassword?: Record<number, true>;
    scope: ScopeDto;
    selectedId: number | null;
    onScope: (scope: ScopeDto, account: number | null) => void;
    onAdd: () => void;
    registry: CommandRegistry<C>;
    context: C;
    /** Sélectionne un compte ; renvoie le contexte des commandes à jour. */
    onAccount: (id: number) => C;
    /** Contexte des commandes qui visent le dossier `folder` du compte
     * `account` ; `target` : le dossier devient la cible des commandes
     * (menu du dossier choisi). */
    onFolder: (account: number, folder: FolderDto, target: boolean) => C;
    /** Glisser-déposer en cours : dossier ou premier niveau survolés ;
     * un dossier ordinaire peut lui-même être glissé. */
    drag?: DragMove;
    /** Le carnet d'adresses est affiché (aucun dossier n'est alors le
     * dossier courant). */
    contactsActive?: boolean;
    /** L'agenda est affiché : `calendarPane` remplace le courrier. */
    calendarActive?: boolean;
    calendarPane?: Snippet;
    /** Les tâches sont affichées : `tasksPane` remplace le courrier. */
    tasksActive?: boolean;
    tasksPane?: Snippet;
  }

  let {
    accounts,
    folders,
    offline,
    syncing = {},
    reauth = {},
    appPassword = {},
    scope,
    selectedId,
    onScope,
    onAdd,
    registry,
    context,
    onAccount,
    onFolder,
    drag,
    contactsActive = false,
    calendarActive = false,
    calendarPane,
    tasksActive = false,
    tasksPane,
  }: Props = $props();

  /** Hauteurs du haut et du pied, collés : un élément amené en vue (Tab,
   * recherche) s'arrête à leur bord au lieu de passer dessous. */
  let topHeight = $state(0);
  let footerHeight = $state(0);

  /** Bouton de la souris enfoncé (ou doigt posé) sur un dossier : début
   * possible d'un glisser (dossiers ordinaires seulement). Au doigt, l'appui
   * long ouvre aussi le menu du dossier, qui l'emporte si le doigt ne bouge
   * pas. */
  function press(e: PointerEvent, account: number, folder: FolderDto): void {
    if (drag === undefined || e.button !== 0) return;
    const payload = folderPayload(account, folder);
    if (payload !== null) drag.grab(payload, e, folderMenuActions(folder).length > 0);
  }

  function dragged(folder: FolderDto): boolean {
    return drag?.payload?.kind === "folder" && drag.payload.folder.id === folder.id;
  }

  // Le registre n'est pas réactif : relecture à chaque modification.
  const watch = new RegistryWatch(() => registry);

  function describe(id: string, label?: string) {
    void watch.version;
    return describeCommand(registry, id, context, label);
  }

  const write = $derived(describe("compose.new"));
  const createEvent = calendarCreateAction();
  const newEvent = $derived(describe(createEvent.command, createEvent.label?.()));
  const help = $derived(describe("help.shortcuts"));
  const settings = $derived(describe("settings.open", m.sidebar_settings()));
  const contacts = $derived(describe("contacts.open", m.sidebar_contacts()));
  const switches = viewSwitchActions();
  const shownView = $derived(
    calendarActive ? "calendar" : tasksActive ? "tasks" : contactsActive ? "contacts" : "mail",
  );

  /** Entrées du menu d'un compte sans objet pour un compte à mot de passe
   * (reconnexion chez un fournisseur), ou pour un compte OAuth (mot de
   * passe et serveurs imposés par le fournisseur). */
  const PASSWORD_HIDDEN = ["account.reconnect"];
  const OAUTH_HIDDEN = ["account.change-password", "account.change-servers"];

  /** Menu d'un compte : actions qui visent le compte sélectionné. */
  const accountActions: VisibleAction[] = [
    { command: "account.sync", icon: RefreshIcon, label: m.sidebar_sync, section: 0 },
    { command: "account.reconnect", icon: LogInIcon, label: m.sidebar_reconnect, section: 0 },
    {
      command: "account.change-password",
      icon: KeyRoundIcon,
      label: m.sidebar_change_password,
      section: 0,
    },
    {
      command: "account.change-servers",
      icon: ServerCogIcon,
      label: m.sidebar_server_settings,
      section: 0,
    },
    { command: "drafts.open", icon: FileIcon, section: 0 },
    { command: "compose.outbox", icon: OutboxIcon, section: 0 },
    { command: "account.new-folder", icon: FolderPlusIcon, section: 1 },
    { command: "account.archive-folder", icon: ArchiveIcon, section: 1 },
    {
      command: "account.online-calendar",
      icon: CalendarSyncIcon,
      label: m.sidebar_online_calendar,
      section: 1,
    },
    { command: "account.remove", icon: TrashIcon, label: m.sidebar_remove, section: 2 },
  ];

  const ICONS = {
    inbox: InboxIcon,
    sent: SendIcon,
    drafts: FileIcon,
    archive: ArchiveIcon,
    trash: TrashIcon,
    junk: BanIcon,
  } as const;

  function icon(role: string): typeof FolderIcon {
    return role in ICONS ? ICONS[role as keyof typeof ICONS] : FolderIcon;
  }

  const unifiedSelected = $derived(
    !contactsActive && scope.kind === "unified" && scope.role === "inbox",
  );
  const totalUnread = $derived(
    Object.values(folders)
      .flat()
      .filter((f) => f.role === "inbox")
      .reduce((n, f) => n + f.unread, 0),
  );

  function serverNameTitle(f: FolderDto): string | undefined {
    const name = folderServerName(f);
    return name === undefined ? undefined : m.mailbox_server_name({ name });
  }
</script>

<div class="sidebar" style:--sidebar-top="{topHeight}px" style:--sidebar-footer="{footerHeight}px">
  <!-- En haut du panneau, toujours visible : seuls les comptes, dossiers
       et agendas défilent dessous. -->
  <div class="top" bind:offsetHeight={topHeight}>
    <header>
      <span class="brand">{m.app_name()}</span>
      <button
        class="btn help"
        type="button"
        aria-label={help?.label}
        title={help?.tooltip}
        onclick={() => void registry.execute("help.shortcuts", context)}
      >
        <span aria-hidden="true">?</span>
      </button>
    </header>
    <div class="switch" role="group" aria-label={m.sidebar_switch()}>
      {#each switches as action (action.command)}
        {@const d = describe(action.command, action.label?.())}
        {@const pressed = viewSwitchPressed(action.command, shownView)}
        <button
          class="btn switch-button"
          class:pressed
          type="button"
          title={d?.tooltip}
          aria-pressed={pressed}
          onclick={() => void registry.execute(action.command, context)}
        >
          <action.icon size={16} aria-hidden="true" />
          <span>{d?.label}</span>
        </button>
      {/each}
    </div>

    {#if calendarActive && calendarPane}
      <button
        class="btn btn-primary write"
        type="button"
        title={newEvent?.tooltip}
        disabled={!newEvent?.enabled}
        onclick={() => void registry.execute(createEvent.command, context)}
      >
        <createEvent.icon size={16} aria-hidden="true" />
        <span>{newEvent?.label}</span>
      </button>
    {:else if !(tasksActive && tasksPane)}
      <button
        class="btn btn-primary write"
        type="button"
        title={write?.tooltip}
        disabled={!write?.enabled}
        onclick={() => void registry.execute("compose.new", context)}
      >
        <SquarePenIcon size={16} aria-hidden="true" />
        <span>{write?.label}</span>
      </button>
    {/if}
  </div>

  {#if calendarActive && calendarPane}
    {@render calendarPane()}
  {:else if tasksActive && tasksPane}
    {@render tasksPane()}
  {:else}
    {#if accounts.length === 0}
      <p class="empty">{m.sidebar_no_account()}</p>
    {:else}
      <ul class="folders" aria-label={m.sidebar_unified()}>
        <li class:selected={unifiedSelected}>
          <button
            class="folder"
            type="button"
            aria-current={unifiedSelected ? "true" : undefined}
            onclick={() => onScope({ kind: "unified", role: "inbox" }, null)}
          >
            <InboxIcon size={16} aria-hidden="true" />
            <span class="label">{m.mailbox_unified_inbox()}</span>
            {#if totalUnread > 0}<span class="unread">{totalUnread}</span>{/if}
          </button>
        </li>
      </ul>
      <ul class="accounts" aria-label={m.sidebar_accounts()}>
        {#each accounts as account (account.id)}
          <li>
            <div
              class="account"
              class:current={account.id === selectedId}
              class:drop-over={drag?.overRoot === account.id}
              data-drop-account={account.id}
            >
              <MailIcon size={16} aria-hidden="true" />
              <span class="labels">
                <span class="name">{account.display_name}</span>
                <span class="address">{account.address}</span>
              </span>
              {#if offline[account.id]}
                <span
                  class="offline"
                  title={m.sidebar_offline_reason({ reason: offline[account.id] ?? "" })}
                >
                  <WifiOffIcon size={14} aria-label={m.common_offline()} />
                </span>
              {/if}
              <CommandMenu
                actions={accountActions.filter(
                  (a) =>
                    !(account.oauth_provider === null ? PASSWORD_HIDDEN : OAUTH_HIDDEN).includes(
                      a.command,
                    ),
                )}
                {registry}
                {context}
                label={m.sidebar_account_menu({ address: account.address })}
                run={(id) => void registry.execute(id, onAccount(account.id))}
                align="start"
              >
                {#snippet trigger({ props })}
                  <button
                    {...props}
                    class="btn btn-ghost icon"
                    type="button"
                    title={m.sidebar_account_menu({ address: account.address })}
                    aria-label={m.sidebar_account_menu({ address: account.address })}
                  >
                    <EllipsisIcon size={16} aria-hidden="true" />
                  </button>
                {/snippet}
              </CommandMenu>
            </div>
            {#if syncing[account.id]}
              {@const progress = syncing[account.id]}
              <div
                class="syncing"
                role="status"
                aria-label={m.sidebar_syncing_label({
                  address: account.address,
                  done: progress?.done ?? 0,
                  total: progress?.total ?? 0,
                })}
                title={m.sidebar_syncing_label({
                  address: account.address,
                  done: progress?.done ?? 0,
                  total: progress?.total ?? 0,
                })}
              >
                <LoaderIcon size={14} class="spin" aria-hidden="true" />
                <span
                  >{m.sidebar_syncing({
                    done: progress?.done ?? 0,
                    total: progress?.total ?? 0,
                  })}</span
                >
              </div>
            {/if}
            {#if reauth[account.id]}
              <div class="reauth" role="status">
                <span>{m.sidebar_reauth_hint()}</span>
                <button
                  class="btn reconnect"
                  type="button"
                  title={m.sidebar_reauth_required({ address: account.address })}
                  onclick={() => void registry.execute("account.reconnect", onAccount(account.id))}
                >
                  <LogInIcon size={14} aria-hidden="true" />
                  {m.sidebar_reconnect()}
                </button>
              </div>
            {/if}
            {#if appPassword[account.id]}
              <div class="reauth" role="status">
                <span>{m.sidebar_app_password_hint()}</span>
                <button
                  class="btn reconnect"
                  type="button"
                  title={m.sidebar_app_password_required({ address: account.address })}
                  onclick={() =>
                    void registry.execute("account.change-password", onAccount(account.id))}
                >
                  <KeyRoundIcon size={14} aria-hidden="true" />
                  {m.sidebar_change_password()}
                </button>
              </div>
            {/if}
            <ul class="folders" aria-label={m.sidebar_folders_of({ address: account.address })}>
              {#each folders[account.id] ?? [] as f (f.id)}
                {@const Icon = icon(f.role)}
                {@const current = !contactsActive && scope.kind === "mailbox" && scope.id === f.id}
                {@const menu = folderMenuActions(f)}
                {@const menuLabel = m.sidebar_folder_menu({ folder: folderLabel(f) })}
                {@const menuContext = menu.length > 0 ? onFolder(account.id, f, false) : context}
                <!-- Clic droit sur le dossier : mêmes entrées que son « ⋯ ». -->
                <CommandContextMenu
                  actions={menu}
                  {registry}
                  context={menuContext}
                  label={menuLabel}
                  run={(id) => void registry.execute(id, onFolder(account.id, f, true))}
                  onOpenChange={(open) => open && drag?.contextMenu()}
                >
                  {#snippet children({ props })}
                    <li
                      {...props}
                      class:selected={current}
                      class:has-menu={menu.length > 0}
                      class:drop-over={drag?.over === f.id}
                      class:dragged={dragged(f)}
                    >
                      <button
                        class="folder"
                        type="button"
                        data-drop-folder={f.id}
                        data-drop-account={account.id}
                        disabled={!f.selectable}
                        aria-current={current ? "true" : undefined}
                        title={serverNameTitle(f)}
                        style:padding-left="calc(var(--space-2) + {Math.min(f.indent, 6) * 12}px)"
                        onpointerdown={(e) => press(e, account.id, f)}
                        onclick={() => {
                          // Clic qui termine un glisser : le dossier n'est pas affiché.
                          if (drag?.suppressClick()) return;
                          onScope({ kind: "mailbox", id: f.id }, account.id);
                        }}
                      >
                        <Icon size={16} aria-hidden="true" />
                        <span class="label">{folderLabel(f)}</span>
                        {#if f.unread > 0}<span class="unread">{f.unread}</span>{/if}
                      </button>
                      {#if menu.length > 0}
                        <CommandMenu
                          actions={menu}
                          {registry}
                          context={menuContext}
                          label={menuLabel}
                          run={(id) => void registry.execute(id, onFolder(account.id, f, true))}
                          align="start"
                        >
                          {#snippet trigger({ props })}
                            <button
                              {...props}
                              class="btn btn-ghost icon folder-menu"
                              type="button"
                              title={menuLabel}
                              aria-label={menuLabel}
                            >
                              <EllipsisIcon size={16} aria-hidden="true" />
                            </button>
                          {/snippet}
                        </CommandMenu>
                      {/if}
                    </li>
                  {/snippet}
                </CommandContextMenu>
              {/each}
            </ul>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}

  <ul class="folders footer" bind:offsetHeight={footerHeight}>
    <li class:selected={contactsActive}>
      <button
        class="folder"
        type="button"
        title={contacts?.tooltip}
        aria-current={contactsActive ? "true" : undefined}
        onclick={() => void registry.execute("contacts.open", context)}
      >
        <ContactIcon size={16} aria-hidden="true" />
        <span class="label">{contacts?.label}</span>
      </button>
    </li>
    <li>
      <button class="folder" type="button" title={m.sidebar_add_account()} onclick={onAdd}>
        <PlusIcon size={16} aria-hidden="true" />
        <span class="label">{m.sidebar_add_account()}</span>
      </button>
    </li>
    <li>
      <button
        class="folder"
        type="button"
        title={settings?.tooltip}
        onclick={() => void registry.execute("settings.open", context)}
      >
        <SettingsIcon size={16} aria-hidden="true" />
        <span class="label">{settings?.label}</span>
      </button>
    </li>
    <li>
      <CommandMenu
        actions={helpMenuActions()}
        {registry}
        {context}
        label={m.sidebar_help()}
        align="start"
      >
        {#snippet trigger({ props })}
          <button {...props} class="folder" type="button" title={m.sidebar_help()}>
            <HelpIcon size={16} aria-hidden="true" />
            <span class="label">{m.sidebar_help()}</span>
          </button>
        {/snippet}
      </CommandMenu>
    </li>
  </ul>
</div>

<style>
  .sidebar {
    container: sidebar / inline-size;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-height: 100%;
    padding: 0 var(--space-2);
  }

  /* Ce qui défile (dossiers, agendas, listes de tâches, rendus aussi par
     d'autres composants) s'arrête au bord du haut et du pied collés quand
     il est amené en vue. */
  .sidebar :global(:is(button, a, input, [tabindex]):not(.top *, .footer *)) {
    scroll-margin-top: var(--sidebar-top);
    scroll-margin-bottom: var(--sidebar-footer);
  }

  /* Collé en haut du panneau qui défile ; déborde sur la marge latérale
     pour que rien ne transparaisse sur les côtés. */
  .top {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0 calc(-1 * var(--space-2));
    padding: var(--space-3) var(--space-2) 0;
    background: var(--color-surface);
  }

  .switch {
    display: flex;
    margin: 0 var(--space-2);
  }

  /* Trois vues côte à côte : l'icône au-dessus d'un libellé court, pour
     que « Courrier », « Agenda », « Tâches » (et leurs équivalents
     anglais) se lisent en entier à la largeur par défaut du panneau. */
  .switch-button {
    flex: 1 1 0;
    flex-direction: column;
    justify-content: center;
    gap: 0;
    min-width: 0;
    padding: var(--space-1);
    border-radius: 0;
    font-size: var(--font-size-xs);
    line-height: 1.2;
  }

  /* L'icône garde sa taille quand le libellé, en gras une fois choisi,
     remplit le bouton. */
  .switch-button :global(svg) {
    flex: none;
  }

  .switch-button + .switch-button {
    margin-left: calc(-1 * var(--border-width));
  }

  .switch-button:first-child {
    border-radius: var(--radius) 0 0 var(--radius);
  }

  .switch-button:last-child {
    border-radius: 0 var(--radius) var(--radius) 0;
  }

  .switch-button.pressed {
    background: var(--color-selected);
    font-weight: var(--font-weight-bold);
  }

  /* Panneau rétréci : les trois vues s'empilent, une par ligne, icône et
     libellé côte à côte comme les dossiers, pour rester lisibles. */
  @container sidebar (width < 210px) {
    .switch {
      flex-direction: column;
    }

    .switch-button {
      flex: none;
      flex-direction: row;
      justify-content: flex-start;
      gap: var(--space-2);
      padding: var(--space-1) var(--space-2);
      font-size: inherit;
      line-height: inherit;
    }

    .switch-button + .switch-button {
      margin-left: 0;
      margin-top: calc(-1 * var(--border-width));
    }

    .switch-button:first-child {
      border-radius: var(--radius) var(--radius) 0 0;
    }

    .switch-button:last-child {
      border-radius: 0 0 var(--radius) var(--radius);
    }
  }

  .write {
    justify-content: center;
    margin: 0 var(--space-2) var(--space-2);
  }

  /* En bas du panneau, toujours visible. */
  .footer {
    position: sticky;
    bottom: 0;
    margin-top: auto;
    padding: var(--space-2) 0;
    border-top: var(--border-width) solid var(--color-border);
    background: var(--color-surface);
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0 var(--space-2);
  }

  .help {
    justify-content: center;
    min-width: var(--space-8);
    min-height: var(--space-8);
    padding: 0;
    border-radius: 50%;
    font-weight: var(--font-weight-bold);
  }

  .brand {
    font-weight: var(--font-weight-bold);
  }

  .icon {
    padding: var(--space-1);
    min-height: 0;
  }

  .empty {
    padding: 0 var(--space-2);
    color: var(--color-text-muted);
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .account {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2);
    margin-top: var(--space-2);
  }

  .labels {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }

  .name,
  .address {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Noms de dossiers jamais tronqués : ils passent à la ligne. */
  .label {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .name {
    font-weight: var(--font-weight-medium);
  }

  .address {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .syncing {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0 var(--space-2) var(--space-1);
    padding: 0 var(--space-2);
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  .syncing :global(.spin) {
    animation: sidebar-spin 1s linear infinite;
  }

  @keyframes sidebar-spin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .syncing :global(.spin) {
      animation: none;
    }
  }

  .reauth {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin: 0 var(--space-2) var(--space-2);
    padding: var(--space-2);
    border-radius: var(--radius);
    background: var(--color-warning-bg);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
  }

  .reconnect {
    padding: var(--space-1) var(--space-2);
    font-size: var(--font-size-sm);
    gap: var(--space-1);
  }

  .offline {
    color: var(--color-warning);
  }

  .folders li {
    border-radius: var(--radius);
  }

  /* Dossier avec un menu : son « ⋯ » à droite du nom. */
  .folders li.has-menu {
    display: flex;
    align-items: center;
  }

  /* Menu visible au survol, au clavier, sur le dossier affiché et tant
   * qu'il est ouvert ; sa place est toujours réservée. */
  .folder-menu {
    flex: none;
    margin-right: var(--space-1);
    opacity: 0;
  }

  .folders li:hover .folder-menu,
  .folders li:focus-within .folder-menu,
  .folders li.selected .folder-menu,
  .folder-menu[aria-expanded="true"] {
    opacity: 1;
  }

  .folders li:hover {
    background: var(--color-hover);
  }

  .folders li.selected {
    background: var(--color-selected);
  }

  /* Dossier (ou premier niveau d'un compte) où ce qui est glissé sera
     déposé. */
  .folders li.drop-over,
  .account.drop-over {
    background: var(--color-selected);
    outline: var(--border-width) solid var(--color-accent);
  }

  .folders li.dragged {
    opacity: 0.5;
  }

  .folder {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-width: 0;
    padding: var(--space-1) var(--space-2);
    border: none;
    background: transparent;
    color: inherit;
    text-align: left;
    cursor: pointer;
  }

  /* Dossier non sélectionnable : le clic droit atteint sa ligne (un
   * bouton désactivé ne reçoit aucun événement de la souris). */
  .folder:disabled {
    color: var(--color-text-muted);
    cursor: default;
    pointer-events: none;
  }

  .label {
    flex: 1;
  }

  .unread {
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-bold);
  }
</style>

// État de la lecture (runes Svelte 5) : portée affichée (dossier ou boîte
// unifiée), conversations paginées, sélection, conversation ouverte. Les
// listes sont paginées côté Rust (ADR-001) ; aucune décision de sécurité
// ici.

import type {
  CorrespondentDto,
  ActionDto,
  Api,
  ConversationCursorDto,
  ConversationDto,
  ConversationMessage,
  FolderDto,
  ScopeDto,
  SyncEventDto,
} from "./ipc/api";
import { errorText, failureText, withDetail } from "./errors";
import { m } from "./paraglide/messages.js";
import { tick } from "svelte";

/**
 * Repères de mesure (test end-to-end de performance) : `norelly:list-shown`
 * quand une liste vient d'être affichée, `norelly:first-list` la première
 * fois (démarrage).
 */
async function markListShown(): Promise<void> {
  await tick();
  if (performance.getEntriesByName("norelly:first-list").length === 0) {
    performance.mark("norelly:first-list");
  }
  performance.mark("norelly:list-shown");
}

/** Fenêtre d'annulation d'une action (UNDO_WINDOW_SECS côté Rust). */
export const UNDO_WINDOW_MS = 5000;

/** Taille d'une page demandée au Rust. */
export const PAGE_SIZE = 100;

export const UNIFIED_INBOX: ScopeDto = { kind: "unified", role: "inbox" };

export type MailApi = Pick<
  Api,
  | "listFolders"
  | "listConversations"
  | "conversationMessages"
  | "syncAccount"
  | "performAction"
  | "markOpenedSeen"
  | "undoActions"
  | "reconnectAccount"
>;

/** Information affichée après une action (annulable ou non). */
export interface Notice {
  text: string;
  undoable: boolean;
}

/** Conversations visées et portée de la liste, relevées au moment d'un
 * choix pour une action faite plus tard (après une création de dossier). */
export interface FrozenTargets {
  targets: ConversationDto[];
  scope: ScopeDto;
}

/** Actions qui retirent la conversation de la portée affichée. */
function removesFromScope(action: ActionDto): boolean {
  return action.kind === "move" || action.kind === "delete" || action.kind === "archive";
}

/** Copie d'un dictionnaire sans une clé. */
function without<T>(record: Record<number, T>, key: number): Record<number, T> {
  return Object.fromEntries(Object.entries(record).filter(([k]) => Number(k) !== key));
}

function sameScope(a: ScopeDto, b: ScopeDto): boolean {
  return a.kind === "mailbox" && b.kind === "mailbox"
    ? a.id === b.id
    : a.kind === "unified" && b.kind === "unified" && a.role === b.role;
}

/** Délai du marquage comme lu à l'ouverture (millisecondes), lu dans les
 * réglages à chaque ouverture et relu à l'échéance ; `null` : réglages pas
 * encore chargés, ou « jamais » choisi : rien n'est marqué dans les deux
 * cas. */
export type MarkSeenDelay = () => number | null;

/** Visibilité de la fenêtre : le délai du marquage comme lu ne court que
 * pendant qu'elle est vue, c'est-à-dire visible et au premier plan. */
export interface WindowVisibility {
  isVisible(): boolean;
  /** Prévient à chaque changement ; renvoie de quoi cesser l'écoute. */
  onChange(listener: () => void): () => void;
}

/** Visibilité du document (fenêtre réduite ou masquée : cachée). */
export const documentVisibility: WindowVisibility = {
  isVisible: () => document.visibilityState !== "hidden",
  onChange: (listener) => {
    document.addEventListener("visibilitychange", listener);
    return () => document.removeEventListener("visibilitychange", listener);
  },
};

/** Focus de la fenêtre native de l'application (fenêtre Tauri). */
export interface WindowFocus {
  isFocused(): Promise<boolean>;
  /** Abonnement aux changements de focus ; renvoie le retrait. */
  onFocusChanged(listener: (focused: boolean) => void): Promise<() => void>;
}

/**
 * Fenêtre vue : ni réduite ni masquée, et avec le focus de la fenêtre
 * native. Une fenêtre passée derrière une autre application perd le focus ;
 * recouverte en le gardant, elle n'est pas détectable et compte comme vue.
 * Le focus natif ne change pas quand l'utilisateur clique dans le corps
 * d'un message (cadre), au contraire des événements `focus`/`blur` du
 * document. Tant que le focus initial n'est pas connu, ou s'il est
 * inaccessible (hors de l'application), la fenêtre compte comme ayant le
 * focus. L'écoute du focus dure autant que l'application.
 */
export function windowPresence(focus: WindowFocus): WindowVisibility {
  // Simple liste, sans réactivité : rien ne s'affiche à partir d'elle.
  let listeners: (() => void)[] = [];
  let focused = true;
  let changed = false;
  const set = (value: boolean): void => {
    if (value === focused) return;
    focused = value;
    for (const listener of listeners) listener();
  };
  focus
    .onFocusChanged((value) => {
      changed = true;
      set(value);
    })
    .catch(() => undefined);
  focus.isFocused().then(
    // Un changement déjà reçu est plus récent que cette lecture.
    (value) => {
      if (!changed) set(value);
    },
    () => undefined,
  );
  return {
    isVisible: () => documentVisibility.isVisible() && focused,
    onChange: (listener) => {
      listeners = [...listeners, listener];
      const stopVisibility = documentVisibility.onChange(listener);
      return () => {
        listeners = listeners.filter((l) => l !== listener);
        stopVisibility();
      };
    },
  };
}

export class MailState {
  readonly #api: MailApi;
  readonly #markSeenDelay: MarkSeenDelay;
  readonly #visibility: WindowVisibility;
  /** Dossiers par compte. */
  folders = $state<Record<number, FolderDto[]>>({});
  /** Comptes hors ligne (raison). */
  offline = $state<Record<number, string>>({});
  /** Comptes dont Google refuse le mot de passe d'application. */
  appPassword = $state<Record<number, true>>({});
  /** Comptes en cours de synchronisation complète : dossiers traités sur
   *  le total. */
  syncing = $state<Record<number, { done: number; total: number }>>({});
  /** Comptes OAuth dont le jeton ne peut plus être rafraîchi. */
  reauth = $state<Record<number, true>>({});
  scope = $state<ScopeDto>(UNIFIED_INBOX);
  conversations = $state<ConversationDto[]>([]);
  #next: ConversationCursorDto | null = null;
  #loading: Promise<void> | null = null;
  #generation = 0;
  hasMore = $state(false);
  error = $state<string | null>(null);
  selectedIndex = $state(-1);
  /** Conversation ouverte (vue de lecture), `null` : liste seule. */
  opened = $state<ConversationDto | null>(null);
  /** Portée propre de la conversation ouverte (résultat de recherche) ;
   * `null` : la portée affichée. */
  #openedScope: ScopeDto | null = null;
  messages = $state<ConversationMessage[]>([]);
  /** Conversations cochées (sélection multiple, « x »). */
  marked = $state<number[]>([]);
  /** Opérations de la dernière action, annulables tant qu'elles n'ont
   * pas été rejouées sur le serveur. */
  lastAction = $state<number[] | null>(null);
  #actionGeneration = 0;
  /** Annule le marquage comme lu en attente de la conversation ouverte
   * (minuterie et écoute de la visibilité). */
  #autoSeen: (() => void) | null = null;
  /** Ouverture courante : un chargement de messages d'une ouverture
   * précédente ne programme rien. */
  #openGeneration = 0;
  /** Marquage automatique en cours d'envoi : une action de l'utilisateur
   * l'attend, pour être enregistrée après lui et l'emporter. */
  #autoSeenInFlight: Promise<void> | null = null;
  notice = $state<Notice | null>(null);

  readonly selected = $derived(this.conversations[this.selectedIndex] ?? null);

  constructor(
    api: MailApi,
    markSeenDelay: MarkSeenDelay,
    visibility: WindowVisibility = documentVisibility,
  ) {
    this.#api = api;
    this.#markSeenDelay = markSeenDelay;
    this.#visibility = visibility;
  }

  /** Dernière relecture demandée, par compte : une réponse plus ancienne,
   *  arrivée après, est ignorée (relectures rapprochées pendant la
   *  synchronisation). */
  #folderReads: Record<number, number> = {};

  async loadFolders(account: number): Promise<void> {
    const read = (this.#folderReads[account] ?? 0) + 1;
    this.#folderReads[account] = read;
    try {
      const folders = await this.#api.listFolders(account);
      if (this.#folderReads[account] !== read) return;
      const before = this.folders[account] ?? [];
      this.folders[account] = folders;
      this.onFolders?.(account);
      // Dossier affiché disparu (renommé, déplacé ou supprimé, ici ou
      // ailleurs) : retour à la boîte de réception du compte.
      const scope = this.scope;
      if (
        scope.kind === "mailbox" &&
        before.some((f) => f.id === scope.id) &&
        !folders.some((f) => f.id === scope.id)
      ) {
        const inbox = folders.find((f) => f.role === "inbox");
        await this.show(inbox ? { kind: "mailbox", id: inbox.id } : UNIFIED_INBOX);
      }
    } catch (e) {
      this.error = errorText(e);
    }
  }

  forgetAccount(account: number): void {
    this.folders = without(this.folders, account);
    this.offline = without(this.offline, account);
    this.appPassword = without(this.appPassword, account);
    this.syncing = without(this.syncing, account);
    this.#folderReads = without(this.#folderReads, account);
    this.conversations = this.conversations.filter((c) => c.account !== account);
    if (this.opened?.account === account) this.back();
  }

  /** Affiche une portée : première page, sélection remise à zéro. */
  async show(scope: ScopeDto): Promise<void> {
    this.scope = scope;
    this.marked = [];
    this.#closeOpened();
    this.selectedIndex = -1;
    await this.reload();
    await markListShown();
  }

  /**
   * Recharge la liste depuis le début, au moins jusqu'à la longueur déjà
   * affichée ; la sélection suit la conversation sélectionnée.
   */
  async reload(): Promise<void> {
    const generation = ++this.#generation;
    const keep = this.selected?.id ?? null;
    const keepIndex = this.selectedIndex;
    const wanted = Math.max(this.conversations.length, PAGE_SIZE);
    const items: ConversationDto[] = [];
    let cursor: ConversationCursorDto | null = null;
    try {
      do {
        const page = await this.#api.listConversations(this.scope, cursor, PAGE_SIZE);
        if (generation !== this.#generation) return;
        items.push(...page.items);
        cursor = page.next;
      } while (cursor !== null && items.length < wanted);
      this.conversations = items;
      this.#next = cursor;
      this.hasMore = cursor !== null;
      this.error = null;
      const index = keep === null ? -1 : items.findIndex((c) => c.id === keep);
      // Conversation partie (archivée, supprimée…) : la suivante prend sa
      // place.
      const fallback = Math.min(Math.max(keepIndex, 0), items.length - 1);
      this.selectedIndex = index >= 0 ? index : fallback;
      const present: Record<number, true> = {};
      for (const c of items) present[c.id] = true;
      this.marked = this.marked.filter((id) => present[id]);
      if (this.opened !== null) {
        const fresh = items.find((c) => c.id === this.opened?.id);
        if (fresh !== undefined) {
          this.opened = fresh;
          await this.#loadMessages(fresh.id);
        } else if (this.#openedScope === null) {
          // Partie de la portée affichée (supprimée ou déplacée par un
          // autre client) : refermée, comme après une action locale.
          this.back();
        } else {
          // Ouverte depuis la recherche, hors de la liste affichée :
          // refermée seulement si elle n'a plus aucun message.
          await this.#loadMessages(this.opened.id);
          if (this.opened !== null && this.messages.length === 0) this.back();
        }
      }
    } catch (e) {
      if (generation === this.#generation) this.error = errorText(e);
    }
  }

  /** Page suivante (défilement). */
  loadMore(): Promise<void> {
    if (this.#next === null) return Promise.resolve();
    this.#loading ??= (async () => {
      const generation = this.#generation;
      try {
        const page = await this.#api.listConversations(this.scope, this.#next, PAGE_SIZE);
        if (generation !== this.#generation) return;
        const known: Record<number, true> = {};
        for (const c of this.conversations) known[c.id] = true;
        this.conversations = [...this.conversations, ...page.items.filter((c) => !known[c.id])];
        this.#next = page.next;
        this.hasMore = page.next !== null;
      } catch (e) {
        this.error = errorText(e);
      } finally {
        this.#loading = null;
      }
    })();
    return this.#loading;
  }

  select(index: number): void {
    if (index < 0 || index >= this.conversations.length) return;
    this.selectedIndex = index;
    if (index >= this.conversations.length - 10) void this.loadMore();
  }

  /** Conversation suivante (j) ; ouverte si la lecture est affichée. */
  async next(): Promise<void> {
    const target = Math.min(this.selectedIndex + 1, this.conversations.length - 1);
    if (target === this.selectedIndex || target < 0) return;
    this.select(target);
    if (this.opened !== null) await this.open();
  }

  /** Conversation précédente (k). */
  async previous(): Promise<void> {
    const target = Math.max(this.selectedIndex - 1, 0);
    if (target === this.selectedIndex || this.conversations.length === 0) return;
    this.select(target);
    if (this.opened !== null) await this.open();
  }

  /** Ouvre la conversation sélectionnée. */
  async open(): Promise<void> {
    const conversation = this.selected;
    if (conversation === null) return;
    await this.#openWith(conversation, null);
  }

  /**
   * Affiche une conversation et charge ses messages. Ceux qui s'affichent
   * non lus seront marqués comme lus si la conversation est encore
   * ouverte au bout du délai des réglages ; un message arrivé entre-temps
   * n'a pas été vu et n'est pas compté (Rust choisit les messages visés).
   * Le délai ne court que fenêtre vue (visible et avec le focus) : suspendu
   * quand elle est cachée ou perd le focus, il reprend à son retour avec le
   * temps restant (le temps déjà passé à l'écran compte comme vu).
   */
  async #openWith(conversation: ConversationDto, scope: ScopeDto | null): Promise<void> {
    this.#cancelAutoSeen();
    const generation = ++this.#openGeneration;
    this.opened = conversation;
    this.#openedScope = scope;
    this.messages = [];
    await this.#loadMessages(conversation.id);
    if (generation !== this.#openGeneration) return;
    const shown = this.messages.filter((x) => x.unread).map((x) => x.id);
    const delay = this.#markSeenDelay();
    if (shown.length === 0 || delay === null) return;
    // Repère de l'ouverture : un exemplaire arrivé ensuite, même avec le
    // Message-ID d'un message affiché, n'a pas été vu.
    const knownUntil = this.messages.reduce((max, x) => Math.max(max, x.newest_copy), 0);
    this.#autoSeen = this.#whileVisible(delay, () => {
      this.#autoSeen = null;
      // « Jamais » choisi pendant le délai : rien n'est marqué.
      if (this.#markSeenDelay() === null) return;
      this.#autoSeenInFlight = this.#markOpenedSeen(conversation, shown, knownUntil);
    });
  }

  /** Appelle `fire` quand la fenêtre a été visible pendant `delay` ms au
   * total ; renvoie l'annulation. L'écoute de la visibilité cesse à
   * l'appel de `fire` comme à l'annulation. */
  #whileVisible(delay: number, fire: () => void): () => void {
    let remaining = delay;
    let startedAt = 0;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const pause = (): void => {
      if (timer === null) return;
      clearTimeout(timer);
      timer = null;
      remaining = Math.max(0, remaining - (performance.now() - startedAt));
    };
    const resume = (): void => {
      if (timer !== null) return;
      startedAt = performance.now();
      timer = setTimeout(() => {
        timer = null;
        stopListening();
        fire();
      }, remaining);
    };
    const stopListening = this.#visibility.onChange(() => {
      if (this.#visibility.isVisible()) resume();
      else pause();
    });
    if (this.#visibility.isVisible()) resume();
    let cancelled = false;
    return () => {
      if (cancelled) return;
      cancelled = true;
      pause();
      stopListening();
    };
  }

  #cancelAutoSeen(): void {
    this.#openGeneration++;
    this.#autoSeen?.();
    this.#autoSeen = null;
  }

  /** Marquage automatique : ni message de confirmation ni annulation,
   * qui restent ceux de la dernière action de l'utilisateur. La promesse
   * rendue ne couvre que l'enregistrement du marquage : le rafraîchissement
   * qui suit n'est pas attendu par une action de l'utilisateur. */
  async #markOpenedSeen(
    conversation: ConversationDto,
    shown: number[],
    knownUntil: number,
  ): Promise<void> {
    try {
      await this.#api.markOpenedSeen(conversation.id, shown, knownUntil);
    } catch (e) {
      this.notice = { text: errorText(e), undoable: false };
      return;
    } finally {
      this.#autoSeenInFlight = null;
    }
    void this.#refreshAfterAutoSeen(conversation.account);
  }

  async #refreshAfterAutoSeen(account: number): Promise<void> {
    try {
      await this.refreshAfterAction([account]);
    } catch (e) {
      this.notice = { text: errorText(e), undoable: false };
    }
  }

  #closeOpened(): void {
    this.#cancelAutoSeen();
    this.opened = null;
    this.#openedScope = null;
    this.messages = [];
  }

  async #loadMessages(id: number): Promise<void> {
    try {
      const messages = await this.#api.conversationMessages(id);
      if (this.opened?.id === id) this.messages = messages;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /**
   * Désigne une ligne à la souris (bouton de ligne, clic droit) : elle
   * devient la sélection ; si des conversations sont cochées et qu'elle
   * n'en fait pas partie, l'action ne vise qu'elle.
   */
  pointAt(index: number): void {
    const c = this.conversations[index];
    if (c === undefined) return;
    this.select(index);
    if (this.marked.length > 0 && !this.marked.includes(c.id)) this.marked = [];
  }

  /** Coche ou décoche la conversation sélectionnée. */
  toggleMark(): void {
    this.toggleMarkAt(this.selectedIndex);
  }

  /** Coche ou décoche une ligne (case à cocher), sans changer la
   * sélection. */
  toggleMarkAt(index: number): void {
    const id = this.conversations[index]?.id;
    if (id === undefined) return;
    this.marked = this.marked.includes(id)
      ? this.marked.filter((x) => x !== id)
      : [...this.marked, id];
  }

  /** Décoche tout. */
  clearMarks(): void {
    this.marked = [];
  }

  /** Rappel après chaque action (rafraîchir une recherche affichée). */
  onActed: (() => void) | null = null;
  /** Appelé après chaque relecture des dossiers d'un compte (action,
   * synchronisation) : les étiquettes du compte sont relues aussi. */
  onFolders: ((account: number) => void) | null = null;

  /** Ouvre une conversation trouvée par la recherche ; `scope` : dossier
   * du message trouvé, où s'appliquent les actions. */
  async openConversation(conversation: ConversationDto, scope: ScopeDto): Promise<void> {
    this.marked = [];
    await this.#openWith(conversation, scope);
  }

  /** Dernier expéditeur de la conversation visée par le menu d'une ligne
   * (même source que [`targets`]) ; aucun si des conversations sont
   * cochées. */
  targetSender(): CorrespondentDto | null {
    if (this.marked.length > 0) return null;
    return (this.opened ?? this.selected)?.senders[0] ?? null;
  }

  /** Portée dans laquelle agir sur la conversation ouverte : celle du
   * résultat de recherche d'où elle vient, sinon celle affichée ; `null`
   * sans conversation ouverte. */
  openedScope(): ScopeDto | null {
    return this.opened === null ? null : (this.#openedScope ?? this.scope);
  }

  /** Conversations visées : cochées, sinon ouverte, sinon sélectionnée. */
  targets(): ConversationDto[] {
    if (this.marked.length > 0) {
      return this.conversations.filter((c) => this.marked.includes(c.id));
    }
    const one = this.opened ?? this.selected;
    return one === null ? [] : [one];
  }

  /** Conversations visées et portée, relevées pour une action différée. */
  captureTargets(): FrozenTargets {
    return { targets: this.targets(), scope: this.#targetScope() };
  }

  /** Applique une action aux conversations relevées par `captureTargets`,
   * quelles que soient la sélection et les cases cochées depuis. */
  async actOn(frozen: FrozenTargets, action: ActionDto, done: string): Promise<void> {
    await this.#perform(action, done, frozen.targets, frozen.scope, true);
  }

  /** Portée des conversations visées : celle de la conversation ouverte
   * (résultat de recherche), sinon la liste affichée. */
  #targetScope(): ScopeDto {
    return this.marked.length === 0 ? (this.#openedScope ?? this.scope) : this.scope;
  }

  /**
   * Applique une action aux conversations visées, ou aux conversations
   * `ids` de la liste affichée (glisser-déposer) ; avec `from`, les
   * conversations `ids` du compte et de la portée de `from`, affichées ou
   * non (résultat de recherche, message ouvert). `done` : texte affiché
   * en cas de succès. L'effet local est immédiat ; l'envoi au serveur
   * attend la fenêtre d'annulation.
   */
  async act(
    action: ActionDto,
    done: string,
    ids?: number[],
    from?: { account: number; scope: ScopeDto },
  ): Promise<void> {
    if (ids === undefined) {
      await this.#perform(action, done, this.targets(), this.#targetScope(), true);
    } else if (from === undefined) {
      const targets = this.conversations.filter((c) => ids.includes(c.id));
      await this.#perform(action, done, targets, this.scope, true);
    } else {
      const targets = ids.map((id) => ({ id, account: from.account }));
      // Les cochées ne sont pas visées par un glisser venu d'ailleurs.
      await this.#perform(action, done, targets, from.scope, false);
    }
  }

  async #perform(
    action: ActionDto,
    done: string,
    targets: Pick<ConversationDto, "id" | "account">[],
    scope: ScopeDto,
    clearMarks: boolean,
  ): Promise<void> {
    if (targets.length === 0) return;
    if (targets.some((t) => t.id === this.opened?.id)) this.#cancelAutoSeen();
    await this.#autoSeenInFlight;
    try {
      const result = await this.#api.performAction(
        targets.map((c) => c.id),
        scope,
        action,
      );
      if (clearMarks) this.marked = [];
      if (result.ops.length === 0) {
        this.notice = { text: m.action_nothing(), undoable: false };
      } else {
        this.lastAction = result.ops;
        this.notice = { text: done, undoable: true };
        // Fin de la fenêtre d'annulation : « annuler » n'est plus proposé
        // (le Rust refuserait de toute façon une opération déjà réservée).
        const generation = ++this.#actionGeneration;
        setTimeout(() => {
          if (this.#actionGeneration === generation) this.lastAction = null;
        }, UNDO_WINDOW_MS);
      }
      const opened = this.opened;
      if (removesFromScope(action) && opened !== null && targets.some((t) => t.id === opened.id)) {
        this.back();
      }
      await this.refreshAfterAction(targets.map((t) => t.account));
    } catch (e) {
      this.notice = { text: errorText(e), undoable: false };
    }
  }

  /** Annule la dernière action, si elle n'a pas encore été rejouée. */
  async undo(): Promise<void> {
    const ops = this.lastAction;
    if (ops === null) return;
    this.lastAction = null;
    try {
      const undone = await this.#api.undoActions(ops);
      this.notice = {
        text: undone > 0 ? m.action_undone() : m.action_too_late(),
        undoable: false,
      };
      await this.refreshAfterAction(Object.keys(this.folders).map(Number));
    } catch (e) {
      this.notice = { text: errorText(e), undoable: false };
    }
  }

  async refreshAfterAction(accounts: number[]): Promise<void> {
    const unique = accounts.filter((a, i) => accounts.indexOf(a) === i);
    await Promise.all(unique.map((a) => this.loadFolders(a)));
    await this.reload();
    this.onActed?.();
  }

  /** Retour à la liste. */
  back(): void {
    this.#closeOpened();
  }

  /** Événement de synchronisation : rafraîchit ce qui est concerné. */
  async onSyncEvent(event: SyncEventDto): Promise<void> {
    switch (event.kind) {
      case "folders_changed":
        await this.loadFolders(event.account);
        await this.reload();
        break;
      case "folder_changed": {
        await this.loadFolders(event.account);
        const concerned =
          this.scope.kind === "unified" ||
          sameScope(this.scope, { kind: "mailbox", id: event.mailbox });
        if (concerned) await this.reload();
        break;
      }
      case "online":
        this.offline = without(this.offline, event.account);
        this.reauth = without(this.reauth, event.account);
        this.appPassword = without(this.appPassword, event.account);
        break;
      case "sync_progress":
        if (event.done < event.total) {
          this.syncing[event.account] = { done: event.done, total: event.total };
        } else {
          this.syncing = without(this.syncing, event.account);
        }
        break;
      case "offline":
        this.syncing = without(this.syncing, event.account);
        this.offline[event.account] = withDetail(failureText(event.failure), event.detail);
        if (event.failure === "reauth_required") this.reauth[event.account] = true;
        if (event.failure === "google_app_password") this.appPassword[event.account] = true;
        break;
    }
  }

  /** Mot de passe du compte changé : la synchronisation repart. */
  passwordChanged(account: number): void {
    this.offline = without(this.offline, account);
    this.appPassword = without(this.appPassword, account);
    this.notice = { text: m.notice_password_changed(), undoable: false };
  }

  /** Serveurs du compte changés : la synchronisation repart sur les
   * nouveaux. */
  serversChanged(account: number): void {
    this.offline = without(this.offline, account);
    this.notice = { text: m.notice_servers_changed(), undoable: false };
  }

  /** Reconnexion chez le fournisseur OAuth du compte (navigateur). */
  async reconnect(account: number): Promise<void> {
    try {
      const result = await this.#api.reconnectAccount(account);
      if (result.kind === "added") {
        this.reauth = without(this.reauth, account);
        this.notice = { text: m.notice_reconnected(), undoable: false };
      } else if (result.kind === "failed") {
        this.notice = {
          text: withDetail(failureText(result.failure), result.detail),
          undoable: false,
        };
      }
    } catch (e) {
      this.notice = { text: errorText(e), undoable: false };
    }
  }
}

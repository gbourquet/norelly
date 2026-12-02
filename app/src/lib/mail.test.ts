import { describe, expect, it, vi } from "vitest";
import type {
  FolderDto,
  ActionDto,
  ConversationDto,
  ConversationMessage,
  ScopeDto,
} from "./ipc/api";
import {
  MailState,
  PAGE_SIZE,
  UNDO_WINDOW_MS,
  UNIFIED_INBOX,
  documentVisibility,
  windowPresence,
  type MailApi,
} from "./mail.svelte";
import { IpcFailure } from "./errors";

/** Sans marquage comme lu à l'ouverture (réglages non chargés). */
const noAutoSeen = (): null => null;

function conversation(id: number, account = 1): ConversationDto {
  return {
    id,
    account,
    mailbox: 10,
    date: 1_700_000_000 - id,
    subject: `Sujet ${id}`,
    senders: [
      {
        name: "Alice",
        address: "alice@example.com",
        contact: null,
        show_address: false,
        auth: "unknown" as const,
        contact_badge: false,
      },
    ],
    messages: 1,
    unread: 0,
    flagged: false,
    has_attachments: false,
    labels: [],
  };
}

function fakeApi(total: number, unread: number[] = []): MailApi & { calls: ScopeDto[] } {
  let all = Array.from({ length: total }, (_, i) => ({
    ...conversation(i + 1),
    unread: unread.includes(i + 1) ? 1 : 0,
  }));
  const calls: ScopeDto[] = [];
  let removed: ConversationDto[] = [];
  return {
    calls,
    reconnectAccount: vi.fn(async () => ({ kind: "already_exists" as const })),
    performAction: vi.fn(async (ids: number[], _scope: ScopeDto, action: ActionDto) => {
      if (action.kind === "move" || action.kind === "delete" || action.kind === "archive") {
        removed = all.filter((c) => ids.includes(c.id));
        all = all.filter((c) => !ids.includes(c.id));
      }
      return { ops: ids.map((id) => id + 1000), messages: ids.length };
    }),
    undoActions: vi.fn(async (ops: number[]) => {
      all = [...all, ...removed].sort((a, b) => a.id - b.id);
      removed = [];
      return ops.length;
    }),
    markOpenedSeen: vi.fn(async (_conversation: number, shown: number[]) => ({
      ops: shown.map((id) => id + 2000),
      messages: shown.length,
    })),
    listFolders: vi.fn(async () => []),
    syncAccount: vi.fn(async () => undefined),
    conversationMessages: vi.fn(async (id: number) => [
      {
        id: id * 10,
        account: 1,
        mailbox: 10,
        date: 0,
        from: null,
        to: [],
        cc: [],
        subject: `Sujet ${id}`,
        unread: unread.includes(id),
        flagged: false,
        has_attachments: false,
        labels: [],
        newest_copy: id * 10,
      },
    ]),
    listConversations: vi.fn(async (scope, cursor, limit) => {
      calls.push(scope);
      const start = cursor === null ? 0 : all.findIndex((c) => c.id === cursor.id) + 1;
      const items = all.slice(start, start + limit);
      const last = items.at(-1);
      const next =
        start + limit < all.length && last !== undefined ? { date: last.date, id: last.id } : null;
      return { items, next };
    }),
  };
}

describe("état de la lecture", () => {
  it("affiche la boîte unifiée, pagine et navigue avec j/k", async () => {
    const api = fakeApi(PAGE_SIZE + 30);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    expect(api.calls[0]).toEqual(UNIFIED_INBOX);
    expect(mail.conversations).toHaveLength(PAGE_SIZE);
    expect(mail.hasMore).toBe(true);
    expect(mail.selectedIndex).toBe(0);

    await mail.next();
    expect(mail.selected?.id).toBe(2);
    await mail.previous();
    await mail.previous();
    expect(mail.selected?.id).toBe(1);

    // Approche de la fin : page suivante chargée.
    mail.select(PAGE_SIZE - 5);
    await mail.loadMore();
    expect(mail.conversations).toHaveLength(PAGE_SIZE + 30);
    expect(mail.hasMore).toBe(false);
  });

  it("ouvre, suit la navigation et revient à la liste", async () => {
    const mail = new MailState(fakeApi(5), noAutoSeen);
    await mail.show({ kind: "mailbox", id: 10 });
    await mail.open();
    expect(mail.opened?.id).toBe(1);
    expect(mail.messages.map((m) => m.id)).toEqual([10]);
    await mail.next();
    expect(mail.opened?.id).toBe(2);
    expect(mail.messages.map((m) => m.id)).toEqual([20]);
    mail.back();
    expect(mail.opened).toBeNull();
    expect(mail.selected?.id).toBe(2);
  });

  it("referme la conversation ouverte supprimée côté serveur, comme une suppression locale", async () => {
    const api = fakeApi(5);
    const mail = new MailState(api, noAutoSeen);
    await mail.show({ kind: "mailbox", id: 10 });
    mail.select(1);
    await mail.open();
    expect(mail.opened?.id).toBe(2);
    // Un autre client a supprimé la conversation : la synchronisation la
    // retire et signale le dossier changé.
    const list = api.listConversations;
    api.listConversations = vi.fn(async (scope, cursor, limit) => {
      const page = await list(scope, cursor, limit);
      return { ...page, items: page.items.filter((c) => c.id !== 2) };
    });
    await mail.onSyncEvent({ kind: "folder_changed", account: 1, mailbox: 10 });
    expect(mail.opened).toBeNull();
    expect(mail.messages).toEqual([]);
    expect(mail.selected?.id).toBe(3);
  });

  it("rafraîchit selon les événements de synchronisation", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show({ kind: "mailbox", id: 10 });
    mail.select(2);
    await mail.onSyncEvent({ kind: "folder_changed", account: 1, mailbox: 99 });
    expect(api.calls).toHaveLength(1);
    await mail.onSyncEvent({ kind: "folder_changed", account: 1, mailbox: 10 });
    expect(api.calls).toHaveLength(2);
    expect(mail.selected?.id).toBe(3);
    await mail.onSyncEvent({ kind: "offline", account: 1, failure: "network", detail: null });
    expect(mail.offline[1]).toBe("serveur injoignable");
    await mail.onSyncEvent({
      kind: "offline",
      account: 1,
      failure: "authentication",
      detail: "NO [AUTHENTICATIONFAILED]",
    });
    expect(mail.offline[1]).toBe("identifiants refusés (« NO [AUTHENTICATIONFAILED] »)");
    await mail.onSyncEvent({ kind: "online", account: 1 });
    expect(mail.offline[1]).toBeUndefined();
  });

  it("dossiers relus pendant la synchronisation : une réponse périmée n'écrase pas la dernière", async () => {
    const api = fakeApi(3);
    const folder = (unread: number) =>
      ({ id: 10, account: 1, name: "INBOX", role: "inbox", unread }) as unknown as FolderDto;
    let releaseFirst: (v: FolderDto[]) => void = () => undefined;
    api.listFolders = vi
      .fn()
      .mockImplementationOnce(() => new Promise<FolderDto[]>((r) => (releaseFirst = r)))
      .mockImplementationOnce(async () => [folder(5)]);
    const mail = new MailState(api, noAutoSeen);
    const first = mail.loadFolders(1);
    await mail.loadFolders(1);
    releaseFirst([folder(1)]);
    await first;
    expect(mail.folders[1]?.[0]?.unread).toBe(5);
  });

  it("dossier affiché disparu de la liste relue : retour à la boîte de réception du compte", async () => {
    const api = fakeApi(3);
    const folder = (id: number, name: string, role = "normal") =>
      ({ id, account: 1, name, role, unread: 0 }) as unknown as FolderDto;
    api.listFolders = vi
      .fn()
      .mockImplementationOnce(async () => [folder(10, "INBOX", "inbox"), folder(11, "Projets")])
      .mockImplementationOnce(async () => [folder(10, "INBOX", "inbox"), folder(12, "Chantiers")]);
    const mail = new MailState(api, noAutoSeen);
    await mail.loadFolders(1);
    await mail.show({ kind: "mailbox", id: 11 });
    // Renommé (ou supprimé) sans que l'interface ait eu la réponse.
    await mail.onSyncEvent({ kind: "folders_changed", account: 1 });
    expect(mail.scope).toEqual({ kind: "mailbox", id: 10 });
  });

  it("dossier affiché toujours présent : la portée ne change pas", async () => {
    const api = fakeApi(3);
    const folder = (id: number, name: string, role = "normal") =>
      ({ id, account: 1, name, role, unread: 0 }) as unknown as FolderDto;
    api.listFolders = vi.fn(async () => [folder(10, "INBOX", "inbox"), folder(11, "Projets")]);
    const mail = new MailState(api, noAutoSeen);
    await mail.loadFolders(1);
    await mail.show({ kind: "mailbox", id: 11 });
    await mail.onSyncEvent({ kind: "folders_changed", account: 1 });
    expect(mail.scope).toEqual({ kind: "mailbox", id: 11 });
  });

  it("synchronisation en cours : progression suivie, effacée à la fin ou à la coupure", async () => {
    const mail = new MailState(fakeApi(3), noAutoSeen);
    await mail.onSyncEvent({ kind: "sync_progress", account: 1, done: 0, total: 61 });
    expect(mail.syncing[1]).toEqual({ done: 0, total: 61 });
    await mail.onSyncEvent({ kind: "sync_progress", account: 1, done: 12, total: 61 });
    expect(mail.syncing[1]).toEqual({ done: 12, total: 61 });
    await mail.onSyncEvent({ kind: "sync_progress", account: 1, done: 61, total: 61 });
    expect(mail.syncing[1]).toBeUndefined();
    await mail.onSyncEvent({ kind: "sync_progress", account: 2, done: 3, total: 9 });
    await mail.onSyncEvent({ kind: "offline", account: 2, failure: "network", detail: null });
    expect(mail.syncing[2]).toBeUndefined();
    await mail.onSyncEvent({ kind: "sync_progress", account: 3, done: 1, total: 4 });
    mail.forgetAccount(3);
    expect(mail.syncing[3]).toBeUndefined();
  });

  it("actions : effet immédiat, sélection suivante, annulation", async () => {
    const api = fakeApi(5);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.select(1);
    await mail.act({ kind: "archive" }, "Archivé.");
    expect(api.performAction).toHaveBeenCalledWith([2], UNIFIED_INBOX, { kind: "archive" });
    expect(mail.conversations.map((c) => c.id)).toEqual([1, 3, 4, 5]);
    expect(mail.selected?.id).toBe(3);
    expect(mail.notice).toEqual({ text: "Archivé.", undoable: true });
    expect(mail.lastAction).toEqual([1002]);
    await mail.undo();
    expect(api.undoActions).toHaveBeenCalledWith([1002]);
    expect(mail.conversations.map((c) => c.id)).toEqual([1, 2, 3, 4, 5]);
    expect(mail.notice?.text).toBe("Action annulée.");
    expect(mail.lastAction).toBeNull();
  });

  it("action sur des conversations désignées (glisser-déposer), pas sur la sélection", async () => {
    const api = fakeApi(5);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.select(0);
    await mail.open();
    const opened = mail.opened?.id;
    expect(opened).toBe(1);
    mail.toggleMarkAt(1);
    await mail.act({ kind: "move", mailbox: 77 }, "Déplacé.", [3, 4]);
    expect(api.performAction).toHaveBeenCalledWith([3, 4], UNIFIED_INBOX, {
      kind: "move",
      mailbox: 77,
    });
    // La conversation ouverte n'était pas visée : elle reste ouverte.
    expect(mail.opened?.id).toBe(opened);
    expect(mail.marked).toEqual([]);
    expect(mail.notice).toEqual({ text: "Déplacé.", undoable: true });
  });

  it("action différée : vise les conversations relevées, même si la sélection a changé", async () => {
    const api = fakeApi(5);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.select(1);
    const frozen = mail.captureTargets();
    // Entre-temps (création d'un dossier) : autre sélection, cases cochées.
    mail.select(3);
    mail.toggleMarkAt(4);
    await mail.actOn(frozen, { kind: "move", mailbox: 15 }, "Déplacé.");
    expect(api.performAction).toHaveBeenCalledWith([2], UNIFIED_INBOX, {
      kind: "move",
      mailbox: 15,
    });
    expect(mail.notice).toEqual({ text: "Déplacé.", undoable: true });
    // Rien de relevé : rien n'est envoyé.
    vi.mocked(api.performAction).mockClear();
    mail.clearMarks();
    await mail.actOn({ targets: [], scope: UNIFIED_INBOX }, { kind: "archive" }, "Archivé.");
    expect(api.performAction).not.toHaveBeenCalled();
  });

  it("sélection multiple avec x, puis action sur les conversations cochées", async () => {
    const api = fakeApi(5);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.select(0);
    mail.toggleMark();
    mail.select(3);
    mail.toggleMark();
    expect(mail.marked).toEqual([1, 4]);
    mail.toggleMark();
    expect(mail.marked).toEqual([1]);
    mail.toggleMark();
    await mail.act({ kind: "mark_seen", value: true }, "Lu.");
    expect(api.performAction).toHaveBeenCalledWith([1, 4], UNIFIED_INBOX, {
      kind: "mark_seen",
      value: true,
    });
    expect(mail.marked).toEqual([]);
  });

  it("case à cocher d'une ligne : coche sans changer la sélection, puis tout décocher", async () => {
    const api = fakeApi(5);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.select(1);
    mail.toggleMarkAt(0);
    mail.toggleMarkAt(3);
    expect(mail.marked).toEqual([1, 4]);
    expect(mail.selectedIndex).toBe(1);
    mail.toggleMarkAt(0);
    expect(mail.marked).toEqual([4]);
    // Ligne inexistante : rien.
    mail.toggleMarkAt(42);
    expect(mail.marked).toEqual([4]);
    mail.clearMarks();
    expect(mail.marked).toEqual([]);
  });

  it("annulation trop tardive et erreur d'action", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.select(0);
    await mail.act({ kind: "delete" }, "Supprimé.");
    vi.mocked(api.undoActions).mockResolvedValueOnce(0);
    await mail.undo();
    expect(mail.notice?.text).toMatch(/Trop tard/);
    vi.mocked(api.performAction).mockRejectedValueOnce(new IpcFailure("no_trash"));
    await mail.act({ kind: "delete" }, "Supprimé.");
    expect(mail.notice).toEqual({
      text: "Aucun dossier Corbeille sur ce compte.",
      undoable: false,
    });
  });

  it("« annuler » n'est plus proposé après la fenêtre d'annulation", async () => {
    vi.useFakeTimers();
    try {
      const mail = new MailState(fakeApi(3), noAutoSeen);
      await mail.show(UNIFIED_INBOX);
      mail.select(0);
      await mail.act({ kind: "archive" }, "Archivé.");
      expect(mail.lastAction).not.toBeNull();
      vi.advanceTimersByTime(UNDO_WINDOW_MS);
      expect(mail.lastAction).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("relecture des dossiers", () => {
  it("prévient après chaque relecture d'un compte (étiquettes relues aussi)", async () => {
    const mail = new MailState(fakeApi(3), noAutoSeen);
    const reloaded = vi.fn();
    mail.onFolders = reloaded;
    await mail.loadFolders(4);
    expect(reloaded).toHaveBeenCalledWith(4);
  });
});

describe("conversation ouverte depuis la recherche", () => {
  it("reste ouverte au rechargement de la liste, qui ne la contient pas", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    await mail.openConversation({ ...conversation(42), mailbox: 77 }, { kind: "mailbox", id: 77 });
    await mail.onSyncEvent({ kind: "folder_changed", account: 1, mailbox: 10 });
    expect(mail.opened?.id).toBe(42);
    expect(mail.messages.map((x) => x.id)).toEqual([420]);
  });

  it("se referme une fois supprimée côté serveur", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    await mail.openConversation({ ...conversation(42), mailbox: 77 }, { kind: "mailbox", id: 77 });
    // Plus aucun message dans la conversation.
    api.conversationMessages = vi.fn(async () => []);
    await mail.onSyncEvent({ kind: "folder_changed", account: 1, mailbox: 77 });
    expect(mail.opened).toBeNull();
    expect(mail.messages).toEqual([]);
  });

  it("agit dans le dossier du résultat, puis revient à la portée affichée", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    const acted = vi.fn();
    mail.onActed = acted;
    const found = { ...conversation(42), mailbox: 77 };
    await mail.openConversation(found, { kind: "mailbox", id: 77 });
    expect(mail.opened?.id).toBe(42);
    expect(mail.messages.map((x) => x.id)).toEqual([420]);
    expect(mail.targets().map((c) => c.id)).toEqual([42]);
    await mail.act({ kind: "mark_seen", value: true }, "lu");
    expect(api.performAction).toHaveBeenLastCalledWith(
      [42],
      { kind: "mailbox", id: 77 },
      { kind: "mark_seen", value: true },
    );
    expect(acted).toHaveBeenCalledTimes(1);
    mail.back();
    mail.select(0);
    await mail.act({ kind: "mark_seen", value: true }, "lu");
    expect(api.performAction).toHaveBeenLastCalledWith([1], UNIFIED_INBOX, {
      kind: "mark_seen",
      value: true,
    });
  });

  it("donne la portée de la conversation ouverte, celle du résultat sinon celle affichée", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.select(0);
    await mail.open();
    expect(mail.openedScope()).toEqual(UNIFIED_INBOX);
    await mail.openConversation({ ...conversation(42), mailbox: 77 }, { kind: "mailbox", id: 77 });
    expect(mail.openedScope()).toEqual({ kind: "mailbox", id: 77 });
  });

  it("déplace par glisser une conversation absente de la liste, dans sa portée", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    const acted = vi.fn();
    mail.onActed = acted;
    mail.select(0);
    await mail.act({ kind: "move", mailbox: 5 }, "Déplacé.", [42], {
      account: 2,
      scope: { kind: "mailbox", id: 77 },
    });
    expect(api.performAction).toHaveBeenLastCalledWith(
      [42],
      { kind: "mailbox", id: 77 },
      { kind: "move", mailbox: 5 },
    );
    expect(mail.notice).toEqual({ text: "Déplacé.", undoable: true });
    expect(acted).toHaveBeenCalledTimes(1);
  });

  it("garde les conversations cochées quand le glisser vient d'ailleurs", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.toggleMarkAt(0);
    mail.toggleMarkAt(1);
    await mail.act({ kind: "move", mailbox: 5 }, "Déplacé.", [42], {
      account: 1,
      scope: { kind: "mailbox", id: 77 },
    });
    expect(mail.marked).toEqual([1, 2]);
  });

  it("ignore les conversations cochées dans la liste", async () => {
    const api = fakeApi(3);
    const mail = new MailState(api, noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    mail.toggleMark();
    await mail.openConversation(conversation(9), { kind: "mailbox", id: 10 });
    expect(mail.marked).toEqual([]);
    expect(mail.targets().map((c) => c.id)).toEqual([9]);
  });
});

describe("mesure de performance", () => {
  it("pose un repère à chaque liste affichée, et un premier repère au démarrage", async () => {
    performance.clearMarks();
    const mail = new MailState(fakeApi(3), noAutoSeen);
    await mail.show(UNIFIED_INBOX);
    expect(performance.getEntriesByName("norelly:first-list")).toHaveLength(1);
    expect(performance.getEntriesByName("norelly:list-shown")).toHaveLength(1);
    await mail.show({ kind: "mailbox", id: 10 });
    expect(performance.getEntriesByName("norelly:first-list")).toHaveLength(1);
    expect(performance.getEntriesByName("norelly:list-shown")).toHaveLength(2);
  });
});

describe("marquage comme lu à l'ouverture", () => {
  const DELAY_MS = 5000;

  function seenCalls(api: MailApi): unknown[][] {
    return vi.mocked(api.markOpenedSeen).mock.calls;
  }

  function message(id: number, unread: boolean, newestCopy = id): ConversationMessage {
    return {
      id,
      account: 1,
      mailbox: 10,
      date: 0,
      from: null,
      to: [],
      cc: [],
      subject: "Sujet",
      unread,
      flagged: false,
      has_attachments: false,
      labels: [],
      newest_copy: newestCopy,
    };
  }

  it("transmet le repère des exemplaires connus à l'ouverture", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      // L'original (10) a un exemplaire plus récent (14) dans un autre
      // dossier ; un message déjà lu (9) en a un plus récent encore (16).
      vi.mocked(api.conversationMessages).mockResolvedValueOnce([
        message(9, false, 16),
        message(10, true, 14),
      ]);
      await mail.open();
      // Un exemplaire arrivé ensuite (20) ne relève pas le repère.
      vi.mocked(api.conversationMessages).mockResolvedValueOnce([
        message(9, false, 16),
        message(10, true, 20),
      ]);
      await mail.onSyncEvent({ kind: "folder_changed", account: 1, mailbox: 10 });
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([[1, [10], 16]]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("marque lus les messages affichés non lus restés ouverts, sans message ni annulation", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show({ kind: "mailbox", id: 10 });
      await mail.open();
      await vi.advanceTimersByTimeAsync(DELAY_MS - 1);
      expect(seenCalls(api)).toEqual([]);
      await vi.advanceTimersByTimeAsync(1);
      expect(seenCalls(api)).toEqual([[1, [10], 10]]);
      expect(api.performAction).not.toHaveBeenCalled();
      expect(mail.notice).toBeNull();
      expect(mail.lastAction).toBeNull();
      expect(mail.opened?.id).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("« jamais » choisi pendant le délai : rien n'est marqué", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      let delay: number | null = DELAY_MS;
      const mail = new MailState(api, () => delay);
      await mail.show({ kind: "mailbox", id: 10 });
      await mail.open();
      delay = null;
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("une réponse arrivée pendant le délai n'est pas marquée", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      vi.mocked(api.conversationMessages).mockResolvedValueOnce([
        message(10, true),
        message(9, false),
      ]);
      await mail.open();
      // Synchronisation : la conversation relue a une réponse non lue.
      vi.mocked(api.conversationMessages).mockResolvedValueOnce([
        message(11, true),
        message(10, true),
        message(9, false),
      ]);
      await mail.onSyncEvent({ kind: "folder_changed", account: 1, mailbox: 10 });
      expect(mail.messages.map((x) => x.id)).toEqual([11, 10, 9]);
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([[1, [10], 10]]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("ne marque pas une conversation quittée avant le délai", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1, 2]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      await vi.advanceTimersByTimeAsync(DELAY_MS / 2);
      await mail.next();
      await vi.advanceTimersByTimeAsync(DELAY_MS / 2);
      mail.back();
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("une ouverture dépassée pendant le chargement ne programme rien", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1, 2]);
      let release: () => void = () => undefined;
      vi.mocked(api.conversationMessages).mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            release = () => resolve([message(10, true)]);
          }),
      );
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      // Conversation 1 ouverte, puis 2 avant que les messages de 1 arrivent.
      const first = mail.open();
      mail.select(1);
      await mail.open();
      release();
      await first;
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([[2, [20], 20]]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("ne fait rien pour une conversation déjà lue", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("une action de l'utilisateur sur la conversation ouverte annule le marquage", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      await mail.act({ kind: "mark_flagged", value: true }, "Suivi.");
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("une action de l'utilisateur attend le marquage en cours d'envoi", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      let finish: () => void = () => undefined;
      vi.mocked(api.markOpenedSeen).mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            finish = () => resolve({ ops: [2010], messages: 1 });
          }),
      );
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toHaveLength(1);

      const unseen = mail.act({ kind: "mark_seen", value: false }, "Non lu.");
      await vi.advanceTimersByTimeAsync(0);
      expect(api.performAction).not.toHaveBeenCalled();
      finish();
      await unseen;
      expect(api.performAction).toHaveBeenCalledWith([1], UNIFIED_INBOX, {
        kind: "mark_seen",
        value: false,
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it("une action de l'utilisateur n'attend pas le rafraîchissement qui suit le marquage", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      // Rafraîchissement après le marquage : il ne se termine jamais.
      vi.mocked(api.listFolders).mockImplementationOnce(() => new Promise(() => undefined));
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toHaveLength(1);
      expect(api.listFolders).toHaveBeenCalledTimes(1);

      const unseen = mail.act({ kind: "mark_seen", value: false }, "Non lu.");
      await vi.advanceTimersByTimeAsync(0);
      expect(api.performAction).toHaveBeenCalledWith([1], UNIFIED_INBOX, {
        kind: "mark_seen",
        value: false,
      });
      await unseen;
    } finally {
      vi.useRealTimers();
    }
  });

  it("conversation ouverte depuis la recherche", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [42]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      await mail.openConversation({ ...conversation(42), unread: 1 }, { kind: "mailbox", id: 77 });
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(seenCalls(api)).toEqual([[42, [420], 420]]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("un échec du marquage est signalé", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      const mail = new MailState(api, () => DELAY_MS);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      vi.mocked(api.markOpenedSeen).mockRejectedValueOnce(new IpcFailure("too_many_messages"));
      await vi.advanceTimersByTimeAsync(DELAY_MS);
      expect(mail.notice?.undoable).toBe(false);
      expect(mail.notice?.text).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  it("suit le délai des réglages, relu à chaque ouverture", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      let delay: number | null = 12_000;
      const mail = new MailState(api, () => delay);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      await vi.advanceTimersByTimeAsync(11_999);
      expect(seenCalls(api)).toEqual([]);
      await vi.advanceTimersByTimeAsync(1);
      expect(seenCalls(api)).toHaveLength(1);

      delay = 0;
      mail.back();
      await mail.open();
      await vi.advanceTimersByTimeAsync(0);
      expect(seenCalls(api)).toHaveLength(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("réglages pas encore chargés : rien n'est marqué", async () => {
    vi.useFakeTimers();
    try {
      const api = fakeApi(3, [1]);
      const mail = new MailState(api, () => null);
      await mail.show(UNIFIED_INBOX);
      await mail.open();
      await vi.advanceTimersByTimeAsync(60_000);
      expect(seenCalls(api)).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  describe("fenêtre cachée", () => {
    /** Visibilité de la fenêtre pilotée par le test. */
    function fakeVisibility(visible: boolean) {
      const listeners = new Set<() => void>();
      const source = {
        isVisible: () => visible,
        onChange: (listener: () => void) => {
          listeners.add(listener);
          return () => listeners.delete(listener);
        },
        set(value: boolean) {
          visible = value;
          for (const listener of [...listeners]) listener();
        },
        listeners: () => listeners.size,
      };
      return source;
    }

    it("visibilité par défaut : celle du document, écoutée par visibilitychange", () => {
      let state: DocumentVisibilityState = "visible";
      const spy = vi.spyOn(document, "visibilityState", "get").mockImplementation(() => state);
      try {
        const listener = vi.fn();
        const stop = documentVisibility.onChange(listener);
        expect(documentVisibility.isVisible()).toBe(true);
        state = "hidden";
        expect(documentVisibility.isVisible()).toBe(false);
        document.dispatchEvent(new Event("visibilitychange"));
        expect(listener).toHaveBeenCalledTimes(1);
        stop();
        document.dispatchEvent(new Event("visibilitychange"));
        expect(listener).toHaveBeenCalledTimes(1);
      } finally {
        spy.mockRestore();
      }
    });

    describe("présence : visibilité et focus de la fenêtre native", () => {
      /** Focus de la fenêtre native piloté par le test. */
      function fakeFocus() {
        const listeners = new Set<(focused: boolean) => void>();
        let answer: (focused: boolean) => void = () => undefined;
        const source = {
          isFocused: () =>
            new Promise<boolean>((resolve) => {
              answer = resolve;
            }),
          onFocusChanged: (listener: (focused: boolean) => void) => {
            listeners.add(listener);
            return Promise.resolve(() => {
              listeners.delete(listener);
            });
          },
          /** Réponse à la lecture initiale du focus. */
          answer: (focused: boolean) => answer(focused),
          set(focused: boolean) {
            for (const listener of [...listeners]) listener(focused);
          },
        };
        return source;
      }

      it("vue tant que le focus initial n'est pas connu, puis selon la fenêtre native", async () => {
        const focus = fakeFocus();
        const presence = windowPresence(focus);
        const listener = vi.fn();
        presence.onChange(listener);
        expect(presence.isVisible()).toBe(true);
        focus.answer(false);
        await Promise.resolve();
        expect(presence.isVisible()).toBe(false);
        expect(listener).toHaveBeenCalledTimes(1);
      });

      it("suit la perte et le retour du focus, et prévient à chaque changement", async () => {
        const focus = fakeFocus();
        const presence = windowPresence(focus);
        await Promise.resolve();
        const listener = vi.fn();
        const stop = presence.onChange(listener);
        focus.set(false);
        expect(presence.isVisible()).toBe(false);
        expect(listener).toHaveBeenCalledTimes(1);
        focus.set(true);
        expect(presence.isVisible()).toBe(true);
        expect(listener).toHaveBeenCalledTimes(2);
        stop();
        focus.set(false);
        expect(listener).toHaveBeenCalledTimes(2);
      });

      it("une réponse initiale arrivée après un changement de focus est ignorée", async () => {
        const focus = fakeFocus();
        const presence = windowPresence(focus);
        await Promise.resolve();
        focus.set(true);
        focus.answer(false);
        await Promise.resolve();
        expect(presence.isVisible()).toBe(true);
      });

      it("fenêtre cachée : non vue même avec le focus, et prévenu par visibilitychange", () => {
        let state: DocumentVisibilityState = "visible";
        const spy = vi.spyOn(document, "visibilityState", "get").mockImplementation(() => state);
        try {
          const presence = windowPresence(fakeFocus());
          const listener = vi.fn();
          const stop = presence.onChange(listener);
          state = "hidden";
          document.dispatchEvent(new Event("visibilitychange"));
          expect(presence.isVisible()).toBe(false);
          expect(listener).toHaveBeenCalledTimes(1);
          stop();
          document.dispatchEvent(new Event("visibilitychange"));
          expect(listener).toHaveBeenCalledTimes(1);
        } finally {
          spy.mockRestore();
        }
      });

      it("focus natif inaccessible (hors de l'application) : seule la visibilité compte", async () => {
        const presence = windowPresence({
          isFocused: () => Promise.reject(new Error("hors de Tauri")),
          onFocusChanged: () => Promise.reject(new Error("hors de Tauri")),
        });
        await Promise.resolve();
        await Promise.resolve();
        expect(presence.isVisible()).toBe(true);
      });

      it("le délai est suspendu tant que la fenêtre n'a pas le focus, puis reprend avec le temps restant", async () => {
        vi.useFakeTimers();
        try {
          const api = fakeApi(3, [1]);
          const focus = fakeFocus();
          const mail = new MailState(api, () => DELAY_MS, windowPresence(focus));
          await mail.show(UNIFIED_INBOX);
          await mail.open();
          await vi.advanceTimersByTimeAsync(2000);
          focus.set(false);
          await vi.advanceTimersByTimeAsync(60_000);
          expect(seenCalls(api)).toEqual([]);
          focus.set(true);
          await vi.advanceTimersByTimeAsync(DELAY_MS - 2000 - 1);
          expect(seenCalls(api)).toEqual([]);
          await vi.advanceTimersByTimeAsync(1);
          expect(seenCalls(api)).toEqual([[1, [10], 10]]);
        } finally {
          vi.useRealTimers();
        }
      });
    });

    it("le délai est suspendu tant que la fenêtre est cachée, puis reprend avec le temps restant", async () => {
      vi.useFakeTimers();
      try {
        const api = fakeApi(3, [1]);
        const visibility = fakeVisibility(true);
        const mail = new MailState(api, () => DELAY_MS, visibility);
        await mail.show(UNIFIED_INBOX);
        await mail.open();
        await vi.advanceTimersByTimeAsync(2000);
        visibility.set(false);
        await vi.advanceTimersByTimeAsync(60_000);
        expect(seenCalls(api)).toEqual([]);
        visibility.set(true);
        await vi.advanceTimersByTimeAsync(DELAY_MS - 2000 - 1);
        expect(seenCalls(api)).toEqual([]);
        await vi.advanceTimersByTimeAsync(1);
        expect(seenCalls(api)).toEqual([[1, [10], 10]]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("ouverte fenêtre cachée : le délai ne commence qu'au retour de la fenêtre", async () => {
      vi.useFakeTimers();
      try {
        const api = fakeApi(3, [1]);
        const visibility = fakeVisibility(false);
        const mail = new MailState(api, () => DELAY_MS, visibility);
        await mail.show(UNIFIED_INBOX);
        await mail.open();
        await vi.advanceTimersByTimeAsync(60_000);
        expect(seenCalls(api)).toEqual([]);
        visibility.set(true);
        await vi.advanceTimersByTimeAsync(DELAY_MS - 1);
        expect(seenCalls(api)).toEqual([]);
        await vi.advanceTimersByTimeAsync(1);
        expect(seenCalls(api)).toEqual([[1, [10], 10]]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("délai nul, fenêtre cachée : marqué seulement quand la fenêtre redevient visible", async () => {
      vi.useFakeTimers();
      try {
        const api = fakeApi(3, [1]);
        const visibility = fakeVisibility(false);
        const mail = new MailState(api, () => 0, visibility);
        await mail.show(UNIFIED_INBOX);
        await mail.open();
        await vi.advanceTimersByTimeAsync(60_000);
        expect(seenCalls(api)).toEqual([]);
        visibility.set(true);
        await vi.advanceTimersByTimeAsync(0);
        expect(seenCalls(api)).toEqual([[1, [10], 10]]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("l'écoute de la visibilité cesse quand la conversation est quittée ou marquée", async () => {
      vi.useFakeTimers();
      try {
        const api = fakeApi(3, [1, 2]);
        const visibility = fakeVisibility(false);
        const mail = new MailState(api, () => DELAY_MS, visibility);
        await mail.show(UNIFIED_INBOX);
        await mail.open();
        expect(visibility.listeners()).toBe(1);
        mail.back();
        expect(visibility.listeners()).toBe(0);
        visibility.set(true);
        await vi.advanceTimersByTimeAsync(DELAY_MS);
        expect(seenCalls(api)).toEqual([]);

        await mail.open();
        expect(visibility.listeners()).toBe(1);
        await vi.advanceTimersByTimeAsync(DELAY_MS);
        expect(seenCalls(api)).toEqual([[1, [10], 10]]);
        expect(visibility.listeners()).toBe(0);
      } finally {
        vi.useRealTimers();
      }
    });
  });
});

describe("expéditeur visé par le menu d'une ligne", () => {
  it("dernier expéditeur de la conversation visée ; aucun si plusieurs sont cochées", async () => {
    const mail = new MailState(fakeApi(3), () => null);
    await mail.show(UNIFIED_INBOX);
    const bob = {
      name: "Bob",
      address: "bob@example.com",
      contact: null,
      show_address: false,
      auth: "unknown" as const,
      contact_badge: false,
    };
    const zoe = {
      name: "Zoé",
      address: "zoe@example.com",
      contact: 3,
      show_address: false,
      auth: "unknown" as const,
      contact_badge: false,
    };
    mail.conversations = [
      { ...conversation(1), senders: [bob, zoe] },
      { ...conversation(2), senders: [zoe] },
      { ...conversation(3), senders: [] },
    ];
    mail.select(1);
    expect(mail.targetSender()).toEqual(zoe);
    mail.select(0);
    expect(mail.targetSender()).toEqual(bob);
    // Conversation ouverte : c'est elle que visent les actions du menu.
    mail.opened = mail.conversations[1] ?? null;
    expect(mail.targetSender()).toEqual(zoe);
    mail.opened = null;
    mail.select(2);
    expect(mail.targetSender()).toBeNull();
    mail.toggleMarkAt(0);
    mail.toggleMarkAt(1);
    expect(mail.targetSender()).toBeNull();
  });
});

describe("reconnexion d'un compte OAuth", () => {
  it("signale la reconnexion nécessaire, puis la lève après reconnexion", async () => {
    const api = fakeApi(1);
    const mail = new MailState(api, noAutoSeen);
    await mail.onSyncEvent({
      kind: "offline",
      account: 1,
      failure: "reauth_required",
      detail: null,
    });
    expect(mail.reauth[1]).toBe(true);
    expect(mail.offline[1]).toBe("reconnexion nécessaire");
    api.reconnectAccount = vi.fn(async () => ({
      kind: "added" as const,
      send_unchecked: false,
      account: {
        id: 1,
        address: "alice@outlook.com",
        display_name: "Alice",
        imap: { host: "outlook.office365.com", port: 993, security: "tls" as const, username: "a" },
        smtp: {
          host: "smtp-mail.outlook.com",
          port: 587,
          security: "starttls" as const,
          username: "a",
        },
        oauth_provider: "microsoft" as const,
      },
    }));
    await mail.reconnect(1);
    expect(api.reconnectAccount).toHaveBeenCalledWith(1);
    expect(mail.reauth[1]).toBeUndefined();
    expect(mail.notice?.text).toBe("Compte reconnecté.");
  });

  it("reconnexion annulée : l'état reste, la raison est affichée", async () => {
    const api = fakeApi(1);
    api.reconnectAccount = vi.fn(async () => ({
      kind: "failed" as const,
      protocol: null,
      failure: "oauth_cancelled" as const,
      detail: null,
    }));
    const mail = new MailState(api, noAutoSeen);
    await mail.onSyncEvent({
      kind: "offline",
      account: 1,
      failure: "reauth_required",
      detail: null,
    });
    await mail.reconnect(1);
    expect(mail.reauth[1]).toBe(true);
    expect(mail.notice?.text).toBe("connexion annulée");
    await mail.onSyncEvent({ kind: "online", account: 1 });
    expect(mail.reauth[1]).toBeUndefined();
  });
});

describe("mot de passe d'application Google révoqué", () => {
  it("le compte hors ligne propose de changer le mot de passe", async () => {
    const mail = new MailState(fakeApi(1), noAutoSeen);
    await mail.onSyncEvent({
      kind: "offline",
      account: 1,
      failure: "google_app_password",
      detail: null,
    });
    expect(mail.appPassword[1]).toBe(true);
    expect(mail.offline[1]).toBe("mot de passe d'application Google nécessaire");
    await mail.onSyncEvent({ kind: "online", account: 1 });
    expect(mail.appPassword[1]).toBeUndefined();
  });

  it("mot de passe changé : l'alerte est levée et annoncée", async () => {
    const mail = new MailState(fakeApi(1), noAutoSeen);
    await mail.onSyncEvent({
      kind: "offline",
      account: 1,
      failure: "google_app_password",
      detail: null,
    });
    mail.passwordChanged(1);
    expect(mail.appPassword[1]).toBeUndefined();
    expect(mail.offline[1]).toBeUndefined();
    expect(mail.notice?.text).toBe("Mot de passe changé. La synchronisation reprend.");
  });

  it("compte supprimé : l'alerte disparaît avec lui", async () => {
    const mail = new MailState(fakeApi(1), noAutoSeen);
    await mail.onSyncEvent({
      kind: "offline",
      account: 1,
      failure: "google_app_password",
      detail: null,
    });
    mail.forgetAccount(1);
    expect(mail.appPassword[1]).toBeUndefined();
  });
});

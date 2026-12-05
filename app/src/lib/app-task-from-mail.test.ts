// Créer une tâche depuis un mail : commande du registre, fiche préremplie
// par Rust (titre, notes citant l'expéditeur et la date, lien), puis le
// lien de la fiche qui rouvre le mail d'origine dans le courrier (ou
// signale qu'il n'est plus là).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ConversationDto, ConversationMessage, TaskDto } from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const calls = vi.hoisted(() => ({
  prepare: [] as unknown[][],
  find: [] as unknown[],
  conversations: [] as unknown[],
  linked: null as unknown,
}));

const message: ConversationMessage = {
  id: 42,
  account: 1,
  mailbox: 3,
  date: 1_780_000_000,
  from: {
    name: "Alice",
    address: "alice@example.com",
    contact: null,
    auth: "unknown",
  } as ConversationMessage["from"],
  to: [],
  cc: [],
  subject: "Re: Rapport annuel",
  unread: false,
  flagged: false,
  has_attachments: false,
  newest_copy: 42,
  labels: [],
};

vi.mock("./ipc/api", () => ({
  IpcFailure: class extends Error {},
  api: {
    listConversations: vi.fn(async (scope: unknown) => {
      calls.conversations.push(scope);
      return { items: [], next: null };
    }),
    conversationMessages: vi.fn(async () => [message]),
    markOpenedSeen: vi.fn(async () => undefined),
    ensureDefaultTaskList: vi.fn(async () => false),
    listTaskLists: vi.fn(async () => [
      { id: 5, name: "Mes tâches", default: true, open: 0, done: 0 },
    ]),
    listTasks: vi.fn(async () => ({ tasks: [], next: null })),
    prepareTaskFromMessage: vi.fn(async (...args: unknown[]) => {
      calls.prepare.push(args);
      return {
        title: "Rapport annuel",
        notes: "Message d'Alice :\n> Peux-tu relire ?",
        mail: { account: 1, message_id: "rap.1@example.com" },
      };
    }),
    findLinkedMail: vi.fn(async (link: unknown) => {
      calls.find.push(link);
      return calls.linked;
    }),
  },
}));

const { app, mail, registerAppCommands, registry } = await import("./app.svelte");

const conversation: ConversationDto = {
  id: 7,
  account: 1,
  mailbox: 3,
  date: 0,
  subject: "Re: Rapport annuel",
  senders: [],
  messages: 1,
  unread: 0,
  flagged: false,
  has_attachments: false,
  labels: [],
};

const linkedTask: TaskDto = {
  id: 9,
  list: 5,
  title: "Rapport annuel",
  notes: "",
  notes_truncated: false,
  due: null,
  done: false,
  priority: null,
  in_process: false,
  mail: { account: 1, message_id: "rap.1@example.com" },
  reminders: [],
  repeat: { kind: "never" },
};

function enabled(id: string): boolean {
  const command = registry.get(id);
  if (command === undefined) throw new Error(`commande ${id} absente`);
  return registry.isEnabled(command, app.context());
}

const run = (id: string) => registry.execute(id, app.context());

describe("créer une tâche depuis un mail", () => {
  let off: () => void = () => undefined;

  beforeEach(() => {
    setLocale("fr", { reload: false });
    off = registerAppCommands();
    mail.conversations = [conversation];
    mail.selectedIndex = 0;
    calls.prepare = [];
    calls.find = [];
    calls.conversations = [];
  });

  afterEach(() => {
    off();
    app.close();
    app.showMail();
    mail.back();
    mail.conversations = [];
  });

  it("la commande vise un mail visé ou ouvert, pas les tâches", async () => {
    const command = registry.get("tasks.from-message");
    expect(command?.title).toBe("Créer une tâche");
    expect(enabled("tasks.from-message")).toBe(true);
    await app.showTasks();
    expect(enabled("tasks.from-message")).toBe(false);
    app.showMail();
    mail.conversations = [];
    mail.selectedIndex = -1;
    expect(enabled("tasks.from-message")).toBe(false);
  });

  it("ouvre les tâches et la fiche d'une nouvelle tâche préremplie", async () => {
    expect(await run("tasks.from-message")).toBe(true);
    // Le dernier message de la conversation, ouverte d'abord.
    expect(calls.prepare).toHaveLength(1);
    const [id, attribution] = calls.prepare[0] ?? [];
    expect(id).toBe(42);
    expect(attribution).toMatch(/^Message de Alice <alice@example\.com>, le .+ :$/);
    expect(app.view).toBe("tasks");
    expect(app.dialog).toBe("task-edit");
    expect(app.taskToEdit).toBeNull();
    expect(app.taskFromMail).toEqual({
      title: "Rapport annuel",
      notes: "Message d'Alice :\n> Peux-tu relire ?",
      due: null,
      mail: { account: 1, message_id: "rap.1@example.com" },
      repeat: { kind: "never" },
    });
  });

  it("la fiche rouvre le mail d'origine dans le courrier", async () => {
    calls.linked = conversation;
    await app.showTasks();
    app.openTask(linkedTask);
    expect(app.taskFromMail).toBeNull();
    await app.openTaskMail();
    expect(calls.find).toEqual([{ account: 1, message_id: "rap.1@example.com" }]);
    expect(app.dialog).toBeNull();
    expect(app.view).toBe("mail");
    expect(app.selectedAccountId).toBe(1);
    expect(calls.conversations).toContainEqual({ kind: "mailbox", id: 3 });
    expect(mail.opened?.id).toBe(7);
  });

  it("mail supprimé : la fiche le signale, sans erreur", async () => {
    calls.linked = null;
    await app.showTasks();
    app.openTask(linkedTask);
    expect(app.taskMailMissing).toBe(false);
    await app.openTaskMail();
    expect(app.dialog).toBe("task-edit");
    expect(app.taskMailMissing).toBe(true);
    expect(app.view).toBe("tasks");
    // Une autre tâche ouverte : le signalement est oublié.
    app.openTask({ ...linkedTask, id: 10 });
    expect(app.taskMailMissing).toBe(false);
  });
});

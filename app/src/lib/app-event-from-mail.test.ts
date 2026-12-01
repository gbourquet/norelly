// Créer un événement depuis un mail : commande du registre, dialogue
// prérempli par Rust (titre, citation, lien), puis le lien de la fiche qui
// rouvre le mail d'origine dans le courrier (ou signale qu'il n'est plus là).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CalendarEventDto, ConversationDto, ConversationMessage } from "./ipc/api";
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
  subject: "Re: Déjeuner jeudi",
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
    listCalendars: vi.fn(async () => []),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(async () => ({ occurrences: [], failed: [] })),
    readCalendarPlanning: vi.fn(async () => ({ occurrences: [], failed: [], next: null })),
    prepareEventFromMessage: vi.fn(async (...args: unknown[]) => {
      calls.prepare.push(args);
      return {
        title: "Déjeuner jeudi",
        description: "Message d'Alice :\n> On se voit jeudi ?",
        mail: { account: 1, message_id: "dej.1@example.com" },
      };
    }),
    findLinkedMail: vi.fn(async (link: unknown) => {
      calls.find.push(link);
      return calls.linked;
    }),
    getCalendarEvent: vi.fn(async () => linkedEvent),
  },
}));

const linkedEvent: CalendarEventDto = {
  calendar: 2,
  uid: "dej@norelly",
  title: "Déjeuner jeudi",
  times: {
    kind: "timed",
    start: "2026-12-03T12:00:00",
    start_zone: "Europe/Paris",
    end: "2026-12-03T13:00:00",
    end_zone: "Europe/Paris",
  },
  location: "",
  description: "",
  conference: "",
  url: "",
  transparency: "busy",
  mail: { account: 1, message_id: "dej.1@example.com" },
  reminders: [],
  editable: true,
  occurrence: null,
  repeat: { kind: "never" },
  organizer: null,
  organizer_account: null,
  attendees: [],
};

const { app, calendar, eventEditor, mail, registerAppCommands, registry } =
  await import("./app.svelte");

const conversation: ConversationDto = {
  id: 7,
  account: 1,
  mailbox: 3,
  date: 0,
  subject: "Re: Déjeuner jeudi",
  senders: [],
  messages: 1,
  unread: 0,
  flagged: false,
  has_attachments: false,
  labels: [],
};

function enabled(id: string): boolean {
  const command = registry.get(id);
  if (command === undefined) throw new Error(`commande ${id} absente`);
  return registry.isEnabled(command, app.context());
}

const run = (id: string) => registry.execute(id, app.context());

describe("créer un événement depuis un mail", () => {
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
    eventEditor.close();
    app.showMail();
    mail.back();
    mail.conversations = [];
  });

  it("la commande vise un mail visé ou ouvert, pas l'agenda", async () => {
    const command = registry.get("calendar.from-message");
    expect(command?.title).toBe("Créer un événement");
    expect(enabled("calendar.from-message")).toBe(true);
    await run("calendar.open");
    expect(enabled("calendar.from-message")).toBe(false);
    app.showMail();
    mail.conversations = [];
    mail.selectedIndex = -1;
    expect(enabled("calendar.from-message")).toBe(false);
  });

  it("ouvre l'agenda et le dialogue prérempli au prochain créneau rond", async () => {
    expect(await run("calendar.from-message")).toBe(true);
    // Le dernier message de la conversation, ouverte d'abord.
    expect(calls.prepare).toHaveLength(1);
    const [id, attribution] = calls.prepare[0] ?? [];
    expect(id).toBe(42);
    expect(attribution).toMatch(/^Message de Alice <alice@example\.com>, le .+ :$/);
    expect(app.view).toBe("calendar");
    expect(eventEditor.mode).toBe("edit");
    expect(eventEditor.editing).toBeNull();
    expect(eventEditor.form.title).toBe("Déjeuner jeudi");
    expect(eventEditor.form.description).toBe("Message d'Alice :\n> On se voit jeudi ?");
    expect(eventEditor.form.mail).toEqual({ account: 1, message_id: "dej.1@example.com" });
    expect(eventEditor.form.startDate).toBe(calendar.today);
    expect(eventEditor.form.startTime).toMatch(/^\d{2}:00$/);
  });

  it("la fiche rouvre le mail d'origine dans le courrier", async () => {
    calls.linked = conversation;
    await run("calendar.open");
    await eventEditor.show(2, "dej@norelly");
    await eventEditor.openOriginalMail();
    expect(calls.find).toEqual([{ account: 1, message_id: "dej.1@example.com" }]);
    expect(eventEditor.mode).toBe("closed");
    expect(app.view).toBe("mail");
    expect(app.selectedAccountId).toBe(1);
    expect(calls.conversations).toContainEqual({ kind: "mailbox", id: 3 });
    expect(mail.opened?.id).toBe(7);
  });

  it("mail supprimé : la fiche le signale, sans erreur", async () => {
    calls.linked = null;
    await run("calendar.open");
    await eventEditor.show(2, "dej@norelly");
    await eventEditor.openOriginalMail();
    expect(eventEditor.mode).toBe("details");
    expect(eventEditor.mailMissing).toBe(true);
    expect(eventEditor.error).toBeNull();
    expect(app.view).toBe("calendar");
  });
});

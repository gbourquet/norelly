// Actions des cartes d'invitation en commandes du registre : une par
// action, avec son raccourci, actives seulement quand la carte d'un
// message de la conversation ouverte les propose, et lancées sur cette
// carte (mêmes effets que ses boutons).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ConversationDto, ConversationMessage } from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const message: ConversationMessage = {
  id: 42,
  account: 1,
  mailbox: 3,
  date: 1_780_000_000,
  from: null,
  to: [],
  cc: [],
  subject: "Invitation : Revue de projet",
  unread: false,
  flagged: false,
  has_attachments: false,
  newest_copy: 42,
  labels: [],
};

vi.mock("./ipc/api", () => ({
  IpcFailure: class extends Error {},
  api: {
    listConversations: vi.fn(async () => ({ items: [], next: null })),
    conversationMessages: vi.fn(async () => [message]),
    markOpenedSeen: vi.fn(async () => undefined),
    listCalendars: vi.fn(async () => []),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(async () => ({ occurrences: [], failed: [] })),
  },
}));

const { app, mail, registerAppCommands, registry } = await import("./app.svelte");
const { invitationActions } = await import("./invitation-actions.svelte");

const conversation: ConversationDto = {
  id: 7,
  account: 1,
  mailbox: 3,
  date: 0,
  subject: "Invitation : Revue de projet",
  senders: [],
  messages: 1,
  unread: 0,
  flagged: false,
  has_attachments: false,
  labels: [],
};

const COMMANDS = [
  ["invitation.accept", "Accepter l'invitation", "Shift+A"],
  ["invitation.maybe", "Répondre peut-être", "Shift+M"],
  ["invitation.decline", "Refuser l'invitation", "Shift+D"],
  ["invitation.propose-time", "Proposer un autre horaire", "Shift+P"],
  ["invitation.add-to-calendar", "Ajouter à l'agenda", "Shift+G"],
  ["invitation.remove-from-calendar", "Retirer de l'agenda", "Shift+R"],
  ["invitation.accept-proposal", "Accepter la proposition d'horaire", "Shift+Y"],
  ["invitation.decline-proposal", "Refuser la proposition d'horaire", "Shift+N"],
] as const;

function enabled(id: string): boolean {
  const command = registry.get(id);
  if (command === undefined) throw new Error(`commande ${id} absente`);
  return registry.isEnabled(command, app.context());
}

describe("commandes des cartes d'invitation", () => {
  let off: () => void = () => undefined;
  let unpublish: () => void = () => undefined;

  beforeEach(() => {
    setLocale("fr", { reload: false });
    off = registerAppCommands();
    mail.conversations = [conversation];
    mail.selectedIndex = 0;
  });

  afterEach(() => {
    unpublish();
    off();
    app.showMail();
    mail.back();
    mail.conversations = [];
  });

  it("une commande par action, groupe Invitations, avec son raccourci", () => {
    for (const [id, title, shortcut] of COMMANDS) {
      const command = registry.get(id);
      expect(command?.title).toBe(title);
      expect(command?.shortcut).toBe(shortcut);
      expect(command?.group).toBe("Invitations");
    }
  });

  it("inactives sans conversation ouverte, même si une carte est publiée", () => {
    unpublish = invitationActions.publish(42, { actions: ["accept"], run: vi.fn() });
    expect(enabled("invitation.accept")).toBe(false);
  });

  it("actives seulement pour les actions que propose la carte du message ouvert", async () => {
    await mail.open();
    expect(enabled("invitation.accept")).toBe(false);
    unpublish = invitationActions.publish(42, {
      actions: ["accept", "maybe", "decline"],
      run: vi.fn(),
    });
    expect(enabled("invitation.accept")).toBe(true);
    expect(enabled("invitation.maybe")).toBe(true);
    expect(enabled("invitation.decline")).toBe(true);
    expect(enabled("invitation.propose-time")).toBe(false);
    expect(enabled("invitation.remove-from-calendar")).toBe(false);
    expect(enabled("invitation.accept-proposal")).toBe(false);
  });

  it("lance l'action sur la carte du message ouvert", async () => {
    await mail.open();
    const run = vi.fn();
    unpublish = invitationActions.publish(42, { actions: ["decline-proposal"], run });
    expect(await registry.execute("invitation.decline-proposal", app.context())).toBe(true);
    expect(run).toHaveBeenCalledWith("decline-proposal");
  });

  it("inactives dans l'agenda", async () => {
    await mail.open();
    unpublish = invitationActions.publish(42, { actions: ["accept"], run: vi.fn() });
    await registry.execute("calendar.open", app.context());
    expect(enabled("invitation.accept")).toBe(false);
  });
});

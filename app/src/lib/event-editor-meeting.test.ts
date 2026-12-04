// Réunion dans le dialogue d'un événement : invités (adresses relues par
// Rust, suggestions du compte qui envoie), compte expéditeur, invitation
// envoyée à l'enregistrement ; une invitation reçue garde ses
// participants.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { EventEditorState, type EventEditorApi } from "./event-editor.svelte";
import type {
  CalendarEventDto,
  EventDraftDto,
  InvitationRouteDto,
  MeetingDto,
  RecipientDto,
  RecipientSuggestion,
} from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const event: CalendarEventDto = {
  calendar: 2,
  uid: "abc@norelly",
  title: "Revue",
  times: {
    kind: "timed",
    start: "2026-12-07T10:00:00",
    start_zone: "Europe/Paris",
    end: "2026-12-07T11:00:00",
    end_zone: "Europe/Paris",
  },
  location: "",
  description: "",
  conference: "",
  url: "",
  transparency: "busy",
  mail: null,
  reminders: [],
  editable: true,
  occurrence: null,
  repeat: { kind: "never" },
  organizer: null,
  organizer_account: null,
  attendees: [],
};

function setup(read: CalendarEventDto = event, sender: number | null = 7) {
  const api = {
    createCalendarEvent: vi.fn<
      (
        calendar: number,
        draft: EventDraftDto,
        meeting?: MeetingDto | null,
      ) => Promise<{ calendar: number; uid: string }>
    >(async (calendar) => ({ calendar, uid: "new@norelly" })),
    getCalendarEvent: vi.fn(async () => read),
    updateCalendarEvent: vi.fn<
      (
        calendar: number,
        uid: string,
        target: number,
        draft: EventDraftDto,
        meeting?: MeetingDto | null,
      ) => Promise<{ calendar: number; uid: string }>
    >(async (_calendar, uid, target) => ({ calendar: target, uid })),
    deleteCalendarEvent: vi.fn(async () => undefined),
    getCalendarOccurrence: vi.fn(async () => read),
    updateCalendarOccurrence: vi.fn(
      async (_calendar: number, uid: string, _choice: unknown, target: number) => ({
        calendar: target,
        uid,
      }),
    ),
    deleteCalendarOccurrence: vi.fn(async () => undefined),
    openExternal: vi.fn(async () => undefined),
  } satisfies EventEditorApi;
  const people = {
    parseRecipient: vi.fn(async (raw: string): Promise<RecipientDto> => {
      const match = /^(.*?)\s*<(.+)>$/.exec(raw.trim());
      if (match !== null) return { name: match[1] ?? "", address: match[2] ?? "" };
      if (!raw.includes("@")) throw new Error("adresse refusée");
      return { name: "", address: raw.trim() };
    }),
    suggestContacts: vi.fn(async (): Promise<RecipientSuggestion[]> => [
      { name: "Bob", address: "bob@example.org", contact: 3 },
    ]),
  };
  const defaultSender = vi.fn<(calendar: number | null) => number | null>(() => sender);
  // Le serveur de l'agenda 3 envoie les invitations du compte 7.
  const invitationRoute = vi.fn(
    async (calendar: number, account: number): Promise<InvitationRouteDto> =>
      calendar === 3 && account === 7 ? "server" : "mail",
  );
  const editor = new EventEditorState(api, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => 2,
    onSaved: async () => undefined,
    meeting: { api: people, defaultSender, locale: () => "fr", invitationRoute },
  });
  return { api, people, editor, defaultSender, invitationRoute };
}

beforeEach(() => {
  setLocale("fr", { reload: false });
});

describe("invités", () => {
  it("une saisie relue par Rust devient un invité, une seule fois", async () => {
    const { editor, people } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    expect(await editor.addAttendee("Bob <bob@example.org>")).toBe(true);
    expect(await editor.addAttendee("BOB@example.org")).toBe(false);
    expect(await editor.addAttendee("pas une adresse")).toBe(false);
    expect(people.parseRecipient).toHaveBeenCalledTimes(3);
    expect(editor.form.attendees).toEqual([{ name: "Bob", address: "bob@example.org" }]);
    editor.removeAttendee(0);
    expect(editor.form.attendees).toEqual([]);
  });

  it("suggestions du compte qui envoie", async () => {
    const { editor, people } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    await editor.queryAttendees("bo");
    expect(people.suggestContacts).toHaveBeenCalledWith(7, "bo");
    expect(editor.attendeeSuggestions.map((s) => s.address)).toEqual(["bob@example.org"]);
    await editor.queryAttendees("  ");
    expect(editor.attendeeSuggestions).toEqual([]);
  });

  it("compte choisi plutôt que celui proposé", () => {
    const { editor, defaultSender } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    expect(editor.sender).toBe(7);
    expect(defaultSender).toHaveBeenCalledWith(2);
    editor.form.sender = 5;
    expect(editor.sender).toBe(5);
  });
});

describe("enregistrement", () => {
  it("nouvelle réunion : invitation écrite dans la langue de l'interface", async () => {
    const { editor, api } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    editor.form.title = "Revue";
    await editor.addAttendee("Bob <bob@example.org>");
    expect(await editor.save()).toBe(true);
    const [calendar, , meeting] = api.createCalendarEvent.mock.calls[0] ?? [];
    expect(calendar).toBe(2);
    expect(meeting).toEqual({
      account: 7,
      attendees: [{ name: "Bob", address: "bob@example.org" }],
      subject: "Invitation : Revue (lundi 7 décembre 2026, 10:00 – 11:00)",
      text: "Revue\nlundi 7 décembre 2026, 10:00 – 11:00 (Europe/Paris)",
    });
  });

  it("sans invité : un événement ordinaire", async () => {
    const { editor, api } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    expect(await editor.save()).toBe(true);
    expect(api.createCalendarEvent.mock.calls[0]).toHaveLength(2);
  });

  it("sans compte : on ne peut pas inviter", async () => {
    const { editor, api } = setup(event, null);
    editor.newEvent("2026-12-07", 9 * 60);
    await editor.addAttendee("bob@example.org");
    expect(await editor.save()).toBe(false);
    expect(editor.error).toBe("Ajoutez un compte mail pour inviter des participants.");
    expect(api.createCalendarEvent).not.toHaveBeenCalled();
  });

  it("réunion organisée : compte figé, invités retirés envoyés aussi", async () => {
    const own: CalendarEventDto = {
      ...event,
      organizer: { name: "Alice", address: "alice@example.com" },
      organizer_account: 5,
      attendees: [{ name: "Bob", address: "bob@example.org", response: "accepted" }],
    };
    const { editor, api } = setup(own);
    await editor.show(2, "abc@norelly");
    editor.edit();
    expect(editor.canInvite).toBe(true);
    expect(editor.senderLocked).toBe(true);
    expect(editor.sender).toBe(5);
    expect(editor.form.attendees).toEqual([{ name: "Bob", address: "bob@example.org" }]);
    editor.removeAttendee(0);
    const saved = editor.save();
    // Réunion organisée : « Prévenir les participants ? » ; sans prévenir,
    // seule la réunion part (invités ajoutés invités par Rust).
    await vi.waitFor(() => {
      expect(editor.notice.open).toBe(true);
    });
    editor.notice.answer("skip");
    expect(await saved).toBe(true);
    const call = api.updateCalendarEvent.mock.calls[0] ?? [];
    expect(call[4]).toMatchObject({ account: 5, attendees: [] });
  });

  it("invitation reçue : participants en lecture seule, rien envoyé", async () => {
    const received: CalendarEventDto = {
      ...event,
      organizer: { name: "Carol", address: "carol@example.net" },
      organizer_account: null,
      attendees: [{ name: "", address: "alice@example.com", response: "needs_action" }],
    };
    const { editor, api } = setup(received);
    await editor.show(2, "abc@norelly");
    editor.edit();
    expect(editor.canInvite).toBe(false);
    expect(editor.organizerName).toBe("Carol");
    expect(await editor.save()).toBe(true);
    expect(api.updateCalendarEvent.mock.calls[0]).toHaveLength(4);
  });
});

describe("envoi des invitations", () => {
  it("indique quand le serveur de l'agenda envoie les invitations", async () => {
    const { editor, invitationRoute } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    await editor.addAttendee("bob@example.org");
    await editor.refreshInvitationRoute();
    expect(editor.invitationsByServer).toBe(false);
    editor.form.calendar = 3;
    await editor.refreshInvitationRoute();
    expect(invitationRoute).toHaveBeenLastCalledWith(3, 7);
    expect(editor.invitationsByServer).toBe(true);
    // Un autre compte envoie par mail.
    editor.form.sender = 5;
    await editor.refreshInvitationRoute();
    expect(editor.invitationsByServer).toBe(false);
  });

  it("sans invité, ou réponse indisponible : par mail", async () => {
    const { editor, invitationRoute } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    editor.form.calendar = 3;
    await editor.refreshInvitationRoute();
    expect(invitationRoute).not.toHaveBeenCalled();
    expect(editor.invitationsByServer).toBe(false);
    await editor.addAttendee("bob@example.org");
    invitationRoute.mockRejectedValueOnce(new Error("hors service"));
    await editor.refreshInvitationRoute();
    expect(editor.invitationsByServer).toBe(false);
  });
});

describe("créneau proposé", () => {
  it("règle le début et la fin de la réunion, au fuseau de l'utilisateur", () => {
    const { editor } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    editor.form.zone = "America/New_York";
    editor.form.endZone = "America/New_York";
    editor.setSlot({ start: "2026-12-08T14:30:00", end: "2026-12-08T15:30:00" });
    expect(editor.form).toMatchObject({
      allDay: false,
      startDate: "2026-12-08",
      startTime: "14:30",
      endDate: "2026-12-08",
      endTime: "15:30",
      zone: "Europe/Paris",
      endZone: "Europe/Paris",
    });
  });
});

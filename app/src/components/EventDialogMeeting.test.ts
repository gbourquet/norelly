// Dialogue d'un événement, réunion : champ « Participants » avec
// suggestions, compte qui envoie les invitations (montré dès le premier
// invité), invitation envoyée à l'enregistrement ; participants d'une
// invitation reçue en lecture seule.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import EventDialog from "./EventDialog.svelte";
import { EventEditorState, type EventEditorApi } from "../lib/event-editor.svelte";
import type {
  AccountDto,
  CalendarDto,
  CalendarEventDto,
  EventDraftDto,
  MeetingDto,
  RecipientDto,
} from "../lib/ipc/api";

const calendars: CalendarDto[] = [
  {
    id: 2,
    name: "Agenda",
    color: { background: "#3366cc", text: "#ffffff" },
    visible: true,
    primary: true,
    owner: { kind: "account", account: 7 },
    read_only: false,
  },
];
const accounts = [
  { id: 7, address: "alice@example.com" },
  { id: 8, address: "alice@travail.example" },
] as AccountDto[];

const received: CalendarEventDto = {
  calendar: 2,
  uid: "recue@example.com",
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
  organizer: { name: "Carol", address: "carol@example.net" },
  organizer_account: null,
  attendees: [{ name: "", address: "alice@example.com", response: "needs_action" }],
};

function setup(event: CalendarEventDto = received) {
  const api = {
    createCalendarEvent: vi.fn<
      (
        c: number,
        d: EventDraftDto,
        meeting?: MeetingDto | null,
      ) => Promise<{
        calendar: number;
        uid: string;
      }>
    >(async (calendar) => ({ calendar, uid: "new@norelly" })),
    getCalendarEvent: vi.fn(async () => event),
    updateCalendarEvent: vi.fn(async (_c: number, uid: string, target: number) => ({
      calendar: target,
      uid,
    })),
    deleteCalendarEvent: vi.fn(async () => undefined),
    getCalendarOccurrence: vi.fn(async () => event),
    updateCalendarOccurrence: vi.fn(
      async (_c: number, uid: string, _choice: unknown, target: number) => ({
        calendar: target,
        uid,
      }),
    ),
    deleteCalendarOccurrence: vi.fn(async () => undefined),
    openExternal: vi.fn(async () => undefined),
  } satisfies EventEditorApi;
  const people = {
    parseRecipient: vi.fn(async (raw: string): Promise<RecipientDto> => ({
      name: "",
      address: raw.trim(),
    })),
    suggestContacts: vi.fn(async () => [
      { name: "Bob", address: "bob@example.org", contact: null },
    ]),
  };
  const editor = new EventEditorState(api, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => 2,
    onSaved: async () => undefined,
    meeting: { api: people, defaultSender: () => 7, locale: () => "fr" },
  });
  render(EventDialog, { editor, calendars, accounts, zone: "Europe/Paris", locale: "fr" });
  return { api, people, editor };
}

describe("dialogue d'un événement : réunion", () => {
  it("« Participants » est présenté comme les autres champs : libellé au-dessus", async () => {
    const { editor } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    await screen.findByRole("dialog", { name: "Nouvel événement" });
    // La colonne étroite du libellé de la rédaction (« À », « Cc »)
    // tronquerait « Participants » sous la saisie.
    const guests = screen.getByRole("combobox", { name: "Participants" });
    expect(guests.closest(".field")?.classList.contains("stacked")).toBe(true);
  });

  it("un invité saisi fait apparaître le compte qui envoie les invitations", async () => {
    const { api, editor } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    await screen.findByRole("dialog", { name: "Nouvel événement" });
    expect(screen.queryByRole("combobox", { name: "Envoyer les invitations depuis" })).toBeNull();

    const guests = screen.getByRole("combobox", { name: "Participants" });
    await fireEvent.input(guests, { target: { value: "bob@example.org" } });
    await fireEvent.keyDown(guests, { key: "Enter" });
    await screen.findByText("bob@example.org");
    const sender = screen.getByRole("combobox", {
      name: "Envoyer les invitations depuis",
    }) as HTMLSelectElement;
    expect(sender.value).toBe("7");
    expect(
      screen.getByText(
        "Chaque nouveau participant recevra une invitation par mail à l'enregistrement.",
      ),
    ).toBeInTheDocument();

    await fireEvent.change(sender, { target: { value: "8" } });
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(api.createCalendarEvent).toHaveBeenCalledTimes(1));
    expect(api.createCalendarEvent.mock.calls[0]?.[2]).toMatchObject({
      account: 8,
      attendees: [{ name: "", address: "bob@example.org" }],
    });
  });

  it("les suggestions viennent du compte qui envoie", async () => {
    const { people, editor } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    await screen.findByRole("dialog", { name: "Nouvel événement" });
    const guests = screen.getByRole("combobox", { name: "Participants" });
    await fireEvent.focus(guests);
    await fireEvent.input(guests, { target: { value: "bo" } });
    await waitFor(() => expect(people.suggestContacts).toHaveBeenCalledWith(7, "bo"));
    expect(await screen.findByRole("option", { name: /Bob/ })).toBeInTheDocument();
  });

  it("invitation reçue : organisateur et participants en lecture seule", async () => {
    const { editor } = setup();
    await editor.show(2, "recue@example.com");
    editor.edit();
    await screen.findByRole("dialog", { name: "Modifier l'événement" });
    expect(screen.queryByRole("combobox", { name: "Participants" })).toBeNull();
    expect(
      screen.getByText("Réunion organisée par Carol : ses participants ne se modifient pas ici."),
    ).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Participants" })).toHaveTextContent(
      "alice@example.com",
    );
  });
});

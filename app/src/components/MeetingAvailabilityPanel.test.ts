// Disponibilités dans le dialogue d'une réunion : bouton « Trouver un
// créneau » visible dès le premier invité, bandeau par personne, avis
// quand le serveur ne donne pas les disponibilités, créneau proposé qui
// règle l'horaire au clic.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import EventDialog from "./EventDialog.svelte";
import { EventEditorState, type EventEditorApi } from "../lib/event-editor.svelte";
import { MeetingAvailability } from "../lib/meeting-availability.svelte";
import type { AccountDto, AvailabilityDto, CalendarDto } from "../lib/ipc/api";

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
const accounts = [{ id: 7, address: "alice@example.com" }] as AccountDto[];

const answer: AvailabilityDto = {
  own: [{ start: "2026-12-07T09:00:00", end: "2026-12-07T10:00:00" }],
  own_incomplete: false,
  attendees: [{ address: "bob@example.org", busy: null }],
  source: "not_linked",
  free: [],
  suggestions: [{ start: "2026-12-08T14:00:00", end: "2026-12-08T15:00:00" }],
};

function setup() {
  const api = {
    createCalendarEvent: vi.fn(async (calendar: number) => ({ calendar, uid: "n@norelly" })),
    getCalendarEvent: vi.fn(),
    updateCalendarEvent: vi.fn(),
    deleteCalendarEvent: vi.fn(),
    getCalendarOccurrence: vi.fn(),
    updateCalendarOccurrence: vi.fn(),
    deleteCalendarOccurrence: vi.fn(),
    openExternal: vi.fn(),
  } as unknown as EventEditorApi;
  const people = {
    parseRecipient: vi.fn(async (raw: string) => ({ name: "Bob", address: raw.trim() })),
    suggestContacts: vi.fn(async () => []),
  };
  const editor = new EventEditorState(api, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => 2,
    onSaved: async () => undefined,
    meeting: { api: people, defaultSender: () => 7, locale: () => "fr" },
  });
  const calendarAvailability = vi.fn(async () => answer);
  const availability = new MeetingAvailability({ calendarAvailability }, () => "Europe/Paris");
  render(EventDialog, {
    editor,
    calendars,
    accounts,
    zone: "Europe/Paris",
    locale: "fr",
    availability,
  });
  return { editor, calendarAvailability };
}

describe("disponibilités dans le dialogue d'une réunion", () => {
  it("trouver un créneau, puis le choisir", async () => {
    const { editor, calendarAvailability } = setup();
    editor.newEvent("2026-12-07", 9 * 60);
    await screen.findByRole("dialog", { name: "Nouvel événement" });
    expect(screen.queryByRole("button", { name: "Trouver un créneau" })).toBeNull();

    const guests = screen.getByRole("combobox", { name: "Participants" });
    await fireEvent.input(guests, { target: { value: "bob@example.org" } });
    await fireEvent.keyDown(guests, { key: "Enter" });
    await fireEvent.click(await screen.findByRole("button", { name: "Trouver un créneau" }));

    await waitFor(() => expect(calendarAvailability).toHaveBeenCalledTimes(1));
    expect(calendarAvailability).toHaveBeenCalledWith(
      expect.objectContaining({ account: 7, attendees: ["bob@example.org"], minutes: 60 }),
    );
    await screen.findByText("Vous");
    // Infobulle : l'adresse seule, jamais le nom (reçu, il pourrait imiter
    // une autre adresse).
    expect(screen.getByText("Bob", { selector: ".who" })).toHaveAttribute(
      "title",
      "bob@example.org",
    );
    expect(screen.getByText("Vous", { selector: ".who" })).toHaveAttribute("title", "Vous");
    expect(screen.getByText("inconnues")).toBeInTheDocument();
    expect(screen.getByText(/L'agenda en ligne de ce compte n'est pas relié/)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /8 décembre/ }));
    expect(editor.form).toMatchObject({
      startDate: "2026-12-08",
      startTime: "14:00",
      endDate: "2026-12-08",
      endTime: "15:00",
    });
  });
});

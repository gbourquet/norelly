// Planning de l'agenda : les prochains événements jour par jour
// (« mardi 1er décembre », l'année seulement hors de l'année en cours),
// aujourd'hui mis en évidence, heures ou « Journée entière » ou jours
// couverts, couleur de l'agenda, titre, lieu ; « Afficher la suite »,
// fin du planning, planning vide.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import CalendarPlanning from "./CalendarPlanning.svelte";
import { CalendarState, type CalendarApi } from "../lib/calendar.svelte";
import type { CalendarDto, CalendarOccurrence, CalendarPlanning as Page } from "../lib/ipc/api";

/** Mardi 1er décembre 2026, 10 h 30. */
const clock = () => new Date(2026, 11, 1, 10, 30);

const occurrence = (
  uid: string,
  start: string,
  end: string,
  extra: Partial<CalendarOccurrence> = {},
): CalendarOccurrence => ({
  calendar: 1,
  uid,
  recurrence_id: null,
  title: uid,
  location: "",
  start,
  end,
  all_day: false,
  truncated: false,
  pending: false,
  ...extra,
});

const work: CalendarDto = {
  id: 1,
  name: "Travail",
  color: { background: "#2e8540", text: "#ffffff" },
  visible: true,
  primary: true,
  owner: { kind: "this_computer" },
  read_only: false,
};

const page = (occurrences: CalendarOccurrence[], next: string | null = null): Page => ({
  occurrences,
  failed: [],
  next,
});

function fakeApi(pages: Page[]) {
  const queue = [...pages];
  return {
    listCalendars: vi.fn(async () => [work]),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(async () => ({ occurrences: [], failed: [] })),
    readCalendarPlanning: vi.fn(async () => queue.shift() ?? page([])),
  } satisfies CalendarApi;
}

async function show(pages: Page[], onOpen: (o: CalendarOccurrence) => void = () => undefined) {
  const api = fakeApi(pages);
  const calendar = new CalendarState(api, {
    clock,
    zone: () => "Europe/Paris",
    locale: () => "fr",
    storage: { getItem: () => null, setItem: () => undefined },
  });
  calendar.calendars = [work];
  await calendar.setView("agenda");
  render(CalendarPlanning, { calendar, onOpen });
  return { api, calendar };
}

/** Événements d'un jour, par le titre de ce jour. */
const eventsOf = (day: string) => screen.getByRole("list", { name: `Événements du ${day}` });

describe("planning", () => {
  it("liste les jours qui ont des événements, avec leur date en toutes lettres", async () => {
    await show([
      page([
        occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:00:00"),
        occurrence("Dentiste", "2026-12-03T09:00:00", "2026-12-03T09:30:00"),
        occurrence("Nouvel an", "2027-01-01T00:00:00", "2027-01-02T00:00:00", { all_day: true }),
      ]),
    ]);
    const days = screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent?.trim());
    // L'année n'est écrite que pour un jour d'une autre année.
    expect(days).toEqual(["mardi 1er décembre", "jeudi 3 décembre", "vendredi 1er janvier 2027"]);
    expect(within(eventsOf("jeudi 3 décembre")).getByText("Dentiste")).toBeTruthy();
  });

  it("met aujourd'hui en évidence", async () => {
    await show([
      page([
        occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:00:00"),
        occurrence("Dentiste", "2026-12-03T09:00:00", "2026-12-03T09:30:00"),
      ]),
    ]);
    expect(screen.getByText("mardi 1er décembre")).toHaveAttribute("aria-current", "date");
    expect(screen.getByText("jeudi 3 décembre")).not.toHaveAttribute("aria-current");
  });

  it("écrit les heures, la couleur de l'agenda, le titre et le lieu", async () => {
    await show([
      page([
        occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:30:00", {
          location: "Salle B",
        }),
        occurrence("Inconnu", "2026-12-01T16:00:00", "2026-12-01T17:00:00", { calendar: 99 }),
      ]),
    ]);
    const [first, second] = within(eventsOf("mardi 1er décembre")).getAllByRole("listitem");
    expect(first).toHaveTextContent("14:00 – 15:30");
    expect(first).toHaveTextContent("Réunion");
    expect(first).toHaveTextContent("Salle B");
    expect((first?.querySelector(".dot") as HTMLElement).style.background).toBe("rgb(46, 133, 64)");
    expect(second?.querySelector(".place")).toBeNull();
    // Agenda inconnu : la couleur d'accent.
    expect((second?.querySelector(".dot") as HTMLElement).style.background).toBe(
      "var(--color-accent)",
    );
  });

  it("dit « Journée entière » ou les jours couverts", async () => {
    await show([
      page([
        occurrence("Congé", "2026-12-02T00:00:00", "2026-12-05T00:00:00", { all_day: true }),
        occurrence("Férié", "2026-12-08T00:00:00", "2026-12-09T00:00:00", { all_day: true }),
        occurrence("Voyage", "2026-12-10T08:00:00", "2026-12-11T18:00:00"),
      ]),
    ]);
    expect(within(eventsOf("mercredi 2 décembre")).getByRole("listitem")).toHaveTextContent(
      "du 2 déc. au 4 déc.",
    );
    expect(within(eventsOf("mardi 8 décembre")).getByRole("listitem")).toHaveTextContent(
      "Journée entière",
    );
    expect(within(eventsOf("jeudi 10 décembre")).getByRole("listitem")).toHaveTextContent(
      "du 10 déc. 8:00 au 11 déc. 18:00",
    );
  });

  it("affiche le texte d'un événement échappé, et un titre à défaut", async () => {
    await show([
      page([
        occurrence("a", "2026-12-01T14:00:00", "2026-12-01T15:00:00", { title: "<i>x</i>" }),
        occurrence("b", "2026-12-01T16:00:00", "2026-12-01T17:00:00", { title: " " }),
      ]),
    ]);
    const list = eventsOf("mardi 1er décembre");
    expect(within(list).getByText("<i>x</i>")).toBeTruthy();
    expect(list.querySelector("i")).toBeNull();
    expect(within(list).getByText("(Sans titre)")).toBeTruthy();
  });

  it("« Afficher la suite » lit la page suivante et l'ajoute à la liste", async () => {
    const { api } = await show([
      page([occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:00:00")], "curseur"),
      page([occurrence("Dentiste", "2026-12-03T09:00:00", "2026-12-03T09:30:00")]),
    ]);
    expect(screen.queryByText("Dentiste")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Afficher la suite" }));
    await waitFor(() =>
      expect(api.readCalendarPlanning).toHaveBeenLastCalledWith(
        { year: 2026, month: 12, day: 1 },
        "curseur",
        "Europe/Paris",
        50,
      ),
    );
    expect(await screen.findByText("Dentiste")).toBeTruthy();
    expect(screen.getByText("Réunion")).toBeTruthy();
    // Dernière page : le bouton laisse place à la fin du planning.
    expect(screen.queryByRole("button", { name: "Afficher la suite" })).toBeNull();
    expect(screen.getByText("Aucun autre événement dans l'année qui suit.")).toBeTruthy();
  });

  it("dit pendant la lecture que la liste se charge", async () => {
    let release: (p: Page) => void = () => undefined;
    const { api, calendar } = await show([
      page([occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:00:00")], "curseur"),
    ]);
    api.readCalendarPlanning.mockImplementationOnce(
      () => new Promise<Page>((resolve) => (release = resolve)),
    );
    await fireEvent.click(screen.getByRole("button", { name: "Afficher la suite" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Chargement…");
    expect(screen.getByText("Réunion").closest("[aria-busy]")).toHaveAttribute("aria-busy", "true");
    release(page([]));
    await waitFor(() => expect(calendar.loading).toBe(false));
    expect(screen.getByText("Aucun autre événement dans l'année qui suit.")).toBeTruthy();
  });

  it("dit qu'il n'y a aucun événement à venir", async () => {
    await show([page([])]);
    expect(screen.queryByRole("list", { name: "Prochains événements" })).toBeNull();
    expect(screen.getByText("Aucun événement à venir.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Afficher la suite" })).toBeNull();
  });

  it("lit la suite quand le bas de la liste devient visible", async () => {
    let notify: (entries: { isIntersecting: boolean }[]) => void = () => undefined;
    const observe = vi.fn();
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(callback: typeof notify) {
          notify = callback;
        }
        observe = observe;
        disconnect(): void {}
      },
    );
    try {
      const { api } = await show([
        page([occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:00:00")], "curseur"),
        page([occurrence("Dentiste", "2026-12-03T09:00:00", "2026-12-03T09:30:00")]),
      ]);
      expect(observe).toHaveBeenCalled();
      notify([{ isIntersecting: false }]);
      expect(api.readCalendarPlanning).toHaveBeenCalledTimes(1);
      notify([{ isIntersecting: true }]);
      expect(await screen.findByText("Dentiste")).toBeTruthy();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("un clic sur un événement ouvre sa fiche, occurrence comprise", async () => {
    const onOpen = vi.fn();
    const weekly = occurrence("Point", "2026-12-03T09:00:00", "2026-12-03T10:00:00", {
      recurrence_id: { kind: "floating", local: "2026-12-03T09:00:00" },
      location: "Salle B",
    });
    const leave = occurrence("Congé", "2026-12-08T00:00:00", "2026-12-09T00:00:00", {
      all_day: true,
    });
    const { calendar } = await show([page([weekly, leave])], onOpen);
    await fireEvent.click(
      within(eventsOf("jeudi 3 décembre")).getByRole("button", {
        name: "Ouvrir l'événement : Point, jeudi 3 décembre, 9:00 – 10:00, Salle B",
      }),
    );
    expect(onOpen).toHaveBeenCalledWith(weekly);
    await fireEvent.click(
      screen.getByRole("button", {
        name: "Ouvrir l'événement : Congé, mardi 8 décembre, Journée entière",
      }),
    );
    expect(onOpen).toHaveBeenLastCalledWith(leave);
    expect(calendar.view).toBe("agenda");
  });

  it("une invitation en attente de réponse est signalée, hachurée", async () => {
    const invited = occurrence("Revue", "2026-12-03T09:00:00", "2026-12-03T10:00:00", {
      pending: true,
    });
    await show([page([invited])]);
    const button = within(eventsOf("jeudi 3 décembre")).getByRole("button", {
      name: "Ouvrir l'événement : Revue (invitation en attente de réponse), jeudi 3 décembre, 9:00 – 10:00",
    });
    expect(button.classList.contains("pending")).toBe(true);
  });
});

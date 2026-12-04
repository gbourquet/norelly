// Résultats de la recherche dans l'agenda : à venir puis passés, chacun
// avec sa date complète, la couleur et le nom de son agenda, son titre et
// son lieu ; aucun résultat, erreur, « Afficher la suite », Échap ; un
// clic sur un résultat le transmet (la vue ouvre alors son jour).
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import CalendarSearchResults from "./CalendarSearchResults.svelte";
import { CalendarState, type CalendarApi } from "../lib/calendar.svelte";
import { CalendarSearchState } from "../lib/calendar-search.svelte";
import { IpcFailure } from "../lib/errors";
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

const calendarApi = {
  listCalendars: vi.fn(async () => [work]),
  ensurePrimaryCalendars: vi.fn(async () => 0),
  readCalendarPeriod: vi.fn(async () => ({ occurrences: [], failed: [] })),
  readCalendarPlanning: vi.fn(async () => page([])),
} satisfies CalendarApi;

async function show(pages: (Page | Error)[]) {
  const queue = [...pages];
  const api = {
    searchCalendarEvents: vi.fn(async () => {
      const next = queue.shift() ?? page([]);
      if (next instanceof Error) throw next;
      return next;
    }),
  };
  const calendar = new CalendarState(calendarApi, {
    clock,
    zone: () => "Europe/Paris",
    locale: () => "fr",
    storage: { getItem: () => null, setItem: () => undefined },
  });
  calendar.calendars = [work];
  const search = new CalendarSearchState(api, () => "Europe/Paris");
  search.query = "réunion";
  await search.submit();
  const onPick = vi.fn();
  const onClose = vi.fn();
  render(CalendarSearchResults, { calendar, search, onPick, onClose });
  const results = screen.getByRole("region", { name: "Événements trouvés" });
  return { api, search, onPick, onClose, results };
}

describe("résultats de la recherche dans l'agenda", () => {
  it("range les résultats à venir puis passés", async () => {
    const { results } = await show([
      page([
        // En cours à 10 h 30 : à venir.
        occurrence("En cours", "2026-12-01T10:00:00", "2026-12-01T11:00:00"),
        occurrence("Bientôt", "2026-12-03T09:00:00", "2026-12-03T10:00:00"),
        occurrence("Hier", "2026-11-30T09:00:00", "2026-11-30T10:00:00"),
      ]),
    ]);
    const headings = within(results)
      .getAllByRole("heading")
      .map((h) => h.textContent?.trim());
    expect(headings).toEqual(["À venir", "Passés"]);
    const [upcoming, past] = within(results).getAllByRole("list");
    expect(
      within(upcoming as HTMLElement)
        .getAllByRole("button")
        .map((b) => b.title),
    ).toEqual(["En cours", "Bientôt"]);
    expect(
      within(past as HTMLElement)
        .getAllByRole("button")
        .map((b) => b.title),
    ).toEqual(["Hier"]);
  });

  it("montre la date complète, la couleur, le titre, le lieu et le nom de l'agenda", async () => {
    await show([
      page([
        occurrence("Réunion", "2026-12-03T09:00:00", "2026-12-03T10:00:00", {
          location: "Salle B",
        }),
      ]),
    ]);
    const result = screen.getByRole("button", {
      name: "Réunion, jeu. 3 déc. 2026 9:00, Travail : ouvrir la journée",
    });
    expect(result).toHaveTextContent("jeu. 3 déc. 2026 9:00");
    expect(result).toHaveTextContent("Salle B");
    expect(result).toHaveTextContent("Travail");
    expect((result.querySelector(".dot") as HTMLElement).style.background).toBe("rgb(46, 133, 64)");
  });

  it("n'écrit pas d'heure pour une journée entière", async () => {
    await show([
      page([occurrence("Congé", "2027-01-04T00:00:00", "2027-01-05T00:00:00", { all_day: true })]),
    ]);
    expect(
      screen.getByRole("button", { name: "Congé, lun. 4 janv. 2027, Travail : ouvrir la journée" }),
    ).toBeTruthy();
  });

  it("un résultat d'un agenda inconnu n'a ni nom d'agenda ni lieu vide", async () => {
    await show([
      page([
        occurrence("Orphelin", "2026-12-03T09:00:00", "2026-12-03T10:00:00", {
          calendar: 99,
          title: "  ",
        }),
      ]),
    ]);
    const result = screen.getByTitle("(Sans titre)");
    expect(result).toHaveAccessibleName("(Sans titre), jeu. 3 déc. 2026 9:00 : ouvrir la journée");
    expect(result).toHaveTextContent("(Sans titre)");
    expect(result.querySelector(".owner")).toBeNull();
    expect(result.querySelector(".place")).toBeNull();
    expect((result.querySelector(".dot") as HTMLElement).style.background).toBe(
      "var(--color-accent)",
    );
  });

  it("affiche le texte d'un résultat échappé", async () => {
    await show([
      page([
        occurrence("<img src=x>", "2026-12-03T09:00:00", "2026-12-03T10:00:00", {
          location: "<b>ici</b>",
        }),
      ]),
    ]);
    const result = screen.getByTitle("<img src=x>");
    expect(result).toHaveTextContent("<img src=x>");
    expect(result).toHaveTextContent("<b>ici</b>");
    expect(result.querySelector("img, b")).toBeNull();
  });

  it("un clic sur un résultat le transmet", async () => {
    const reunion = occurrence("Réunion", "2026-12-03T09:00:00", "2026-12-03T10:00:00");
    const { onPick } = await show([page([reunion])]);
    await fireEvent.click(screen.getByTitle("Réunion"));
    expect(onPick).toHaveBeenCalledWith(reunion);
  });

  it("dit qu'aucun événement n'a été trouvé", async () => {
    await show([page([])]);
    expect(screen.getByRole("status")).toHaveTextContent("Aucun événement trouvé.");
    expect(screen.queryByRole("heading")).toBeNull();
  });

  it("affiche l'erreur de la recherche", async () => {
    await show([new IpcFailure("invalid_input", "query")]);
    expect(screen.getByRole("alert").textContent?.trim()).not.toBe("");
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("« Afficher la suite » lit la page suivante", async () => {
    const { api } = await show([
      page([occurrence("Un", "2026-12-03T09:00:00", "2026-12-03T10:00:00")], "curseur"),
      page([occurrence("Deux", "2026-12-04T09:00:00", "2026-12-04T10:00:00")]),
    ]);
    await fireEvent.click(screen.getByRole("button", { name: "Afficher la suite" }));
    expect(await screen.findByTitle("Deux")).toBeTruthy();
    expect(api.searchCalendarEvents).toHaveBeenLastCalledWith(
      "réunion",
      "Europe/Paris",
      "curseur",
      30,
    );
    expect(screen.queryByRole("button", { name: "Afficher la suite" })).toBeNull();
  });

  it("lit la suite en arrivant au bas de la liste", async () => {
    const { results } = await show([
      page([occurrence("Un", "2026-12-03T09:00:00", "2026-12-03T10:00:00")], "curseur"),
      page([occurrence("Deux", "2026-12-04T09:00:00", "2026-12-04T10:00:00")]),
    ]);
    Object.defineProperty(results, "scrollHeight", { configurable: true, value: 2000 });
    Object.defineProperty(results, "clientHeight", { configurable: true, value: 500 });
    results.scrollTop = 0;
    await fireEvent.scroll(results);
    expect(screen.queryByTitle("Deux")).toBeNull();
    results.scrollTop = 1400;
    await fireEvent.scroll(results);
    expect(await screen.findByTitle("Deux")).toBeTruthy();
  });

  it("Échap dans la liste referme la recherche, les autres touches non", async () => {
    const { onClose } = await show([
      page([occurrence("Un", "2026-12-03T09:00:00", "2026-12-03T10:00:00")]),
    ]);
    const result = screen.getByTitle("Un");
    await fireEvent.keyDown(result, { key: "Enter" });
    expect(onClose).not.toHaveBeenCalled();
    await fireEvent.keyDown(result, { key: "Escape" });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });
});

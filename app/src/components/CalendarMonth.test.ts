// Vue mois de l'agenda : six semaines, premier jour selon la langue, jours
// des mois voisins grisés, aujourd'hui repéré, événements (barres pour les
// journées entières et les longs événements, heure et titre pour les
// autres), « +N autres » quand un jour déborde ; un clic sur un numéro de
// jour ou sur « +N autres » ouvre ce jour dans la vue jour.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import CalendarMonth from "./CalendarMonth.svelte";
import { CalendarState, type CalendarApi } from "../lib/calendar.svelte";
import type { CalendarDto, CalendarOccurrence } from "../lib/ipc/api";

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

function fakeApi() {
  return {
    listCalendars: vi.fn(async () => [work]),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(async () => ({ occurrences: [], failed: [] })),
    readCalendarPlanning: vi.fn(async () => ({ occurrences: [], failed: [], next: null })),
  } satisfies CalendarApi;
}

function show(
  occurrences: CalendarOccurrence[] = [],
  locale = "fr",
  onOpen: (o: CalendarOccurrence) => void = () => undefined,
) {
  const api = fakeApi();
  const calendar = new CalendarState(api, {
    clock,
    zone: () => "Europe/Paris",
    locale: () => locale,
    storage: { getItem: () => "month", setItem: () => undefined },
  });
  calendar.calendars = [work];
  calendar.occurrences = occurrences;
  const view = render(CalendarMonth, { calendar, onOpen });
  return { api, calendar, ...view };
}

/** Événement de la grille (élément de liste), par l'infobulle de son bouton. */
const event = (name: string) => screen.getByTitle(name).closest("li") as HTMLElement;

describe("vue mois", () => {
  it("annonce un événement une seule fois, par son bouton", () => {
    show([occurrence("Point", "2026-12-03T09:00:00", "2026-12-03T10:00:00")]);
    expect(screen.queryAllByRole("listitem", { name: /Point/ })).toHaveLength(0);
    expect(screen.getAllByRole("button", { name: /^Ouvrir l'événement : Point/ })).toHaveLength(1);
  });

  it("montre six semaines complètes, du lundi en français", () => {
    const { container } = show();
    const days = screen.getAllByRole("button", { name: /^Ouvrir le / });
    expect(days).toHaveLength(42);
    // Décembre 2026 commence un mardi : la grille part du lundi 30 novembre.
    expect(days[0]).toHaveAccessibleName("Ouvrir le lundi 30 novembre 2026");
    expect(days[41]).toHaveAccessibleName("Ouvrir le dimanche 10 janvier 2027");
    const weekdays = [...container.querySelectorAll(".weekday")].map((w) => w.textContent);
    expect(weekdays).toEqual(["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."]);
  });

  it("commence la semaine le dimanche en anglais", () => {
    const { container } = show([], "en");
    const days = screen.getAllByRole("button", { name: /^Ouvrir le / });
    expect(days[0]).toHaveAccessibleName("Ouvrir le Sunday, November 29, 2026");
    expect(container.querySelector(".weekday")?.textContent).toBe("Sun");
  });

  it("grise les jours des mois voisins et repère aujourd'hui", () => {
    const { container } = show();
    const outside = [...container.querySelectorAll(".cell.outside")];
    // Le 30 novembre et du 1er au 10 janvier.
    expect(outside).toHaveLength(11);
    const today = screen.getByRole("button", { name: "Ouvrir le mardi 1er décembre 2026" });
    expect(today).toHaveAttribute("aria-current", "date");
    expect(today).toHaveTextContent("1");
    expect(
      screen.getByRole("button", { name: "Ouvrir le mercredi 2 décembre 2026" }),
    ).not.toHaveAttribute("aria-current");
    expect(container.querySelectorAll(".cell.today")).toHaveLength(1);
  });

  it("écrit un événement avec son heure de début, son titre et son lieu", () => {
    show([
      occurrence("Réunion", "2026-12-03T09:00:00", "2026-12-03T10:30:00", { location: "Salle B" }),
    ]);
    const item = event("Réunion, 9:00 – 10:30, Salle B");
    expect(item).toHaveTextContent("9:00");
    expect(item).toHaveTextContent("Réunion");
    expect(item).not.toHaveClass("bar");
    expect(item.style.getPropertyValue("--event-bg")).toBe("#2e8540");
  });

  it("dessine une journée entière et un long événement en barres", () => {
    show([
      occurrence("Congé", "2026-12-08T00:00:00", "2026-12-09T00:00:00", { all_day: true }),
      occurrence("Congrès", "2026-12-15T00:00:00", "2026-12-18T00:00:00", { all_day: true }),
    ]);
    const day = event("Congé, Journée entière");
    expect(day).toHaveClass("bar");
    // Pas d'heure dans une barre.
    expect(day.textContent?.trim()).toBe("Congé");
    const long = event("Congrès, du 15 décembre au 17 décembre");
    expect(long).toHaveClass("bar");
    expect(long.style.gridColumn).toBe("2 / 5");
  });

  it("coupe une barre qui passe d'une semaine à l'autre", () => {
    show([occurrence("Voyage", "2026-12-12T08:00:00", "2026-12-15T20:00:00")]);
    const parts = screen
      .getAllByTitle("Voyage, du 12 décembre au 15 décembre")
      .map((b) => b.closest("li") as HTMLElement);
    expect(parts).toHaveLength(2);
    expect(parts[0]).toHaveClass("bar", "ends-after");
    expect(parts[0]).not.toHaveClass("starts-before");
    expect(parts[1]).toHaveClass("bar", "starts-before");
    expect(parts[1]).not.toHaveClass("ends-after");
  });

  it("donne un titre à un événement sans titre et affiche le texte échappé", () => {
    show([
      occurrence("a", "2026-12-04T08:00:00", "2026-12-04T09:00:00", { title: "  " }),
      occurrence("b", "2026-12-04T10:00:00", "2026-12-04T11:00:00", {
        title: "<b>gras</b>",
        calendar: 99,
      }),
    ]);
    expect(event("(Sans titre), 8:00 – 9:00")).toHaveTextContent("(Sans titre)");
    const escaped = event("<b>gras</b>, 10:00 – 11:00");
    expect(escaped).toHaveTextContent("<b>gras</b>");
    expect(escaped.querySelector("b")).toBeNull();
    // Agenda inconnu : la couleur d'accent.
    expect(escaped.style.getPropertyValue("--event-bg")).toBe("var(--color-accent)");
  });

  it("un clic sur le numéro d'un jour l'ouvre dans la vue jour", async () => {
    const { api, calendar } = show();
    await fireEvent.click(screen.getByRole("button", { name: "Ouvrir le jeudi 3 décembre 2026" }));
    expect(calendar.view).toBe("day");
    expect(calendar.anchor).toBe("2026-12-03");
    await waitFor(() => expect(api.readCalendarPeriod).toHaveBeenCalled());
  });

  it("résume en « +N autres » ce qui ne tient pas, et l'ouvre au clic", async () => {
    // Sans mesure (jsdom), trois lignes par semaine : la dernière sert à
    // « +N autres » quand un jour déborde.
    const busy = ["08", "09", "10", "11"].map((h) =>
      occurrence(`Rdv ${h}`, `2026-12-03T${h}:00:00`, `2026-12-03T${h}:30:00`),
    );
    const { calendar } = show(busy);
    const week = event("Rdv 08, 8:00 – 8:30").closest("ul") as HTMLElement;
    expect(within(week).getAllByTitle(/^Rdv /)).toHaveLength(2);
    expect(screen.queryByTitle(/^Rdv 10/)).toBeNull();
    const more = screen.getByRole("button", {
      name: "2 autre(s) événement(s) le jeudi 3 décembre 2026 : ouvrir la journée",
    });
    expect(more).toHaveTextContent("+2 autre(s)");
    await fireEvent.click(more);
    expect(calendar.view).toBe("day");
    expect(calendar.anchor).toBe("2026-12-03");
  });

  it("n'affiche pas « +N autres » quand tout tient", () => {
    show([occurrence("Seul", "2026-12-03T08:00:00", "2026-12-03T09:00:00")]);
    expect(screen.queryByRole("button", { name: /autre\(s\) événement\(s\)/ })).toBeNull();
  });

  it("un clic sur un événement ouvre sa fiche, occurrence comprise", async () => {
    const onOpen = vi.fn();
    const weekly = occurrence("Point", "2026-12-03T09:00:00", "2026-12-03T10:00:00", {
      recurrence_id: { kind: "floating", local: "2026-12-03T09:00:00" },
      location: "Salle B",
    });
    const { calendar } = show([weekly], "fr", onOpen);
    const button = within(event("Point, 9:00 – 10:00, Salle B")).getByRole("button", {
      name: "Ouvrir l'événement : Point, jeudi 3 décembre 2026, 9:00 – 10:00, Salle B",
    });
    await fireEvent.click(button);
    expect(onOpen).toHaveBeenCalledWith(weekly);
    // La vue ne change pas : c'est la fiche qui s'ouvre.
    expect(calendar.view).toBe("month");
  });

  it("une barre s'ouvre aussi, avec ses jours dans le libellé", async () => {
    const onOpen = vi.fn();
    const leave = occurrence("Congé", "2026-12-08T00:00:00", "2026-12-09T00:00:00", {
      all_day: true,
    });
    const trip = occurrence("Congrès", "2026-12-15T00:00:00", "2026-12-18T00:00:00", {
      all_day: true,
    });
    show([leave, trip], "fr", onOpen);
    await fireEvent.click(
      screen.getByRole("button", {
        name: "Ouvrir l'événement : Congé, mardi 8 décembre 2026, Journée entière",
      }),
    );
    expect(onOpen).toHaveBeenLastCalledWith(leave);
    await fireEvent.click(
      screen.getByRole("button", {
        name: "Ouvrir l'événement : Congrès, du 15 décembre au 17 décembre",
      }),
    );
    expect(onOpen).toHaveBeenLastCalledWith(trip);
  });
});

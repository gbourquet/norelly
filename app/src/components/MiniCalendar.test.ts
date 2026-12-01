// Mini-calendrier du panneau de navigation : mois affiché, premier jour de
// la semaine selon la langue, aujourd'hui marqué, jours de la période
// affichée, mois précédent et suivant sans changer la période, clic sur un
// jour pour y aller, libellés accessibles.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import MiniCalendar from "./MiniCalendar.svelte";
import { CalendarState, type CalendarApi } from "../lib/calendar.svelte";

/** Mardi 1er décembre 2026, 10 h 30. */
const clock = () => new Date(2026, 11, 1, 10, 30);

function fakeApi(): CalendarApi {
  return {
    listCalendars: vi.fn(async () => []),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(async () => ({ occurrences: [], failed: [] })),
    readCalendarPlanning: vi.fn(async () => ({ occurrences: [], failed: [], next: null })),
  };
}

function show(locale = "fr") {
  const calendar = new CalendarState(fakeApi(), {
    clock,
    zone: () => "Europe/Paris",
    locale: () => locale,
    storage: { getItem: () => null, setItem: () => undefined },
  });
  const onPick = vi.fn();
  render(MiniCalendar, { calendar, onPick });
  return { calendar, onPick };
}

const region = () => screen.getByRole("region", { name: "Choisir une date" });
const dayButton = (label: string) => screen.getByRole("button", { name: `Aller au ${label}` });

describe("mini-calendrier", () => {
  it("affiche le mois d'aujourd'hui, semaines commençant le lundi en français", () => {
    show();
    expect(within(region()).getByRole("heading", { name: "décembre 2026" })).toBeTruthy();
    const heads = within(region()).getAllByRole("columnheader");
    expect(heads).toHaveLength(7);
    expect(heads[0]?.querySelector("abbr")?.getAttribute("title")).toBe("lundi");
    expect(heads[6]?.querySelector("abbr")?.getAttribute("title")).toBe("dimanche");
    // Six semaines complètes, chaque jour est un bouton.
    expect(within(region()).getAllByRole("button", { name: /^Aller au / }).length).toBe(42);
  });

  it("en anglais, la semaine commence le dimanche", () => {
    show("en");
    const heads = within(region()).getAllByRole("columnheader");
    expect(heads[0]?.querySelector("abbr")?.getAttribute("title")).toBe("Sunday");
    expect(within(region()).getByRole("heading", { name: "December 2026" })).toBeTruthy();
  });

  it("marque aujourd'hui, nommé « 1er » en français", () => {
    show();
    const today = dayButton("mardi 1er décembre 2026");
    expect(today.getAttribute("aria-current")).toBe("date");
    expect(today.classList.contains("today")).toBe(true);
    expect(today.textContent?.trim()).toBe("1");
    const other = dayButton("mercredi 2 décembre 2026");
    expect(other.getAttribute("aria-current")).toBeNull();
    expect(other.classList.contains("today")).toBe(false);
  });

  it("repère les jours de la période affichée et ceux d'un autre mois", () => {
    show();
    // Semaine du lundi 30 novembre au dimanche 6 décembre.
    const monday = dayButton("lundi 30 novembre 2026");
    expect(monday.classList.contains("in-period")).toBe(true);
    expect(monday.classList.contains("outside")).toBe(true);
    expect(dayButton("dimanche 6 décembre 2026").classList.contains("in-period")).toBe(true);
    const next = dayButton("lundi 7 décembre 2026");
    expect(next.classList.contains("in-period")).toBe(false);
    expect(next.classList.contains("outside")).toBe(false);
  });

  it("mois suivant et précédent changent le mois affiché, pas la période", async () => {
    const { calendar } = show();
    await fireEvent.click(screen.getByRole("button", { name: "Mois suivant" }));
    expect(within(region()).getByRole("heading", { name: "janvier 2027" })).toBeTruthy();
    expect(calendar.anchor).toBe("2026-12-01");
    await fireEvent.click(screen.getByRole("button", { name: "Mois précédent" }));
    await fireEvent.click(screen.getByRole("button", { name: "Mois précédent" }));
    expect(within(region()).getByRole("heading", { name: "novembre 2026" })).toBeTruthy();
    expect(calendar.anchor).toBe("2026-12-01");
  });

  it("un clic sur un jour demande d'y aller", async () => {
    const { onPick } = show();
    await fireEvent.click(dayButton("mardi 15 décembre 2026"));
    expect(onPick).toHaveBeenCalledWith("2026-12-15");
  });
});

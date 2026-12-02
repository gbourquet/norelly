// Recherche dans l'agenda : saisie différée, pages lues par curseur,
// réponses périmées ignorées, champ vidé, erreurs.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CalendarOccurrence, CalendarPlanning } from "./ipc/api";
import {
  CALENDAR_SEARCH_DELAY_MS,
  CALENDAR_SEARCH_PAGE,
  CalendarSearchState,
  searchSections,
  type CalendarSearchApi,
} from "./calendar-search.svelte";
import { IpcFailure } from "./errors";

const result = (n: number): CalendarOccurrence => ({
  calendar: 1,
  uid: `ev${n}@test`,
  recurrence_id: null,
  title: `Réunion ${n}`,
  location: "",
  start: `2026-12-${String(n).padStart(2, "0")}T10:00:00`,
  end: `2026-12-${String(n).padStart(2, "0")}T11:00:00`,
  all_day: false,
  truncated: false,
  pending: false,
});

type Call = { query: string; zone: string; after: string | null; limit: number };

/** Faux : `total` résultats, pages de `limit`, curseur = rang suivant. */
function fakeApi(total: number) {
  const calls: Call[] = [];
  const api: CalendarSearchApi = {
    searchCalendarEvents: vi.fn(async (query, zone, after, limit): Promise<CalendarPlanning> => {
      calls.push({ query, zone, after, limit });
      const from = after === null ? 0 : Number(after);
      const all = Array.from({ length: total }, (_, i) => result(i + 1));
      const occurrences = all.slice(from, from + limit);
      return {
        occurrences,
        failed: [],
        next: from + limit < total ? String(from + limit) : null,
      };
    }),
  };
  return { api, calls };
}

describe("recherche dans l'agenda", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("cherche après une pause de frappe, dans le fuseau de l'utilisateur", async () => {
    const { api, calls } = fakeApi(3);
    const search = new CalendarSearchState(api, () => "Europe/Paris");
    search.setQuery("réu");
    search.setQuery("réunion");
    expect(calls).toEqual([]);
    expect(search.active).toBe(false);
    await vi.advanceTimersByTimeAsync(CALENDAR_SEARCH_DELAY_MS);
    expect(calls).toEqual([
      { query: "réunion", zone: "Europe/Paris", after: null, limit: CALENDAR_SEARCH_PAGE },
    ]);
    expect(search.active).toBe(true);
    expect(search.searched).toBe(true);
    expect(search.results.map((r) => r.uid)).toEqual(["ev1@test", "ev2@test", "ev3@test"]);
    expect(search.hasMore).toBe(false);
  });

  it("Entrée cherche tout de suite ; un champ vide ne cherche rien", async () => {
    const { api, calls } = fakeApi(1);
    const search = new CalendarSearchState(api, () => "UTC");
    search.query = "   ";
    await search.submit();
    expect(calls).toEqual([]);
    expect(search.active).toBe(false);
    search.setQuery("dentiste");
    await search.submit();
    expect(calls.map((c) => c.query)).toEqual(["dentiste"]);
    await vi.advanceTimersByTimeAsync(CALENDAR_SEARCH_DELAY_MS);
    expect(calls).toHaveLength(1);
  });

  it("lit la suite par le curseur de la page précédente", async () => {
    const { api, calls } = fakeApi(CALENDAR_SEARCH_PAGE + 5);
    const search = new CalendarSearchState(api, () => "UTC");
    search.query = "réunion";
    await search.submit();
    expect(search.results).toHaveLength(CALENDAR_SEARCH_PAGE);
    expect(search.hasMore).toBe(true);
    await Promise.all([search.loadMore(), search.loadMore()]);
    expect(calls.map((c) => c.after)).toEqual([null, String(CALENDAR_SEARCH_PAGE)]);
    expect(search.results).toHaveLength(CALENDAR_SEARCH_PAGE + 5);
    expect(search.hasMore).toBe(false);
    await search.loadMore();
    expect(calls).toHaveLength(2);
  });

  it("ignore une réponse périmée et se referme", async () => {
    let release: (page: CalendarPlanning) => void = () => undefined;
    const api: CalendarSearchApi = {
      searchCalendarEvents: vi.fn(
        () =>
          new Promise<CalendarPlanning>((resolve) => {
            release = resolve;
          }),
      ),
    };
    const search = new CalendarSearchState(api, () => "UTC");
    search.query = "vieux";
    const pending = search.submit();
    search.close();
    release({ occurrences: [result(1)], failed: [], next: null });
    await pending;
    expect(search.active).toBe(false);
    expect(search.results).toEqual([]);
    expect(search.query).toBe("");
  });

  it("un champ vidé referme les résultats", async () => {
    const { api } = fakeApi(2);
    const search = new CalendarSearchState(api, () => "UTC");
    search.query = "réunion";
    await search.submit();
    expect(search.active).toBe(true);
    search.setQuery("");
    expect(search.active).toBe(false);
    expect(search.results).toEqual([]);
    await vi.advanceTimersByTimeAsync(CALENDAR_SEARCH_DELAY_MS);
    expect(search.active).toBe(false);
  });

  it("affiche l'erreur de Rust", async () => {
    const api: CalendarSearchApi = {
      searchCalendarEvents: vi.fn(async () => {
        throw new IpcFailure("invalid_input", "query");
      }),
    };
    const search = new CalendarSearchState(api, () => "UTC");
    search.query = "x".repeat(600);
    await search.submit();
    expect(search.error).not.toBeNull();
    expect(search.results).toEqual([]);
    expect(search.searched).toBe(true);
  });

  it("range les résultats en « à venir » puis « passés », dans l'ordre reçu", () => {
    const upcoming = result(10);
    const ongoing = { ...result(5), start: "2026-12-05T09:00:00", end: "2026-12-05T13:00:00" };
    const past = result(4);
    const older = result(1);
    const sections = searchSections([ongoing, upcoming, past, older], "2026-12-05T12:00:00");
    expect(sections.map((s) => [s.past, s.items.map((o) => o.uid)])).toEqual([
      [false, ["ev5@test", "ev10@test"]],
      [true, ["ev4@test", "ev1@test"]],
    ]);
    expect(searchSections([past], "2026-12-05T12:00:00").map((s) => s.past)).toEqual([true]);
    expect(searchSections([], "2026-12-05T12:00:00")).toEqual([]);
  });

  it("ouvre un résultat sur le jour de son début", () => {
    expect(CalendarSearchState.dayOf(result(7))).toBe("2026-12-07");
  });

  it("open demande le focus du champ", () => {
    const search = new CalendarSearchState(fakeApi(0).api, () => "UTC");
    search.open();
    search.open();
    expect(search.focusRequest).toBe(2);
  });
});

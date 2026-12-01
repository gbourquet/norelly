// Vues mois et planning de l'agenda, vue retenue d'un lancement à l'autre.
import { describe, expect, it, vi } from "vitest";
import type { CalendarOccurrence, CalendarPeriod, CalendarPlanning, CivilDateDto } from "./ipc/api";
import {
  CALENDAR_VIEW_KEY,
  CalendarState,
  PLANNING_PAGE,
  type CalendarApi,
  type ViewStorage,
} from "./calendar.svelte";

const occurrence = (uid: string, start: string, end: string): CalendarOccurrence => ({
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
});

const iso = (d: CivilDateDto): string =>
  `${d.year}-${String(d.month).padStart(2, "0")}-${String(d.day).padStart(2, "0")}`;

function fakeApi(pages: CalendarPlanning[] = []) {
  const queue = [...pages];
  return {
    listCalendars: vi.fn(async () => []),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(
      // eslint-disable-next-line @typescript-eslint/no-unused-vars
      async (first: CivilDateDto, end: CivilDateDto, zone: string): Promise<CalendarPeriod> => ({
        occurrences: [],
        failed: [],
      }),
    ),
    readCalendarPlanning: vi.fn(
      async (
        // eslint-disable-next-line @typescript-eslint/no-unused-vars
        from: CivilDateDto,
        // eslint-disable-next-line @typescript-eslint/no-unused-vars
        after: string | null,
        // eslint-disable-next-line @typescript-eslint/no-unused-vars
        zone: string,
        // eslint-disable-next-line @typescript-eslint/no-unused-vars
        limit: number,
      ): Promise<CalendarPlanning> => queue.shift() ?? { occurrences: [], failed: [], next: null },
    ),
  } satisfies CalendarApi;
}

/** Mardi 1er décembre 2026, 10 h 30, heure du système. */
const clock = () => new Date(2026, 11, 1, 10, 30);

function memory(
  initial: Record<string, string> = {},
): ViewStorage & { data: Record<string, string> } {
  const data = { ...initial };
  return {
    data,
    getItem: (key) => data[key] ?? null,
    setItem: (key, value) => {
      data[key] = value;
    },
  };
}

function state(api = fakeApi(), storage: ViewStorage = memory()) {
  return new CalendarState(api, {
    clock,
    zone: () => "Europe/Paris",
    locale: () => "fr",
    storage,
  });
}

describe("vue mois", () => {
  it("montre six semaines complètes autour du mois et les lit d'un coup", async () => {
    const api = fakeApi();
    const s = state(api);
    await s.setView("month");
    expect(s.days).toHaveLength(42);
    expect(s.days[0]).toBe("2026-11-30");
    expect(s.days.at(-1)).toBe("2027-01-10");
    expect(s.gridWeeks).toHaveLength(6);
    expect(s.gridWeeks[0]).toHaveLength(7);
    const [first, end] = api.readCalendarPeriod.mock.calls.at(-1) ?? [];
    expect(first && iso(first)).toBe("2026-11-30");
    expect(end && iso(end)).toBe("2027-01-11");
  });

  it("avance et recule d'un mois", async () => {
    const s = state();
    await s.setView("month");
    await s.next();
    expect(s.anchor).toBe("2027-01-01");
    expect(s.days[0]).toBe("2026-12-28");
    await s.previous();
    await s.previous();
    expect(s.anchor).toBe("2026-11-01");
  });

  it("un jour du mois s'ouvre dans la vue jour", async () => {
    const s = state();
    await s.setView("month");
    await s.openDay("2026-12-17");
    expect(s.view).toBe("day");
    expect(s.days).toEqual(["2026-12-17"]);
  });
});

describe("planning", () => {
  it("lit la première page à partir du jour affiché, puis la suite au défilement", async () => {
    const api = fakeApi([
      {
        occurrences: [occurrence("a", "2026-12-01T09:00:00", "2026-12-01T10:00:00")],
        failed: [],
        next: "curseur-1",
      },
      {
        occurrences: [occurrence("b", "2026-12-03T09:00:00", "2026-12-03T10:00:00")],
        failed: [],
        next: null,
      },
    ]);
    const s = state(api);
    await s.setView("agenda");
    expect(api.readCalendarPeriod).not.toHaveBeenCalled();
    const [from, after, zone, limit] = api.readCalendarPlanning.mock.calls[0] ?? [];
    expect(from && iso(from)).toBe("2026-12-01");
    expect([after, zone, limit]).toEqual([null, "Europe/Paris", PLANNING_PAGE]);
    expect(s.planning.map((o) => o.uid)).toEqual(["a"]);
    expect(s.planningEnded).toBe(false);

    await s.loadMore();
    expect(api.readCalendarPlanning.mock.calls[1]?.[1]).toBe("curseur-1");
    expect(s.planning.map((o) => o.uid)).toEqual(["a", "b"]);
    expect(s.planningEnded).toBe(true);

    await s.loadMore();
    expect(api.readCalendarPlanning).toHaveBeenCalledTimes(2);
  });

  it("revenir à aujourd'hui ou changer de jour relit le planning depuis le début", async () => {
    const api = fakeApi([
      {
        occurrences: [occurrence("a", "2026-12-01T09:00:00", "2026-12-01T10:00:00")],
        failed: [],
        next: "curseur-1",
      },
    ]);
    const s = state(api);
    await s.setView("agenda");
    await s.goTo("2026-12-20");
    const [from, after] = api.readCalendarPlanning.mock.calls.at(-1) ?? [];
    expect(from && iso(from)).toBe("2026-12-20");
    expect(after).toBeNull();
    expect(s.planning).toEqual([]);
    expect(s.planningFrom).toBe("2026-12-20");
  });

  it("avance et recule d'une semaine", async () => {
    const s = state();
    await s.setView("agenda");
    await s.next();
    expect(s.anchor).toBe("2026-12-08");
    await s.previous();
    expect(s.anchor).toBe("2026-12-01");
  });

  it("une page en retard est ignorée", async () => {
    const api = fakeApi();
    let release: (p: CalendarPlanning) => void = () => undefined;
    api.readCalendarPlanning.mockImplementationOnce(
      () => new Promise<CalendarPlanning>((resolve) => (release = resolve)),
    );
    const s = state(api);
    const pending = s.setView("agenda");
    await s.setView("week");
    release({
      occurrences: [occurrence("vieux", "2026-12-01T09:00:00", "2026-12-01T10:00:00")],
      failed: [],
      next: null,
    });
    await pending;
    expect(s.planning).toEqual([]);
  });

  it("une erreur est affichée", async () => {
    const api = fakeApi();
    api.readCalendarPlanning.mockRejectedValueOnce(new Error("disque plein"));
    const s = state(api);
    await s.setView("agenda");
    expect(s.error).not.toBeNull();
  });
});

describe("vue retenue", () => {
  it("la vue choisie est enregistrée et reprise au lancement suivant", async () => {
    const storage = memory();
    const s = state(fakeApi(), storage);
    expect(s.view).toBe("week");
    await s.setView("month");
    expect(storage.data[CALENDAR_VIEW_KEY]).toBe("month");
    expect(state(fakeApi(), storage).view).toBe("month");
  });

  it("une valeur inconnue ou un stockage indisponible : la semaine", () => {
    expect(state(fakeApi(), memory({ [CALENDAR_VIEW_KEY]: "annee" })).view).toBe("week");
    const broken: ViewStorage = {
      getItem: () => {
        throw new Error("interdit");
      },
      setItem: () => {
        throw new Error("interdit");
      },
    };
    const s = state(fakeApi(), broken);
    expect(s.view).toBe("week");
    return expect(s.setView("day")).resolves.toBeUndefined();
  });
});

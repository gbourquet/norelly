import { describe, expect, it, vi } from "vitest";
import type {
  CalendarDto,
  CalendarOccurrence,
  CalendarPeriod,
  CalendarTaskDto,
  CivilDateDto,
} from "./ipc/api";
import { IpcFailure } from "./errors";
import {
  CALENDAR_TASKS_KEY,
  CALENDAR_VIEWS,
  CalendarState,
  type CalendarApi,
  type CalendarTasksApi,
  type ViewStorage,
} from "./calendar.svelte";
import {
  formatDay,
  formatDayHeading,
  formatHour,
  formatTime,
  periodTitle,
} from "./calendar-format";

const calendar = (id: number, color = "#3366cc"): CalendarDto => ({
  id,
  name: `Agenda ${id}`,
  color: { background: color, text: "#ffffff" },
  visible: true,
  primary: id === 1,
  owner: { kind: "this_computer" },
  read_only: false,
});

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

const iso = (d: CivilDateDto): string =>
  `${d.year}-${String(d.month).padStart(2, "0")}-${String(d.day).padStart(2, "0")}`;

function fakeApi(period: Partial<CalendarPeriod> = {}) {
  const api = {
    listCalendars: vi.fn(async () => [calendar(1), calendar(2, "#2e8540")]),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(
      // eslint-disable-next-line @typescript-eslint/no-unused-vars
      async (first: CivilDateDto, end: CivilDateDto, zone: string): Promise<CalendarPeriod> => ({
        occurrences: [],
        failed: [],
        ...period,
      }),
    ),
    readCalendarPlanning: vi.fn(async (): ReturnType<CalendarApi["readCalendarPlanning"]> => ({
      occurrences: [],
      failed: [],
      next: null,
    })),
  } satisfies CalendarApi;
  return api;
}

/** Mardi 1er décembre 2026, 10 h 30, heure du système. */
const clock = () => new Date(2026, 11, 1, 10, 30);

/** Pas de vue retenue : chaque essai part de la semaine. */
const storage = { getItem: () => null, setItem: () => undefined };

function state(api = fakeApi(), locale = "fr") {
  return new CalendarState(api, {
    clock,
    zone: () => "Europe/Paris",
    locale: () => locale,
    storage,
  });
}

/** Période demandée au dernier appel. */
function lastPeriod(api: ReturnType<typeof fakeApi>): [string, string, string] {
  const call = api.readCalendarPeriod.mock.calls.at(-1);
  if (call === undefined) throw new Error("aucune lecture");
  return [iso(call[0]), iso(call[1]), call[2]];
}

describe("état de l'agenda", () => {
  it("s'ouvre sur la semaine en cours, lue dans le fuseau de l'utilisateur", async () => {
    const api = fakeApi();
    const s = state(api);
    await s.open();
    expect(s.view).toBe("week");
    expect(s.days).toEqual([
      "2026-11-30",
      "2026-12-01",
      "2026-12-02",
      "2026-12-03",
      "2026-12-04",
      "2026-12-05",
      "2026-12-06",
    ]);
    expect(lastPeriod(api)).toEqual(["2026-11-30", "2026-12-07", "Europe/Paris"]);
    expect(s.calendars.map((c) => c.id)).toEqual([1, 2]);
    expect(s.today).toBe("2026-12-01");
    expect(s.month).toBe("2026-12-01");
  });

  it("la semaine commence le dimanche en anglais (États-Unis)", async () => {
    const s = state(fakeApi(), "en");
    await s.open();
    expect(s.days[0]).toBe("2026-11-29");
  });

  it("vue jour, puis navigation d'un jour, puis retour à aujourd'hui", async () => {
    const api = fakeApi();
    const s = state(api);
    await s.open();
    await s.setView("day");
    expect(s.days).toEqual(["2026-12-01"]);
    expect(lastPeriod(api)).toEqual(["2026-12-01", "2026-12-02", "Europe/Paris"]);
    await s.next();
    expect(s.days).toEqual(["2026-12-02"]);
    await s.previous();
    await s.previous();
    expect(s.days).toEqual(["2026-11-30"]);
    await s.goToday();
    expect(s.days).toEqual(["2026-12-01"]);
    expect(s.showsToday).toBe(true);
  });

  it("en semaine, avance et recule d'une semaine ; le mini-calendrier suit", async () => {
    const s = state();
    await s.open();
    await s.next();
    await s.next();
    await s.next();
    expect(s.days[0]).toBe("2026-12-21");
    await s.next();
    expect(s.days[0]).toBe("2026-12-28");
    expect(s.month).toBe("2026-12-01");
    await s.next();
    expect(s.month).toBe("2027-01-01");
    expect(s.showsToday).toBe(false);
    await s.previous();
    expect(s.days[0]).toBe("2026-12-28");
  });

  it("le mini-calendrier change de mois sans changer la période, puis saute à une date", async () => {
    const api = fakeApi();
    const s = state(api);
    await s.open();
    const reads = api.readCalendarPeriod.mock.calls.length;
    s.showMonth(1);
    expect(s.month).toBe("2027-01-01");
    expect(s.days[0]).toBe("2026-11-30");
    expect(api.readCalendarPeriod.mock.calls.length).toBe(reads);
    expect(s.monthWeeks[0]?.[0]).toBe("2026-12-28");
    await s.goTo("2027-01-14");
    expect(s.days[0]).toBe("2027-01-11");
    expect(lastPeriod(api)[0]).toBe("2027-01-11");
    expect(s.inPeriod("2027-01-17")).toBe(true);
    expect(s.inPeriod("2027-01-18")).toBe(false);
  });

  it("garde les occurrences de la période et leur agenda", async () => {
    const s = state(
      fakeApi({
        occurrences: [occurrence("rdv", "2026-12-01T09:00:00", "2026-12-01T10:00:00")],
        failed: [{ calendar: 2, uid: "x", title: "Illisible" }],
      }),
    );
    await s.open();
    expect(s.occurrences.map((o) => o.uid)).toEqual(["rdv"]);
    expect(s.failed).toHaveLength(1);
    expect(s.calendarOf(2)?.color.background).toBe("#2e8540");
    expect(s.calendarOf(9)).toBeNull();
    expect(s.truncated).toBe(false);
  });

  it("une série tronquée est signalée", async () => {
    const s = state(
      fakeApi({
        occurrences: [
          occurrence("hebdo", "2026-12-01T09:00:00", "2026-12-01T10:00:00", { truncated: true }),
        ],
      }),
    );
    await s.open();
    expect(s.truncated).toBe(true);
  });

  it("une réponse dépassée est ignorée", async () => {
    const api = fakeApi();
    const s = state(api);
    await s.open();
    let release: (p: CalendarPeriod) => void = () => undefined;
    api.readCalendarPeriod.mockImplementationOnce(
      () => new Promise<CalendarPeriod>((resolve) => (release = resolve)),
    );
    const slow = s.next();
    api.readCalendarPeriod.mockImplementationOnce(async () => ({
      occurrences: [occurrence("recent", "2026-12-15T09:00:00", "2026-12-15T10:00:00")],
      failed: [],
    }));
    await s.next();
    release({
      occurrences: [occurrence("ancien", "2026-12-08T09:00:00", "2026-12-08T10:00:00")],
      failed: [],
    });
    await slow;
    expect(s.occurrences.map((o) => o.uid)).toEqual(["recent"]);
  });

  it("une erreur de lecture est affichée, puis effacée par une lecture réussie", async () => {
    const api = fakeApi();
    api.readCalendarPeriod.mockRejectedValueOnce(new IpcFailure("storage"));
    const s = state(api);
    await s.open();
    expect(s.error).not.toBeNull();
    await s.next();
    expect(s.error).toBeNull();
  });

  it("l'heure actuelle est suivie : ligne dans la journée d'aujourd'hui", async () => {
    let now = new Date(2026, 11, 1, 10, 30);
    const s = new CalendarState(fakeApi(), {
      clock: () => now,
      zone: () => "Europe/Paris",
      locale: () => "fr",
      storage,
    });
    await s.open();
    expect(s.nowMinutes).toBe(630);
    now = new Date(2026, 11, 1, 23, 5);
    s.tick();
    expect(s.nowMinutes).toBe(1385);
    now = new Date(2026, 11, 2, 0, 1);
    s.tick();
    expect(s.today).toBe("2026-12-02");
  });

  it("les agendas principaux sont créés avec les noms de l'interface, puis relus", async () => {
    const api = fakeApi();
    api.ensurePrimaryCalendars.mockResolvedValueOnce(2);
    const s = state(api);
    await s.open();
    const lists = api.listCalendars.mock.calls.length;
    await s.ensurePrimary({ this_computer: "Sur cet ordinateur", account: "Agenda" });
    expect(api.ensurePrimaryCalendars).toHaveBeenCalledWith({
      this_computer: "Sur cet ordinateur",
      account: "Agenda",
    });
    expect(api.listCalendars.mock.calls.length).toBe(lists + 1);
    // Rien de créé : rien à relire.
    await s.ensurePrimary({ this_computer: "Sur cet ordinateur", account: "Agenda" });
    expect(api.listCalendars.mock.calls.length).toBe(lists + 1);
  });

  it("vues proposées : jour, semaine, mois et planning", () => {
    expect(Object.keys(CALENDAR_VIEWS)).toEqual(["day", "week", "month", "agenda"]);
  });
});

describe("textes de l'agenda selon la langue", () => {
  it("heures au format de la langue", () => {
    expect(formatTime("2026-12-01T14:05:00", "fr")).toBe("14:05");
    expect(formatTime("2026-12-01T14:05:00", "en")).toMatch(/^2:05\s?PM$/);
    expect(formatHour(9, "fr")).toBe("09:00");
    expect(formatHour(14, "en")).toMatch(/^2\s?PM$/);
  });

  it("titre de la période : un jour, ou la semaine", () => {
    expect(periodTitle(["2026-12-01"], "fr")).toBe("mardi 1er décembre 2026");
    expect(periodTitle(["2026-12-01"], "en")).toBe("Tuesday, December 1, 2026");
    const week = periodTitle(
      [
        "2026-11-30",
        "2026-12-01",
        "2026-12-02",
        "2026-12-03",
        "2026-12-04",
        "2026-12-05",
        "2026-12-06",
      ],
      "fr",
    );
    expect(week).toContain("30");
    expect(week).toContain("6");
    expect(week).toContain("2026");
  });

  it("semaine qui commence le premier du mois : « 1er » en français", () => {
    const days = ["2027-03-01", "2027-03-02", "2027-03-03", "2027-03-04", "2027-03-05"];
    expect(periodTitle(days, "fr")).toMatch(/^1er\s?–\s?5 mars 2027$/);
    expect(periodTitle(days, "en")).toMatch(/^Mar 1\s?–\s?5, 2027$/);
  });

  it("le premier du mois s'écrit « 1er » en français quand le mois est en lettres", () => {
    expect(formatDay("2026-12-01", "fr", { day: "numeric", month: "long" })).toBe("1er décembre");
    expect(formatDay("2026-12-01", "fr", { day: "numeric", month: "short" })).toBe("1er déc.");
    expect(formatDay("2026-12-02", "fr", { day: "numeric", month: "long" })).toBe("2 décembre");
    expect(formatDay("2026-12-11", "fr", { day: "numeric", month: "long" })).toBe("11 décembre");
    expect(formatDay("2026-12-01", "en", { day: "numeric", month: "long" })).toBe("December 1");
    // Chiffre seul (pastille, case d'un mois) ou date en chiffres : inchangé.
    expect(formatDay("2026-12-01", "fr", { day: "numeric" })).toBe("1");
    expect(formatDay("2026-12-01", "fr", { day: "numeric", month: "numeric" })).toBe("01/12");
  });

  it("jour du planning : jour de la semaine, date, année seulement hors année courante", () => {
    expect(formatDayHeading("2026-12-01", "2026-12-01", "fr")).toBe("mardi 1er décembre");
    expect(formatDayHeading("2026-12-01", "2026-12-01", "en")).toBe("Tuesday, December 1");
    expect(formatDayHeading("2026-12-15", "2026-12-01", "fr")).toBe("mardi 15 décembre");
    expect(formatDayHeading("2027-01-01", "2026-12-01", "fr")).toBe("vendredi 1er janvier 2027");
    expect(formatDayHeading("2027-01-01", "2026-12-01", "en")).toBe("Friday, January 1, 2027");
    expect(formatDayHeading("2025-12-31", "2026-12-01", "fr")).toBe("mercredi 31 décembre 2025");
  });
});

describe("tâches dans l'agenda", () => {
  const task = (
    id: number,
    due: string,
    extra: Partial<CalendarTaskDto> = {},
  ): CalendarTaskDto => ({
    id,
    list: 1,
    title: `Tâche ${id}`,
    due,
    all_day: due.endsWith("T00:00:00"),
    done: false,
    ...extra,
  });

  function tasksApi(found: CalendarTaskDto[]) {
    return {
      readCalendarTasks: vi.fn(
        // eslint-disable-next-line @typescript-eslint/no-unused-vars
        async (first: CivilDateDto, end: CivilDateDto, zone: string) => found,
      ),
      setTaskDone: vi.fn(async (id: number, done: boolean, zone: string) => {
        void zone;
        const t = found.find((f) => f.id === id);
        if (t === undefined) throw new IpcFailure("not_found", "task", null);
        return {
          id,
          list: t.list,
          title: t.title,
          notes: "",
          notes_truncated: false,
          due: null,
          done,
          mail: null,
          reminders: [],
          repeat: { kind: "never" as const },
          priority: null,
          in_process: false,
        };
      }),
    } satisfies CalendarTasksApi;
  }

  function memory(): ViewStorage & { saved: Map<string, string> } {
    const saved = new Map<string, string>();
    return {
      saved,
      getItem: (key: string) => saved.get(key) ?? null,
      setItem: (key: string, value: string) => void saved.set(key, value),
    };
  }

  function withTasks(found: CalendarTaskDto[], store: ViewStorage = memory()) {
    const tasks = tasksApi(found);
    const s = new CalendarState(fakeApi(), {
      clock,
      zone: () => "Europe/Paris",
      locale: () => "fr",
      storage: store,
      tasks,
    });
    return { s, tasks };
  }

  it("la période affichée est complétée par ses tâches, lues dans le même fuseau", async () => {
    const found = [task(1, "2026-12-02T00:00:00"), task(2, "2026-12-03T18:30:00")];
    const { s, tasks } = withTasks(found);
    await s.open();
    const call = tasks.readCalendarTasks.mock.calls.at(-1);
    expect(call && [iso(call[0]), iso(call[1]), call[2]]).toEqual([
      "2026-11-30",
      "2026-12-07",
      "Europe/Paris",
    ]);
    expect(s.tasks).toEqual(found);
    expect(s.tasksOn("2026-12-03")).toEqual([found[1]]);
    expect(s.tasksOn("2026-12-04")).toEqual([]);
  });

  it("masquer les tâches : retenu, plus rien de lu ni d'affiché", async () => {
    const store = memory();
    const { s, tasks } = withTasks([task(1, "2026-12-02T00:00:00")], store);
    await s.open();
    expect(s.showTasks).toBe(true);
    await s.setShowTasks(false);
    expect(s.tasks).toEqual([]);
    expect(store.saved.get(CALENDAR_TASKS_KEY)).toBe("hidden");
    const reads = tasks.readCalendarTasks.mock.calls.length;
    await s.next();
    expect(tasks.readCalendarTasks.mock.calls.length).toBe(reads);

    // Au lancement suivant, le choix est repris.
    const again = withTasks([task(1, "2026-12-02T00:00:00")], store);
    expect(again.s.showTasks).toBe(false);
    await again.s.setShowTasks(true);
    expect(store.saved.get(CALENDAR_TASKS_KEY)).toBe("shown");
    expect(again.s.tasks).toHaveLength(1);
  });

  it("une tâche se coche et se décoche depuis l'agenda", async () => {
    const { s, tasks } = withTasks([task(1, "2026-12-02T00:00:00")]);
    await s.open();
    const first = s.tasks[0];
    if (first === undefined) throw new Error("tâche attendue");
    await s.toggleTask(first);
    expect(tasks.setTaskDone).toHaveBeenCalledWith(1, true, "Europe/Paris");
    expect(s.tasks[0]?.done).toBe(true);
    const done = s.tasks[0];
    if (done === undefined) throw new Error("tâche attendue");
    await s.toggleTask(done);
    expect(s.tasks[0]?.done).toBe(false);
  });

  it("un refus en cochant s'affiche", async () => {
    const { s } = withTasks([]);
    await s.open();
    await s.toggleTask(task(9, "2026-12-02T00:00:00"));
    expect(s.error).not.toBeNull();
  });

  it("planning : tâches jusqu'au dernier jour lu, toutes à la fin", async () => {
    const api = fakeApi();
    api.readCalendarPlanning.mockResolvedValueOnce({
      occurrences: [occurrence("a", "2026-12-03T10:00:00", "2026-12-03T11:00:00")],
      failed: [],
      next: "suite",
    });
    const found = [task(1, "2026-12-02T09:00:00"), task(2, "2026-12-20T00:00:00")];
    const tasks = tasksApi(found);
    const s = new CalendarState(api, {
      clock,
      zone: () => "Europe/Paris",
      locale: () => "fr",
      storage: memory(),
      tasks,
    });
    await s.open();
    await s.setView("agenda");
    const call = tasks.readCalendarTasks.mock.calls.at(-1);
    expect(call && [iso(call[0]), iso(call[1])]).toEqual(["2026-12-01", "2027-12-01"]);
    expect(s.planningTasks).toEqual([found[0]]);
    await s.loadMore();
    expect(s.planningEnded).toBe(true);
    expect(s.planningTasks).toEqual(found);
  });
});

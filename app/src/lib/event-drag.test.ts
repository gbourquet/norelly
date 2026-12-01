// Glisser un événement : seuil du clic, aperçu, Échap, relâcher écrit par
// le même chemin que le dialogue, question de portée d'une série,
// lecture seule et refus de l'enregistrement.
import { describe, expect, it, vi } from "vitest";
import { EventDrag, type EventDragApi } from "./event-drag.svelte";
import { ScopeQuestion } from "./recurring-scope.svelte";
import type { CalendarEventDto, CalendarOccurrence, EventDraftDto, EventTimeDto } from "./ipc/api";
import { IpcFailure, errorText } from "./errors";

const meeting: CalendarEventDto = {
  calendar: 2,
  uid: "abc@norelly",
  title: "Point budget",
  times: {
    kind: "timed",
    start: "2026-12-02T09:00:00",
    start_zone: "Europe/Paris",
    end: "2026-12-02T10:30:00",
    end_zone: "Europe/Paris",
  },
  location: "Salle 2",
  description: "",
  conference: "",
  url: "",
  transparency: "busy",
  mail: null,
  editable: true,
  occurrence: null,
  repeat: { kind: "never" },
  organizer: null,
  organizer_account: null,
  attendees: [],
  reminders: [{ kind: "relative", seconds: -600, from_end: false }],
};

const shown: CalendarOccurrence = {
  calendar: 2,
  uid: "abc@norelly",
  recurrence_id: null,
  title: "Point budget",
  location: "Salle 2",
  start: "2026-12-02T09:00:00",
  end: "2026-12-02T10:30:00",
  all_day: false,
  truncated: false,
  pending: false,
};

const key: EventTimeDto = { kind: "utc", utc: "2026-12-02T08:00:00Z" };

const holiday: CalendarEventDto = {
  ...meeting,
  times: { kind: "all_day", first: "2026-12-24", last: "2026-12-25" },
};

const holidayShown: CalendarOccurrence = {
  ...shown,
  start: "2026-12-24T00:00:00",
  end: "2026-12-26T00:00:00",
  all_day: true,
};

const mouse = { pointerType: "mouse", pointerId: 1, clientX: 100, clientY: 100 };
const at = (day: string, time: string) => {
  const [h, m] = time.split(":").map(Number);
  return { day, minutes: (h ?? 0) * 60 + (m ?? 0) };
};

function setup(event: CalendarEventDto = meeting) {
  const api = {
    getCalendarEvent: vi.fn(async () => event),
    getCalendarOccurrence: vi.fn(async () => event),
    updateCalendarEvent: vi.fn(
      async (...[, uid, target]: [number, string, number, EventDraftDto]) => ({
        calendar: target,
        uid,
      }),
    ),
    updateCalendarOccurrence: vi.fn(
      async (_calendar: number, uid: string, _choice: unknown, target: number) => ({
        calendar: target,
        uid,
      }),
    ),
  } satisfies EventDragApi;
  const scope = new ScopeQuestion();
  const saved = vi.fn(async () => undefined);
  const drag = new EventDrag(api, { zone: () => "Europe/Paris", scope, onSaved: saved });
  return { api, drag, scope, saved };
}

/** Laisse passer les promesses en attente. */
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

const timed = (date: [number, number, number], hour: number, minute: number) => ({
  date: { year: date[0], month: date[1], day: date[2] },
  hour,
  minute,
});

describe("clic ou glisser", () => {
  it("un petit mouvement reste un clic : rien n'est glissé ni écrit", async () => {
    const { api, drag } = setup();
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(103, 102, at("2026-12-02", "09:32"));
    expect(drag.dragging).toBe(false);
    expect(drag.preview).toBeNull();
    expect(await drag.release()).toBe(false);
    expect(drag.suppressClick()).toBe(false);
    expect(api.getCalendarEvent).not.toHaveBeenCalled();
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
  });

  it("au-delà du seuil, l'aperçu suit le pointeur au quart d'heure", () => {
    const { drag } = setup();
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:40"));
    expect(drag.dragging).toBe(true);
    expect(drag.occurrence).toBe(shown);
    expect(drag.preview).toEqual({ start: "2026-12-02T10:15:00", end: "2026-12-02T11:45:00" });
    drag.move(300, 140, at("2026-12-04", "10:40"));
    expect(drag.preview).toEqual({ start: "2026-12-04T10:15:00", end: "2026-12-04T11:45:00" });
  });

  it("au doigt, pas de glisser (le doigt fait défiler)", () => {
    const { drag } = setup();
    drag.press(shown, "move", { ...mouse, pointerType: "touch" }, at("2026-12-02", "09:30"));
    drag.move(100, 200, at("2026-12-02", "12:00"));
    expect(drag.dragging).toBe(false);
    expect(drag.preview).toBeNull();
  });

  it("Échap annule : rien n'est écrit, le clic du relâcher est avalé", async () => {
    const { api, drag } = setup();
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "11:30"));
    drag.cancel();
    expect(drag.dragging).toBe(false);
    expect(drag.preview).toBeNull();
    expect(drag.occurrence).toBeNull();
    drag.move(100, 180, at("2026-12-02", "14:30"));
    expect(drag.preview).toBeNull();
    expect(await drag.release()).toBe(false);
    expect(drag.suppressClick()).toBe(true);
    expect(drag.suppressClick()).toBe(false);
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
  });

  it("relâché à sa place : rien n'est écrit", async () => {
    const { api, drag } = setup();
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "11:30"));
    drag.move(100, 100, at("2026-12-02", "09:31"));
    expect(await drag.release()).toBe(false);
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
    expect(drag.preview).toBeNull();
  });
});

describe("relâcher enregistre", () => {
  it("déplacé : début et fin décalés, par la modification de l'événement", async () => {
    const { api, drag, saved } = setup();
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(300, 140, at("2026-12-03", "14:00"));
    const done = drag.release();
    expect(drag.saving).toBe(true);
    expect(drag.preview).toEqual({ start: "2026-12-03T13:30:00", end: "2026-12-03T15:00:00" });
    expect(await done).toBe(true);
    expect(api.getCalendarEvent).toHaveBeenCalledWith(2, "abc@norelly", "Europe/Paris");
    expect(api.updateCalendarEvent).toHaveBeenCalledWith(2, "abc@norelly", 2, {
      title: "Point budget",
      times: {
        kind: "timed",
        start: timed([2026, 12, 3], 13, 30),
        start_zone: "Europe/Paris",
        end: timed([2026, 12, 3], 15, 0),
        end_zone: "Europe/Paris",
      },
      location: "Salle 2",
      description: "",
      conference: "",
      transparency: "busy",
      mail: null,
      repeat: { kind: "never" },
      reminders: [{ kind: "relative", seconds: -600, from_end: false }],
    });
    expect(saved).toHaveBeenCalledTimes(1);
    expect(drag.saving).toBe(false);
    expect(drag.preview).toBeNull();
    expect(drag.occurrence).toBeNull();
    expect(drag.suppressClick()).toBe(true);
  });

  it("redimensionné : seule la fin change", async () => {
    const { api, drag } = setup();
    drag.press(shown, "resize", mouse, at("2026-12-02", "10:30"));
    drag.move(100, 160, at("2026-12-02", "12:10"));
    expect(drag.preview).toEqual({ start: "2026-12-02T09:00:00", end: "2026-12-02T12:15:00" });
    expect(await drag.release()).toBe(true);
    const draft = api.updateCalendarEvent.mock.calls[0]?.[3];
    expect(draft?.times).toEqual({
      kind: "timed",
      start: timed([2026, 12, 2], 9, 0),
      start_zone: "Europe/Paris",
      end: timed([2026, 12, 2], 12, 15),
      end_zone: "Europe/Paris",
    });
  });

  it("journée entière déplacée dans le bandeau : jours décalés", async () => {
    const { api, drag } = setup(holiday);
    drag.press(holidayShown, "band", mouse, at("2026-12-24", "00:00"));
    drag.move(400, 100, at("2026-12-27", "00:00"));
    expect(drag.preview).toEqual({ start: "2026-12-27T00:00:00", end: "2026-12-29T00:00:00" });
    expect(await drag.release()).toBe(true);
    const draft = api.updateCalendarEvent.mock.calls[0]?.[3];
    expect(draft?.times).toEqual({
      kind: "all_day",
      first: { year: 2026, month: 12, day: 27 },
      last: { year: 2026, month: 12, day: 28 },
    });
  });
});

describe("événement répété", () => {
  const occurrence: CalendarOccurrence = { ...shown, recurrence_id: key };
  const series: CalendarEventDto = {
    ...meeting,
    occurrence: key,
    repeat: {
      kind: "simple",
      repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "never" } },
    },
  };

  it("pose la question de portée, puis modifie l'occurrence", async () => {
    const { api, drag, scope, saved } = setup(series);
    drag.press(occurrence, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:30"));
    const done = drag.release();
    await flush();
    expect(api.getCalendarOccurrence).toHaveBeenCalledWith(2, "abc@norelly", key, "Europe/Paris");
    expect(scope.open).toBe(true);
    expect(scope.action).toBe("edit");
    expect(scope.choices).toEqual(["this", "following", "all"]);
    scope.choice = "following";
    scope.confirm();
    expect(await done).toBe(true);
    expect(api.updateCalendarOccurrence).toHaveBeenCalledWith(
      2,
      "abc@norelly",
      { occurrence: key, scope: "following" },
      2,
      "Europe/Paris",
      expect.objectContaining({
        times: expect.objectContaining({
          start: timed([2026, 12, 2], 10, 0),
          end: timed([2026, 12, 2], 11, 30),
        }),
      }),
    );
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
    expect(saved).toHaveBeenCalledTimes(1);
  });

  it("question annulée : rien ne change, la grille revient en place", async () => {
    const { api, drag, scope, saved } = setup(series);
    drag.press(occurrence, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:30"));
    const done = drag.release();
    await flush();
    scope.cancel();
    expect(await done).toBe(false);
    expect(api.updateCalendarOccurrence).not.toHaveBeenCalled();
    expect(saved).not.toHaveBeenCalled();
    expect(drag.preview).toBeNull();
    expect(drag.occurrence).toBeNull();
    expect(drag.error).toBeNull();
  });
});

describe("lecture seule et refus", () => {
  it("événement en lecture seule : le glisser s'arrête, rien n'est écrit", async () => {
    const { api, drag } = setup({ ...meeting, editable: false });
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:30"));
    await flush();
    expect(drag.dragging).toBe(false);
    expect(drag.preview).toBeNull();
    expect(drag.readOnly).toBe(true);
    expect(await drag.release()).toBe(false);
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
  });

  it("enregistrement refusé : la grille revient en place, l'erreur est affichée", async () => {
    const { api, drag, saved } = setup();
    const failure = new IpcFailure("event_end_before_start");
    api.updateCalendarEvent.mockRejectedValueOnce(failure);
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:30"));
    expect(await drag.release()).toBe(false);
    expect(drag.error).toBe(errorText(failure));
    expect(drag.preview).toBeNull();
    expect(drag.occurrence).toBeNull();
    expect(drag.saving).toBe(false);
    expect(saved).not.toHaveBeenCalled();
  });

  it("événement introuvable : l'erreur est affichée", async () => {
    const { api, drag } = setup();
    const failure = new IpcFailure("not_found", "event");
    api.getCalendarEvent.mockRejectedValueOnce(failure);
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:30"));
    expect(await drag.release()).toBe(false);
    expect(drag.error).toBe(errorText(failure));
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
  });

  it("un nouveau glisser efface l'erreur précédente", async () => {
    const { api, drag } = setup();
    api.updateCalendarEvent.mockRejectedValueOnce(new IpcFailure("event_end_before_start"));
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:30"));
    await drag.release();
    expect(drag.error).not.toBeNull();
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    expect(drag.error).toBeNull();
    expect(drag.readOnly).toBe(false);
  });

  it("pas de nouveau glisser pendant un enregistrement", async () => {
    const { drag } = setup();
    drag.press(shown, "move", mouse, at("2026-12-02", "09:30"));
    drag.move(100, 140, at("2026-12-02", "10:30"));
    const done = drag.release();
    drag.press(shown, "resize", mouse, at("2026-12-02", "10:30"));
    drag.move(100, 200, at("2026-12-02", "15:00"));
    expect(drag.mode).toBe("move");
    await done;
  });
});

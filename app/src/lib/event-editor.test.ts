// Création rapide, fiche et dialogue d'un événement : brouillon envoyé à
// Rust (qui revalide tout), relecture de la grille après enregistrement,
// suppression confirmée, série en lecture seule.
import { describe, expect, it, vi } from "vitest";
import {
  EventEditorState,
  eventWhen,
  timeZoneChoices,
  type EventEditorApi,
} from "./event-editor.svelte";
import type { CalendarEventDto, EventDraftDto } from "./ipc/api";
import { IpcFailure } from "./errors";

const meeting: CalendarEventDto = {
  calendar: 2,
  uid: "abc@norelly",
  title: "Point budget",
  times: {
    kind: "timed",
    start: "2026-12-02T09:30:00",
    start_zone: "Europe/Paris",
    end: "2026-12-02T11:00:00",
    end_zone: "Europe/Paris",
  },
  location: "Salle 2",
  description: "Ordre du jour",
  conference: "https://visio.example/abc",
  url: "",
  transparency: "busy",
  mail: null,
  editable: true,
  occurrence: null,
  repeat: { kind: "never" },
};

function setup(event: CalendarEventDto = meeting) {
  const api = {
    createCalendarEvent: vi.fn<
      (calendar: number, draft: EventDraftDto) => Promise<{ calendar: number; uid: string }>
    >(async (calendar) => ({ calendar, uid: "new@norelly" })),
    getCalendarEvent: vi.fn(async () => event),
    updateCalendarEvent: vi.fn(async (_calendar: number, uid: string, target: number) => ({
      calendar: target,
      uid,
    })),
    deleteCalendarEvent: vi.fn(async () => undefined),
    getCalendarOccurrence: vi.fn(async () => event),
    updateCalendarOccurrence: vi.fn(
      async (_calendar: number, uid: string, _choice: unknown, target: number) => ({
        calendar: target,
        uid,
      }),
    ),
    deleteCalendarOccurrence: vi.fn(async () => undefined),
    openExternal: vi.fn(async () => undefined),
  } satisfies EventEditorApi;
  const saved = vi.fn(async () => undefined);
  const editor = new EventEditorState(api, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => 1,
    onSaved: saved,
  });
  return { api, editor, saved };
}

describe("création rapide", () => {
  it("un clic sur un créneau propose un titre seul, d'une heure", async () => {
    const { api, editor, saved } = setup();
    editor.quickCreate("2026-12-02", 14 * 60 + 40);
    expect(editor.mode).toBe("quick");
    expect(editor.form.startDate).toBe("2026-12-02");
    expect(editor.form.startTime).toBe("14:30");
    expect(editor.form.endTime).toBe("15:30");
    expect(editor.form.allDay).toBe(false);
    editor.form.title = "Café";
    expect(await editor.save()).toBe(true);
    expect(api.createCalendarEvent).toHaveBeenCalledWith(1, {
      title: "Café",
      times: {
        kind: "timed",
        start: { date: { year: 2026, month: 12, day: 2 }, hour: 14, minute: 30 },
        start_zone: "Europe/Paris",
        end: { date: { year: 2026, month: 12, day: 2 }, hour: 15, minute: 30 },
        end_zone: "Europe/Paris",
      },
      location: "",
      description: "",
      conference: "",
      transparency: "busy",
      mail: null,
      repeat: { kind: "never" },
    });
    expect(saved).toHaveBeenCalledTimes(1);
    expect(editor.mode).toBe("closed");
  });

  it("un créneau en fin de journée finit à minuit au plus tard le lendemain", () => {
    const { editor } = setup();
    editor.quickCreate("2026-12-02", 23 * 60 + 30);
    expect(editor.form.startTime).toBe("23:30");
    expect(editor.form.endDate).toBe("2026-12-03");
    expect(editor.form.endTime).toBe("00:30");
  });

  it("« Plus d'options » garde le titre et ouvre le dialogue", () => {
    const { editor } = setup();
    editor.quickCreate("2026-12-02", 600);
    editor.form.title = "Café";
    editor.moreOptions();
    expect(editor.mode).toBe("edit");
    expect(editor.form.title).toBe("Café");
    expect(editor.editing).toBeNull();
  });

  it("une journée entière depuis le bandeau", async () => {
    const { api, editor } = setup();
    editor.quickCreateAllDay("2026-12-24");
    editor.form.title = "Réveillon";
    await editor.save();
    expect(api.createCalendarEvent).toHaveBeenCalledWith(
      1,
      expect.objectContaining({
        times: {
          kind: "all_day",
          first: { year: 2026, month: 12, day: 24 },
          last: { year: 2026, month: 12, day: 24 },
        },
      }),
    );
  });

  it("un refus de Rust reste affiché, la saisie est gardée", async () => {
    const { api, editor, saved } = setup();
    api.createCalendarEvent.mockRejectedValueOnce(new IpcFailure("event_end_before_start"));
    editor.quickCreate("2026-12-02", 600);
    editor.form.title = "x";
    expect(await editor.save()).toBe(false);
    expect(editor.error).not.toBeNull();
    expect(editor.mode).toBe("quick");
    expect(editor.form.title).toBe("x");
    expect(saved).not.toHaveBeenCalled();
  });
});

describe("dialogue", () => {
  it("« Nouvel événement » : l'heure pleine suivante, une heure", () => {
    const { editor } = setup();
    editor.newEvent("2026-12-02", 9 * 60 + 10);
    expect(editor.mode).toBe("edit");
    expect(editor.form.startTime).toBe("10:00");
    expect(editor.form.endTime).toBe("11:00");
    expect(editor.form.calendar).toBe(1);
    expect(editor.form.zone).toBe("Europe/Paris");
  });

  it("pré-rempli (création depuis un mail)", () => {
    const { editor } = setup();
    editor.newEvent("2026-12-02", 0, { title: "Réunion", description: "Texte du mail" });
    expect(editor.form.title).toBe("Réunion");
    expect(editor.form.description).toBe("Texte du mail");
  });

  it("déplacer le début garde la durée", () => {
    const { editor } = setup();
    editor.newEvent("2026-12-02", 9 * 60);
    editor.form.endTime = "11:30";
    editor.setStart("2026-12-03", "14:00");
    expect(editor.form.startDate).toBe("2026-12-03");
    expect(editor.form.endDate).toBe("2026-12-03");
    expect(editor.form.endTime).toBe("15:30");
  });

  it("journée entière, fuseau, lieu, description, visio, libre", async () => {
    const { api, editor } = setup();
    editor.newEvent("2026-12-02", 0);
    Object.assign(editor.form, {
      title: "Séminaire",
      allDay: true,
      endDate: "2026-12-04",
      location: "Lyon",
      description: "Deux lignes\nici",
      conference: "https://visio.example/x",
      transparency: "free",
      calendar: 3,
    });
    await editor.save();
    expect(api.createCalendarEvent).toHaveBeenCalledWith(3, {
      title: "Séminaire",
      times: {
        kind: "all_day",
        first: { year: 2026, month: 12, day: 2 },
        last: { year: 2026, month: 12, day: 4 },
      },
      location: "Lyon",
      description: "Deux lignes\nici",
      conference: "https://visio.example/x",
      transparency: "free",
      mail: null,
      repeat: { kind: "never" },
    });
  });

  it("fuseau de fin différent gardé (vol)", async () => {
    const { api, editor } = setup();
    editor.newEvent("2026-12-02", 0);
    editor.form.zone = "Europe/Paris";
    editor.form.endZone = "America/New_York";
    await editor.save();
    const draft = api.createCalendarEvent.mock.calls[0]?.[1];
    expect(draft?.times).toMatchObject({
      start_zone: "Europe/Paris",
      end_zone: "America/New_York",
    });
  });

  it("sans agenda, rien n'est envoyé", async () => {
    const { api, editor } = setup();
    editor.newEvent("2026-12-02", 0);
    editor.form.calendar = null;
    expect(await editor.save()).toBe(false);
    expect(api.createCalendarEvent).not.toHaveBeenCalled();
    expect(editor.error).not.toBeNull();
  });
});

describe("fiche d'un événement", () => {
  it("ouvre la fiche, puis la modification avec les valeurs lues", async () => {
    const { api, editor } = setup();
    await editor.show(2, "abc@norelly");
    expect(api.getCalendarEvent).toHaveBeenCalledWith(2, "abc@norelly", "Europe/Paris");
    expect(editor.mode).toBe("details");
    expect(editor.event?.title).toBe("Point budget");
    editor.edit();
    expect(editor.mode).toBe("edit");
    expect(editor.editing).toEqual({ calendar: 2, uid: "abc@norelly" });
    expect(editor.form).toMatchObject({
      title: "Point budget",
      calendar: 2,
      allDay: false,
      startDate: "2026-12-02",
      startTime: "09:30",
      endDate: "2026-12-02",
      endTime: "11:00",
      zone: "Europe/Paris",
      endZone: "Europe/Paris",
      location: "Salle 2",
      conference: "https://visio.example/abc",
      transparency: "busy",
    });
  });

  it("la modification enregistre dans l'agenda choisi, puis relit la grille", async () => {
    const { api, editor, saved } = setup();
    await editor.show(2, "abc@norelly");
    editor.edit();
    editor.form.title = "Point avancé";
    editor.form.calendar = 5;
    expect(await editor.save()).toBe(true);
    expect(api.updateCalendarEvent).toHaveBeenCalledWith(
      2,
      "abc@norelly",
      5,
      expect.objectContaining({ title: "Point avancé" }),
    );
    expect(saved).toHaveBeenCalledTimes(1);
  });

  it("une journée entière se relit en jours compris", async () => {
    const { editor } = setup({
      ...meeting,
      times: { kind: "all_day", first: "2026-12-21", last: "2026-12-24" },
    });
    await editor.show(2, "abc@norelly");
    editor.edit();
    expect(editor.form).toMatchObject({
      allDay: true,
      startDate: "2026-12-21",
      endDate: "2026-12-24",
    });
  });

  it("la suppression se confirme d'abord", async () => {
    const { api, editor, saved } = setup();
    await editor.show(2, "abc@norelly");
    editor.askDelete();
    expect(editor.confirmingDelete).toBe(true);
    editor.cancelDelete();
    expect(editor.confirmingDelete).toBe(false);
    expect(api.deleteCalendarEvent).not.toHaveBeenCalled();
    editor.askDelete();
    expect(await editor.remove()).toBe(true);
    expect(api.deleteCalendarEvent).toHaveBeenCalledWith(2, "abc@norelly");
    expect(saved).toHaveBeenCalledTimes(1);
    expect(editor.mode).toBe("closed");
  });

  it("une occurrence reçue sans sa série reste en lecture seule", async () => {
    const { editor } = setup({ ...meeting, editable: false });
    await editor.show(2, "abc@norelly");
    expect(editor.canEdit).toBe(false);
    editor.edit();
    expect(editor.mode).toBe("details");
    expect(await editor.remove()).toBe(false);
  });

  it("le lien de visio s'ouvre par le mécanisme des liens externes", async () => {
    const { api, editor } = setup();
    await editor.show(2, "abc@norelly");
    await editor.openLink("https://visio.example/abc");
    expect(api.openExternal).toHaveBeenCalledWith("https://visio.example/abc");
  });

  it("un événement introuvable : la fiche n'affiche que l'erreur", async () => {
    const { api, editor } = setup();
    api.getCalendarEvent.mockRejectedValueOnce(new IpcFailure("not_found", "event"));
    await editor.show(2, "x");
    expect(editor.mode).toBe("details");
    expect(editor.event).toBeNull();
    expect(editor.canEdit).toBe(false);
    expect(editor.error).not.toBeNull();
  });
});

describe("textes de la fiche", () => {
  const allDay = (first: string, last: string): CalendarEventDto => ({
    ...meeting,
    times: { kind: "all_day", first, last },
  });

  it("quand : jour et heures, plusieurs jours, journée entière", () => {
    expect(eventWhen(meeting.times, "fr")).toBe("mercredi 2 décembre 2026, 9:30 – 11:00");
    const night: CalendarEventDto = {
      ...meeting,
      times: {
        kind: "timed",
        start: "2026-12-02T22:00:00",
        start_zone: "Europe/Paris",
        end: "2026-12-03T06:00:00",
        end_zone: "Europe/Paris",
      },
    };
    expect(eventWhen(night.times, "fr")).toBe("du 2 décembre 2026 22:00 au 3 décembre 2026 6:00");
    expect(eventWhen(allDay("2026-12-24", "2026-12-24").times, "fr")).toBe(
      "jeudi 24 décembre 2026, journée entière",
    );
    expect(eventWhen(allDay("2026-12-21", "2026-12-24").times, "fr")).toBe(
      "du 21 décembre 2026 au 24 décembre 2026, journée entière",
    );
  });

  it("fuseaux proposés : ceux du système, plus ceux de l'événement", () => {
    const zones = timeZoneChoices(["Mars/Olympus", "Europe/Paris"]);
    expect(zones).toContain("Europe/Paris");
    expect(zones).toContain("UTC");
    expect(zones).toContain("Mars/Olympus");
    expect(new Set(zones).size).toBe(zones.length);
  });
});

describe("événements répétés", () => {
  const key = { kind: "zoned", local: "2026-12-09T09:30:00", zone: "Europe/Paris" } as const;
  const weekly: CalendarEventDto = {
    ...meeting,
    times: {
      kind: "timed",
      start: "2026-12-09T09:30:00",
      start_zone: "Europe/Paris",
      end: "2026-12-09T11:00:00",
      end_zone: "Europe/Paris",
    },
    occurrence: key,
    repeat: {
      kind: "simple",
      repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "never" } },
    },
  };

  it("un nouvel événement répété envoie sa répétition", async () => {
    const { api, editor } = setup();
    editor.newEvent("2026-12-02", 0);
    editor.setRepeatPreset("weekly");
    await editor.save();
    expect(api.createCalendarEvent.mock.calls[0]?.[1].repeat).toEqual({
      kind: "simple",
      repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "never" } },
    });
  });

  it("une occurrence s'ouvre à sa date ; sa répétition se relit", async () => {
    const { api, editor } = setup(weekly);
    await editor.show(2, "abc@norelly", key);
    expect(api.getCalendarOccurrence).toHaveBeenCalledWith(2, "abc@norelly", key, "Europe/Paris");
    expect(api.getCalendarEvent).not.toHaveBeenCalled();
    editor.edit();
    expect(editor.form.repeat.preset).toBe("weekly");
    expect(editor.form.startDate).toBe("2026-12-09");
  });

  it("modifier une occurrence demande la portée, puis l'envoie", async () => {
    const { api, editor, saved } = setup(weekly);
    await editor.show(2, "abc@norelly", key);
    editor.edit();
    editor.form.title = "Exception";
    const saving = editor.save();
    expect(editor.scope.open).toBe(true);
    expect(editor.scope.action).toBe("edit");
    expect(editor.scope.choices).toEqual(["this", "following", "all"]);
    editor.scope.confirm();
    expect(await saving).toBe(true);
    expect(api.updateCalendarOccurrence).toHaveBeenCalledWith(
      2,
      "abc@norelly",
      { occurrence: key, scope: "this" },
      2,
      "Europe/Paris",
      expect.objectContaining({ title: "Exception", repeat: expect.anything() }),
    );
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
    expect(saved).toHaveBeenCalledTimes(1);
  });

  it("portée annulée : rien n'est envoyé, le dialogue reste ouvert", async () => {
    const { api, editor } = setup(weekly);
    await editor.show(2, "abc@norelly", key);
    editor.edit();
    const saving = editor.save();
    editor.scope.cancel();
    expect(await saving).toBe(false);
    expect(api.updateCalendarOccurrence).not.toHaveBeenCalled();
    expect(editor.mode).toBe("edit");
  });

  it("répétition ou agenda changés : « cet événement » n'est pas proposé", async () => {
    const { editor } = setup(weekly);
    await editor.show(2, "abc@norelly", key);
    editor.edit();
    editor.setRepeatPreset("daily");
    void editor.save();
    expect(editor.scope.choices).toEqual(["following", "all"]);
    editor.scope.cancel();
    editor.setRepeatPreset("weekly");
    editor.form.calendar = 5;
    void editor.save();
    expect(editor.scope.choices).toEqual(["following", "all"]);
    editor.scope.cancel();
  });

  it("supprimer une occurrence demande la portée", async () => {
    const { api, editor, saved } = setup(weekly);
    await editor.show(2, "abc@norelly", key);
    const removing = editor.remove();
    expect(editor.scope.open).toBe(true);
    expect(editor.scope.action).toBe("delete");
    editor.scope.choice = "following";
    editor.scope.confirm();
    expect(await removing).toBe(true);
    expect(api.deleteCalendarOccurrence).toHaveBeenCalledWith(2, "abc@norelly", {
      occurrence: key,
      scope: "following",
    });
    expect(api.deleteCalendarEvent).not.toHaveBeenCalled();
    expect(saved).toHaveBeenCalledTimes(1);
    expect(editor.mode).toBe("closed");
  });

  it("le bouton Supprimer d'une occurrence pose directement la question", async () => {
    const { api, editor } = setup(weekly);
    await editor.show(2, "abc@norelly", key);
    editor.askDelete();
    expect(editor.confirmingDelete).toBe(false);
    expect(editor.scope.open).toBe(true);
    editor.scope.cancel();
    await Promise.resolve();
    expect(api.deleteCalendarOccurrence).not.toHaveBeenCalled();
  });
});

// Glisser un événement : créneau d'arrivée au quart d'heure, nouvelle fin,
// événements passant minuit, journée entière déplacée dans le bandeau,
// décalage appliqué à la saisie.
import { describe, expect, it } from "vitest";
import {
  addMinutes,
  bandDayAt,
  gridPointAt,
  movedBandSpan,
  movedSpan,
  resizedSpan,
  shiftedForm,
  snapToQuarter,
  spanDelta,
} from "./calendar-drag";
import type { EventForm } from "./event-editor.svelte";
import { emptyRepeat } from "./repeat";

const at = (time: string): number => {
  const [h, m] = time.split(":").map(Number);
  return (h ?? 0) * 60 + (m ?? 0);
};

const point = (day: string, time: string) => ({ day, minutes: at(time) });

describe("pas du quart d'heure", () => {
  it("arrondit au quart d'heure le plus proche", () => {
    expect(snapToQuarter(at("10:07"))).toBe(at("10:00"));
    expect(snapToQuarter(at("10:08"))).toBe(at("10:15"));
    expect(snapToQuarter(at("10:52"))).toBe(at("10:45"));
    expect(snapToQuarter(-7)).toBe(0);
    expect(snapToQuarter(-8)).toBe(-15);
  });

  it("ajoute des minutes à une heure murale, en changeant de jour", () => {
    expect(addMinutes("2026-12-02T09:30:00", 45)).toBe("2026-12-02T10:15:00");
    expect(addMinutes("2026-12-02T23:30:00", 60)).toBe("2026-12-03T00:30:00");
    expect(addMinutes("2026-12-01T00:15:00", -30)).toBe("2026-11-30T23:45:00");
    expect(addMinutes("2026-12-31T12:00:00", 3 * 1440)).toBe("2027-01-03T12:00:00");
  });
});

describe("déplacer un événement", () => {
  const meeting = { start: "2026-12-02T09:00:00", end: "2026-12-02T10:30:00" };

  it("suit le pointeur au quart d'heure près, durée gardée", () => {
    // Saisi à 9:20, lâché à 11:12 : +1:52, soit un début à 10:52, arrondi à 10:45.
    expect(movedSpan(meeting, point("2026-12-02", "09:20"), point("2026-12-02", "11:12"))).toEqual({
      start: "2026-12-02T10:45:00",
      end: "2026-12-02T12:15:00",
    });
  });

  it("un début hors du pas se cale sur le quart d'heure", () => {
    const odd = { start: "2026-12-02T09:10:00", end: "2026-12-02T09:50:00" };
    expect(movedSpan(odd, point("2026-12-02", "09:30"), point("2026-12-02", "10:30"))).toEqual({
      start: "2026-12-02T10:15:00",
      end: "2026-12-02T10:55:00",
    });
  });

  it("change de jour dans la vue semaine, à la même heure", () => {
    expect(movedSpan(meeting, point("2026-12-02", "09:30"), point("2026-12-04", "09:30"))).toEqual({
      start: "2026-12-04T09:00:00",
      end: "2026-12-04T10:30:00",
    });
    expect(movedSpan(meeting, point("2026-12-02", "09:30"), point("2026-11-30", "14:30"))).toEqual({
      start: "2026-11-30T14:00:00",
      end: "2026-11-30T15:30:00",
    });
  });

  it("un événement poussé en fin de journée passe minuit", () => {
    expect(movedSpan(meeting, point("2026-12-02", "09:00"), point("2026-12-02", "23:00"))).toEqual({
      start: "2026-12-02T23:00:00",
      end: "2026-12-03T00:30:00",
    });
  });

  it("un événement qui passe minuit, saisi par sa suite, garde sa durée", () => {
    const night = { start: "2026-12-02T22:00:00", end: "2026-12-03T02:00:00" };
    // Saisi le 3 à 1:00 (sa suite), lâché le 3 à 2:00 : une heure plus tard.
    expect(movedSpan(night, point("2026-12-03", "01:00"), point("2026-12-03", "02:00"))).toEqual({
      start: "2026-12-02T23:00:00",
      end: "2026-12-03T03:00:00",
    });
  });

  it("pas de mouvement : rien ne change", () => {
    expect(movedSpan(meeting, point("2026-12-02", "09:40"), point("2026-12-02", "09:40"))).toEqual(
      meeting,
    );
  });
});

describe("redimensionner par le bord bas", () => {
  const meeting = { start: "2026-12-02T09:00:00", end: "2026-12-02T10:00:00" };

  it("la fin suit le pointeur au quart d'heure près, début gardé", () => {
    expect(resizedSpan(meeting, point("2026-12-02", "11:22"))).toEqual({
      start: "2026-12-02T09:00:00",
      end: "2026-12-02T11:15:00",
    });
  });

  it("au moins un quart d'heure, jamais une fin avant le début", () => {
    expect(resizedSpan(meeting, point("2026-12-02", "09:05"))).toEqual({
      start: "2026-12-02T09:00:00",
      end: "2026-12-02T09:15:00",
    });
    expect(resizedSpan(meeting, point("2026-12-02", "07:00"))).toEqual({
      start: "2026-12-02T09:00:00",
      end: "2026-12-02T09:15:00",
    });
    expect(resizedSpan(meeting, point("2026-12-01", "15:00"))).toEqual({
      start: "2026-12-02T09:00:00",
      end: "2026-12-02T09:15:00",
    });
  });

  it("tirée jusqu'au lendemain, la fin passe minuit", () => {
    expect(resizedSpan(meeting, point("2026-12-03", "01:30"))).toEqual({
      start: "2026-12-02T09:00:00",
      end: "2026-12-03T01:30:00",
    });
    expect(resizedSpan(meeting, point("2026-12-02", "24:00"))).toEqual({
      start: "2026-12-02T09:00:00",
      end: "2026-12-03T00:00:00",
    });
  });
});

describe("journée entière dans le bandeau", () => {
  it("se déplace par jour", () => {
    const holiday = { start: "2026-12-24T00:00:00", end: "2026-12-26T00:00:00" };
    expect(movedBandSpan(holiday, "2026-12-25", "2026-12-28")).toEqual({
      start: "2026-12-27T00:00:00",
      end: "2026-12-29T00:00:00",
    });
    expect(movedBandSpan(holiday, "2026-12-24", "2026-12-22")).toEqual({
      start: "2026-12-22T00:00:00",
      end: "2026-12-24T00:00:00",
    });
  });

  it("un long événement à heures garde ses heures", () => {
    const trip = { start: "2026-12-02T18:00:00", end: "2026-12-04T08:00:00" };
    expect(movedBandSpan(trip, "2026-12-03", "2026-12-04")).toEqual({
      start: "2026-12-03T18:00:00",
      end: "2026-12-05T08:00:00",
    });
  });
});

describe("point de la grille sous le pointeur", () => {
  const columns = [
    { day: "2026-11-30", left: 100, right: 200, top: 50, height: 1440 },
    { day: "2026-12-01", left: 200, right: 300, top: 50, height: 1440 },
    { day: "2026-12-02", left: 300, right: 400, top: 50, height: 1440 },
  ];

  it("lit le jour de la colonne et l'heure sous le pointeur", () => {
    expect(gridPointAt(250, 50 + 600, columns)).toEqual({ day: "2026-12-01", minutes: 600 });
    expect(gridPointAt(399, 50 + 720, columns)).toEqual({ day: "2026-12-02", minutes: 720 });
  });

  it("hors de la grille : le jour et l'heure les plus proches", () => {
    expect(gridPointAt(20, 0, columns)).toEqual({ day: "2026-11-30", minutes: 0 });
    expect(gridPointAt(900, 5000, columns)).toEqual({ day: "2026-12-02", minutes: 1440 });
  });

  it("à mi-hauteur d'une colonne plus petite que la journée", () => {
    const small = [{ day: "2026-12-02", left: 0, right: 100, top: 0, height: 720 }];
    expect(gridPointAt(50, 360, small)).toEqual({ day: "2026-12-02", minutes: 720 });
  });

  it("aucune colonne : aucun point", () => {
    expect(gridPointAt(0, 0, [])).toBeNull();
  });

  it("dans le bandeau, le jour sous le pointeur", () => {
    const days = ["2026-11-30", "2026-12-01", "2026-12-02"];
    const box = { left: 100, right: 400 };
    expect(bandDayAt(150, box, days)).toBe("2026-11-30");
    expect(bandDayAt(350, box, days)).toBe("2026-12-02");
    expect(bandDayAt(10, box, days)).toBe("2026-11-30");
    expect(bandDayAt(1000, box, days)).toBe("2026-12-02");
    expect(bandDayAt(150, box, [])).toBeNull();
  });
});

describe("décalage appliqué à la saisie de l'événement", () => {
  const form = (patch: Partial<EventForm>): EventForm => ({
    title: "Point",
    calendar: 2,
    allDay: false,
    startDate: "2026-12-02",
    startTime: "09:00",
    endDate: "2026-12-02",
    endTime: "10:30",
    zone: "Europe/Paris",
    endZone: "Europe/Paris",
    location: "",
    description: "",
    conference: "",
    transparency: "busy",
    mail: null,
    repeat: emptyRepeat(),
    reminders: [],
    attendees: [],
    sender: null,
    ...patch,
  });

  it("décalage de début et de fin entre deux positions", () => {
    expect(
      spanDelta(
        { start: "2026-12-02T09:00:00", end: "2026-12-02T10:30:00" },
        { start: "2026-12-03T10:15:00", end: "2026-12-03T11:45:00" },
      ),
    ).toEqual({ start: 1440 + 75, end: 1440 + 75 });
    expect(
      spanDelta(
        { start: "2026-12-02T09:00:00", end: "2026-12-02T10:30:00" },
        { start: "2026-12-02T09:00:00", end: "2026-12-02T09:15:00" },
      ),
    ).toEqual({ start: 0, end: -75 });
  });

  it("déplace l'heure de début et de fin, en changeant de jour si besoin", () => {
    const moved = shiftedForm(form({}), 15 * 60, 15 * 60);
    expect([moved.startDate, moved.startTime, moved.endDate, moved.endTime]).toEqual([
      "2026-12-03",
      "00:00",
      "2026-12-03",
      "01:30",
    ]);
    expect(moved.zone).toBe("Europe/Paris");
    expect(moved.title).toBe("Point");
  });

  it("redimensionne : seule la fin bouge", () => {
    const resized = shiftedForm(form({}), 0, 30);
    expect([resized.startDate, resized.startTime, resized.endDate, resized.endTime]).toEqual([
      "2026-12-02",
      "09:00",
      "2026-12-02",
      "11:00",
    ]);
  });

  it("journée entière : décalée par jour, sans toucher aux heures proposées", () => {
    const allDay = form({
      allDay: true,
      startDate: "2026-12-24",
      endDate: "2026-12-25",
      startTime: "09:00",
      endTime: "10:00",
    });
    const moved = shiftedForm(allDay, 3 * 1440, 3 * 1440);
    expect([moved.startDate, moved.endDate, moved.startTime, moved.endTime]).toEqual([
      "2026-12-27",
      "2026-12-28",
      "09:00",
      "10:00",
    ]);
  });
});

import { describe, expect, it } from "vitest";
import {
  MIN_EVENT_MINUTES,
  bandRows,
  bandSpan,
  inBand,
  layoutColumns,
  layoutDay,
  timedSegments,
} from "./calendar-layout";

const at = (minutes: string): number => {
  const [h, m] = minutes.split(":").map(Number);
  return (h ?? 0) * 60 + (m ?? 0);
};

const item = (key: string, start: string, end: string) => ({ key, start: at(start), end: at(end) });

/** Placement par clé, pour des assertions lisibles. */
function placed(items: ReturnType<typeof item>[]) {
  return Object.fromEntries(
    layoutColumns(items).map((p) => [p.key, [p.column, p.columns, p.span]]),
  );
}

describe("chevauchements d'une journée", () => {
  it("un événement seul occupe toute la largeur", () => {
    expect(placed([item("a", "09:00", "10:00")])).toEqual({ a: [0, 1, 1] });
  });

  it("deux événements qui se suivent ne se partagent pas la largeur", () => {
    expect(placed([item("a", "09:00", "10:00"), item("b", "10:00", "11:00")])).toEqual({
      a: [0, 1, 1],
      b: [0, 1, 1],
    });
  });

  it("deux événements qui se chevauchent côte à côte", () => {
    expect(placed([item("b", "09:30", "10:30"), item("a", "09:00", "10:00")])).toEqual({
      a: [0, 2, 1],
      b: [1, 2, 1],
    });
  });

  it("une colonne libérée est reprise, et un événement s'étend sur les colonnes libres", () => {
    // a 9-12 ; b 9-10 ; c 10-11 reprend la colonne de b ; d 9:30-10:30
    // ouvre une troisième colonne ; e 11-12 s'étend sur les deux libres.
    expect(
      placed([
        item("a", "09:00", "12:00"),
        item("b", "09:00", "10:00"),
        item("d", "09:30", "10:30"),
        item("c", "10:00", "11:00"),
        item("e", "11:00", "12:00"),
      ]),
    ).toEqual({
      a: [0, 3, 1],
      b: [1, 3, 1],
      d: [2, 3, 1],
      c: [1, 3, 1],
      e: [1, 3, 2],
    });
  });

  it("les groupes indépendants gardent chacun leur largeur", () => {
    expect(
      placed([
        item("a", "09:00", "10:00"),
        item("b", "09:00", "10:00"),
        item("c", "14:00", "15:00"),
      ]),
    ).toEqual({ a: [0, 2, 1], b: [1, 2, 1], c: [0, 1, 1] });
  });

  it("un événement très court compte pour une durée minimale lisible", () => {
    expect(MIN_EVENT_MINUTES).toBeGreaterThan(0);
    expect(placed([item("a", "09:00", "09:00"), item("b", "09:10", "09:40")])).toEqual({
      a: [0, 2, 1],
      b: [1, 2, 1],
    });
  });

  it("l'ordre d'entrée ne change pas le placement", () => {
    const items = [
      item("a", "08:00", "09:30"),
      item("b", "09:00", "10:00"),
      item("c", "09:15", "11:00"),
      item("d", "10:00", "10:30"),
    ];
    expect(placed([...items].reverse())).toEqual(placed(items));
  });
});

const days = ["2026-11-30", "2026-12-01", "2026-12-02"];

describe("tâches à heure fixe parmi les événements", () => {
  const task = (key: string, due: string) => ({ key, due: at(due) });
  const day = (events: ReturnType<typeof item>[], tasks: ReturnType<typeof task>[]) =>
    Object.fromEntries(layoutDay(events, tasks).map((p) => [p.key, [p.column, p.columns, p.span]]));

  it("une tâche et un événement simultanés se partagent la largeur", () => {
    expect(day([item("réunion", "13:00", "14:00")], [task("rapport", "13:00")])).toEqual({
      réunion: [0, 2, 1],
      rapport: [1, 2, 1],
    });
  });

  it("une tâche au milieu d'un événement ne le recouvre pas", () => {
    expect(day([item("réunion", "13:00", "14:00")], [task("rapport", "13:30")])).toEqual({
      réunion: [0, 2, 1],
      rapport: [1, 2, 1],
    });
  });

  it("une tâche seule occupe toute la largeur, même près d'un événement", () => {
    expect(day([item("réunion", "13:00", "14:00")], [task("rapport", "14:00")])).toEqual({
      réunion: [0, 1, 1],
      rapport: [0, 1, 1],
    });
  });

  it("une tâche occupe la hauteur de sa pastille : deux échéances proches côte à côte", () => {
    expect(day([], [task("a", "13:00"), task("b", "13:20")])).toEqual({
      a: [0, 2, 1],
      b: [1, 2, 1],
    });
  });

  it("une tâche juste avant minuit reste dans la journée", () => {
    expect(day([item("veille", "23:30", "23:59")], [task("tard", "23:45")])).toEqual({
      veille: [0, 2, 1],
      tard: [1, 2, 1],
    });
  });
});

describe("répartition sur les jours affichés", () => {
  it("un événement dans la journée donne un segment", () => {
    expect(
      timedSegments({ start: "2026-12-01T09:30:00", end: "2026-12-01T10:15:00" }, days),
    ).toEqual([{ day: "2026-12-01", start: 570, end: 615, startsBefore: false, endsAfter: false }]);
  });

  it("un événement qui passe minuit est coupé en deux", () => {
    expect(
      timedSegments({ start: "2026-11-30T22:00:00", end: "2026-12-01T01:00:00" }, days),
    ).toEqual([
      { day: "2026-11-30", start: 1320, end: 1440, startsBefore: false, endsAfter: true },
      { day: "2026-12-01", start: 0, end: 60, startsBefore: true, endsAfter: false },
    ]);
  });

  it("hors des jours affichés : rien ; durée nulle : gardée", () => {
    expect(
      timedSegments({ start: "2026-12-05T09:00:00", end: "2026-12-05T10:00:00" }, days),
    ).toEqual([]);
    expect(
      timedSegments({ start: "2026-12-02T09:00:00", end: "2026-12-02T09:00:00" }, days),
    ).toEqual([{ day: "2026-12-02", start: 540, end: 540, startsBefore: false, endsAfter: false }]);
  });
});

describe("bandeau de la journée entière", () => {
  it("journées entières et événements d'au moins 24 heures y vont", () => {
    expect(
      inBand({ all_day: true, start: "2026-12-01T00:00:00", end: "2026-12-02T00:00:00" }),
    ).toBe(true);
    expect(
      inBand({ all_day: false, start: "2026-12-01T09:00:00", end: "2026-12-02T09:00:00" }),
    ).toBe(true);
    expect(
      inBand({ all_day: false, start: "2026-12-01T22:00:00", end: "2026-12-02T08:00:00" }),
    ).toBe(false);
  });

  it("étendue sur les jours affichés, fin exclue, coupée aux bords", () => {
    expect(
      bandSpan({ all_day: true, start: "2026-12-01T00:00:00", end: "2026-12-02T00:00:00" }, days),
    ).toEqual({ first: 1, last: 1, startsBefore: false, endsAfter: false });
    expect(
      bandSpan({ all_day: true, start: "2026-11-20T00:00:00", end: "2026-12-10T00:00:00" }, days),
    ).toEqual({ first: 0, last: 2, startsBefore: true, endsAfter: true });
    expect(
      bandSpan({ all_day: false, start: "2026-11-30T09:00:00", end: "2026-12-01T12:00:00" }, days),
    ).toEqual({ first: 0, last: 1, startsBefore: false, endsAfter: false });
    expect(
      bandSpan({ all_day: true, start: "2026-12-05T00:00:00", end: "2026-12-06T00:00:00" }, days),
    ).toBeNull();
  });

  it("les barres qui se recouvrent passent sur des lignes différentes", () => {
    const rows = bandRows([
      { key: "a", first: 0, last: 2 },
      { key: "b", first: 1, last: 1 },
      { key: "c", first: 2, last: 2 },
      { key: "d", first: 0, last: 0 },
    ]);
    expect(Object.fromEntries(rows.map((r) => [r.key, r.row]))).toEqual({
      a: 0,
      b: 1,
      c: 1,
      d: 1,
    });
  });
});

import { describe, expect, it } from "vitest";
import { monthWeekLayout, type MonthEvent } from "./calendar-month";

/** Semaine du lundi 30 novembre au dimanche 6 décembre 2026. */
const week = [
  "2026-11-30",
  "2026-12-01",
  "2026-12-02",
  "2026-12-03",
  "2026-12-04",
  "2026-12-05",
  "2026-12-06",
];

const event = (key: string, start: string, end: string, all_day = false): MonthEvent => ({
  key,
  start,
  end,
  all_day,
});

const summary = (layout: ReturnType<typeof monthWeekLayout>) =>
  layout.items.map((i) => `${i.key}:${i.first}-${i.last}@${i.row}`);

describe("vue mois : placement d'une semaine", () => {
  it("un événement à l'heure occupe son jour, une journée entière ou un long événement une barre", () => {
    const layout = monthWeekLayout(
      [
        event("rdv", "2026-12-01T10:00:00", "2026-12-01T11:00:00"),
        event("conges", "2026-12-02T00:00:00", "2026-12-05T00:00:00", true),
        event("salon", "2026-12-04T09:00:00", "2026-12-06T18:00:00"),
      ],
      week,
      4,
    );
    expect(summary(layout)).toEqual(["conges:2-4@0", "salon:4-6@1", "rdv:1-1@0"]);
    expect(layout.more).toEqual([0, 0, 0, 0, 0, 0, 0]);
  });

  it("barres avant les événements à l'heure, plus longues d'abord ; à l'heure par début", () => {
    const layout = monthWeekLayout(
      [
        event("tard", "2026-12-01T18:00:00", "2026-12-01T19:00:00"),
        event("tot", "2026-12-01T08:00:00", "2026-12-01T09:00:00"),
        event("court", "2026-12-01T00:00:00", "2026-12-02T00:00:00", true),
        event("long", "2026-12-01T00:00:00", "2026-12-04T00:00:00", true),
      ],
      week,
      5,
    );
    expect(summary(layout)).toEqual(["long:1-3@0", "court:1-1@1", "tot:1-1@2", "tard:1-1@3"]);
  });

  it("ce qui déborde d'une semaine est coupé à ses bords et le signale", () => {
    const layout = monthWeekLayout(
      [event("voyage", "2026-11-27T00:00:00", "2026-12-09T00:00:00", true)],
      week,
      3,
    );
    expect(layout.items).toEqual([
      expect.objectContaining({
        key: "voyage",
        first: 0,
        last: 6,
        startsBefore: true,
        endsAfter: true,
      }),
    ]);
  });

  it("hors de la semaine : ignoré", () => {
    const layout = monthWeekLayout(
      [
        event("avant", "2026-11-29T10:00:00", "2026-11-29T11:00:00"),
        event("apres", "2026-12-07T00:00:00", "2026-12-08T00:00:00", true),
      ],
      week,
      3,
    );
    expect(layout.items).toEqual([]);
  });

  it("« +N autres » quand un jour ne peut pas tout montrer : la dernière ligne lui revient", () => {
    const layout = monthWeekLayout(
      [
        event("a", "2026-12-01T08:00:00", "2026-12-01T09:00:00"),
        event("b", "2026-12-01T09:00:00", "2026-12-01T10:00:00"),
        event("c", "2026-12-01T10:00:00", "2026-12-01T11:00:00"),
        event("d", "2026-12-01T11:00:00", "2026-12-01T12:00:00"),
        event("seul", "2026-12-02T11:00:00", "2026-12-02T12:00:00"),
      ],
      week,
      3,
    );
    expect(layout.items.filter((i) => i.visible).map((i) => i.key)).toEqual(["a", "b", "seul"]);
    expect(layout.more).toEqual([0, 2, 0, 0, 0, 0, 0]);
  });

  it("tout tient : aucune ligne réservée", () => {
    const layout = monthWeekLayout(
      [
        event("a", "2026-12-01T08:00:00", "2026-12-01T09:00:00"),
        event("b", "2026-12-01T09:00:00", "2026-12-01T10:00:00"),
        event("c", "2026-12-01T10:00:00", "2026-12-01T11:00:00"),
      ],
      week,
      3,
    );
    expect(layout.items.every((i) => i.visible)).toBe(true);
    expect(layout.more.every((n) => n === 0)).toBe(true);
  });

  it("une barre qui passe sur un jour trop chargé est comptée dans chacun de ses jours cachés", () => {
    const layout = monthWeekLayout(
      [
        event("x", "2026-12-01T08:00:00", "2026-12-01T09:00:00"),
        event("y", "2026-12-01T09:00:00", "2026-12-01T10:00:00"),
        event("barre", "2026-12-01T00:00:00", "2026-12-03T00:00:00", true),
      ],
      week,
      2,
    );
    // Barre en ligne 0 (barres d'abord), x en 1, y en 2 : le 1er déborde,
    // seule la ligne 0 reste, la barre s'y affiche.
    expect(summary(layout)).toEqual(["barre:1-2@0", "x:1-1@1", "y:1-1@2"]);
    expect(layout.items.filter((i) => i.visible).map((i) => i.key)).toEqual(["barre"]);
    expect(layout.more).toEqual([0, 2, 0, 0, 0, 0, 0]);
  });

  it("aucune ligne possible : tout est compté", () => {
    const layout = monthWeekLayout(
      [event("a", "2026-12-01T08:00:00", "2026-12-01T09:00:00")],
      week,
      0,
    );
    expect(layout.items.some((i) => i.visible)).toBe(false);
    expect(layout.more).toEqual([0, 1, 0, 0, 0, 0, 0]);
  });
});

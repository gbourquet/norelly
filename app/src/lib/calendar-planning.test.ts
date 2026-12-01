import { describe, expect, it } from "vitest";
import { planningDays } from "./calendar-planning";

const o = (key: string, start: string, end: string) => ({ key, start, end });

describe("planning : regroupement par jour", () => {
  it("un jour par date de début, dans l'ordre reçu", () => {
    const groups = planningDays(
      [
        o("a", "2026-12-01T08:00:00", "2026-12-01T09:00:00"),
        o("b", "2026-12-01T10:00:00", "2026-12-01T11:00:00"),
        o("c", "2026-12-03T00:00:00", "2026-12-04T00:00:00"),
      ],
      "2026-12-01",
    );
    expect(groups.map((g) => [g.day, g.items.map((i) => i.key)])).toEqual([
      ["2026-12-01", ["a", "b"]],
      ["2026-12-03", ["c"]],
    ]);
  });

  it("un événement déjà commencé est rangé au premier jour du planning", () => {
    const groups = planningDays(
      [
        o("salon", "2026-11-29T09:00:00", "2026-12-02T18:00:00"),
        o("rdv", "2026-12-01T10:00:00", "2026-12-01T11:00:00"),
      ],
      "2026-12-01",
    );
    expect(groups.map((g) => [g.day, g.items.map((i) => i.key)])).toEqual([
      ["2026-12-01", ["salon", "rdv"]],
    ]);
  });

  it("rien : aucun jour", () => {
    expect(planningDays([], "2026-12-01")).toEqual([]);
  });
});

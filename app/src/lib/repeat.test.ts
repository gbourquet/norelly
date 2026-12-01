// Répétition dans le dialogue et sur la fiche : choix de la liste,
// répétition personnalisée, règle reçue gardée, résumé lisible.
import { describe, expect, it } from "vitest";
import {
  emptyRepeat,
  presetLabel,
  repeatFormOf,
  repeatInputOf,
  repeatSummary,
  weekdayDto,
  weekdayName,
  withPreset,
} from "./repeat";
import type { RepeatDto, RepeatEndDto } from "./ipc/api";

// Mardi 1er décembre 2026.
const TUESDAY = "2026-12-01";

describe("choix de la liste", () => {
  it("un nouvel événement ne se répète pas", () => {
    expect(repeatInputOf(emptyRepeat())).toEqual({ kind: "never" });
  });

  it("chaque jour, semaine, mois, année : une période, sans fin", () => {
    for (const preset of ["daily", "weekly", "monthly", "yearly"] as const) {
      expect(repeatInputOf({ ...emptyRepeat(), preset })).toEqual({
        kind: "simple",
        repeat: { frequency: preset, interval: 1, weekdays: [], end: { kind: "never" } },
      });
    }
  });

  it("libellés selon le jour du début", () => {
    expect(weekdayDto(TUESDAY)).toBe("tuesday");
    expect(presetLabel("daily", TUESDAY, "fr")).toBe("Chaque jour");
    expect(presetLabel("weekly", TUESDAY, "fr")).toBe("Chaque semaine le mardi");
    expect(presetLabel("monthly", TUESDAY, "fr")).toBe("Chaque mois le 1");
    expect(presetLabel("yearly", TUESDAY, "fr")).toBe("Chaque année le 1er décembre");
    expect(weekdayName("sunday", "fr", "short")).toBe("dim.");
  });
});

describe("répétition personnalisée", () => {
  it("part du choix précédent et du jour du début", () => {
    const weekly = { ...emptyRepeat(), preset: "weekly" as const };
    const custom = withPreset(weekly, "custom", TUESDAY);
    expect(custom).toMatchObject({ preset: "custom", frequency: "weekly", weekdays: ["tuesday"] });
    const daily = withPreset({ ...emptyRepeat(), preset: "daily" }, "custom", TUESDAY);
    expect(daily.frequency).toBe("daily");
  });

  it("intervalle, jours triés, fin à une date ou après N fois", () => {
    const form = {
      ...withPreset(emptyRepeat(), "custom", TUESDAY),
      frequency: "weekly" as const,
      interval: 2,
      weekdays: ["thursday", "tuesday"] as ("thursday" | "tuesday")[],
      end: "after" as const,
      count: 10,
    };
    expect(repeatInputOf(form)).toEqual({
      kind: "simple",
      repeat: {
        frequency: "weekly",
        interval: 2,
        weekdays: ["tuesday", "thursday"],
        end: { kind: "after", count: 10 },
      },
    });
    expect(repeatInputOf({ ...form, end: "on_date", until: "2027-03-31" })).toMatchObject({
      repeat: { end: { kind: "on_date", date: { year: 2027, month: 3, day: 31 } } },
    });
    // Jours seulement pour une répétition hebdomadaire.
    expect(repeatInputOf({ ...form, frequency: "monthly" })).toMatchObject({
      repeat: { frequency: "monthly", weekdays: [] },
    });
    expect(() => repeatInputOf({ ...form, end: "on_date", until: "" })).toThrow(RangeError);
  });
});

describe("répétition lue", () => {
  it("un choix de la liste quand il y en a un", () => {
    const weekly: RepeatDto = {
      kind: "simple",
      repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "never" } },
    };
    expect(repeatFormOf(weekly, TUESDAY).preset).toBe("weekly");
    expect(repeatFormOf({ kind: "never" }, TUESDAY).preset).toBe("never");
  });

  it("personnalisée sinon, champs remplis", () => {
    const counted: RepeatDto = {
      kind: "simple",
      repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "after", count: 10 } },
    };
    expect(repeatFormOf(counted, TUESDAY)).toMatchObject({
      preset: "custom",
      weekdays: ["tuesday"],
      end: "after",
      count: 10,
    });
    const until: RepeatDto = {
      kind: "simple",
      repeat: {
        frequency: "monthly",
        interval: 3,
        weekdays: [],
        end: { kind: "on_date", date: { year: 2027, month: 6, day: 30 } },
      },
    };
    expect(repeatFormOf(until, TUESDAY)).toMatchObject({
      preset: "custom",
      frequency: "monthly",
      interval: 3,
      end: "on_date",
      until: "2027-06-30",
    });
  });

  it("une règle reçue d'ailleurs est gardée telle quelle", () => {
    const custom: RepeatDto = {
      kind: "custom",
      frequency: "monthly",
      interval: 1,
      end: { kind: "never" },
    };
    const form = repeatFormOf(custom, TUESDAY);
    expect(form.preset).toBe("kept");
    expect(repeatInputOf(form)).toEqual({ kind: "keep" });
    // On peut la remplacer par un choix, puis y revenir.
    const daily = withPreset(form, "daily", TUESDAY);
    expect(repeatInputOf(daily)).toMatchObject({ kind: "simple" });
    expect(repeatInputOf(withPreset(daily, "kept", TUESDAY))).toEqual({ kind: "keep" });
    // Rien à garder pour un événement qui n'en a pas.
    expect(withPreset(emptyRepeat(), "kept", TUESDAY).preset).toBe("never");
  });
});

describe("résumé de la fiche", () => {
  it("dit la répétition et sa fin", () => {
    expect(repeatSummary({ kind: "never" }, TUESDAY, "fr")).toBe("");
    const weekly = (end: RepeatEndDto): RepeatDto => ({
      kind: "simple",
      repeat: { frequency: "weekly", interval: 1, weekdays: [], end },
    });
    expect(repeatSummary(weekly({ kind: "after", count: 10 }), TUESDAY, "fr")).toBe(
      "Chaque semaine le mardi, 10 fois",
    );
    expect(
      repeatSummary(
        weekly({ kind: "on_date", date: { year: 2027, month: 3, day: 31 } }),
        TUESDAY,
        "fr",
      ),
    ).toBe("Chaque semaine le mardi, jusqu'au 31 mars 2027");
    expect(
      repeatSummary(
        {
          kind: "simple",
          repeat: {
            frequency: "weekly",
            interval: 2,
            weekdays: ["tuesday", "thursday"],
            end: { kind: "never" },
          },
        },
        TUESDAY,
        "fr",
      ),
    ).toBe("Toutes les 2 semaines le mardi et jeudi");
    expect(
      repeatSummary(
        { kind: "custom", frequency: "monthly", interval: 1, end: { kind: "after", count: 4 } },
        TUESDAY,
        "fr",
      ),
    ).toBe("Répétition personnalisée, 4 fois");
  });
});

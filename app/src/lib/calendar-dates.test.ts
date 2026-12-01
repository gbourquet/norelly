import { describe, expect, it } from "vitest";
import {
  addDays,
  addMonths,
  civilDate,
  daysBetween,
  firstDayOfWeek,
  isoDate,
  minutesOfDay,
  monthGrid,
  parseIsoDate,
  startOfMonth,
  startOfWeek,
  weekdayOf,
} from "./calendar-dates";

describe("dates civiles de l'agenda", () => {
  it("lit et écrit une date AAAA-MM-JJ", () => {
    expect(parseIsoDate("2026-12-01")).toEqual({ year: 2026, month: 12, day: 1 });
    expect(isoDate({ year: 2026, month: 3, day: 9 })).toBe("2026-03-09");
    expect(() => parseIsoDate("2026-13-01")).toThrow();
    expect(() => parseIsoDate("demain")).toThrow();
  });

  it("date locale d'un instant (fuseau du système)", () => {
    expect(civilDate(new Date(2026, 11, 1, 23, 59))).toBe("2026-12-01");
  });

  it("ajoute des jours en franchissant mois, années et années bissextiles", () => {
    expect(addDays("2026-12-31", 1)).toBe("2027-01-01");
    expect(addDays("2028-02-28", 1)).toBe("2028-02-29");
    expect(addDays("2026-03-01", -1)).toBe("2026-02-28");
    expect(addDays("2026-03-29", 7)).toBe("2026-04-05");
    expect(daysBetween("2026-11-30", "2026-12-07")).toBe(7);
  });

  it("ajoute des mois au premier du mois", () => {
    expect(addMonths("2026-12-01", 1)).toBe("2027-01-01");
    expect(addMonths("2026-01-01", -1)).toBe("2025-12-01");
    expect(startOfMonth("2026-12-17")).toBe("2026-12-01");
  });

  it("jour de la semaine : 1 lundi … 7 dimanche", () => {
    expect(weekdayOf("2026-11-30")).toBe(1);
    expect(weekdayOf("2026-12-06")).toBe(7);
  });

  it("début de semaine selon le premier jour", () => {
    // Mardi 1er décembre 2026.
    expect(startOfWeek("2026-12-01", 1)).toBe("2026-11-30");
    expect(startOfWeek("2026-12-01", 7)).toBe("2026-11-29");
    expect(startOfWeek("2026-11-29", 7)).toBe("2026-11-29");
    expect(startOfWeek("2026-11-29", 1)).toBe("2026-11-23");
  });

  it("premier jour de la semaine selon la langue", () => {
    expect(firstDayOfWeek("fr")).toBe(1);
    expect(firstDayOfWeek("en")).toBe(7);
    expect(firstDayOfWeek("en-GB")).toBe(1);
  });

  it("grille d'un mois : six semaines complètes", () => {
    const grid = monthGrid("2026-12-01", 1);
    expect(grid).toHaveLength(6);
    expect(grid.every((week) => week.length === 7)).toBe(true);
    expect(grid[0]?.[0]).toBe("2026-11-30");
    expect(grid[5]?.[6]).toBe("2027-01-10");
    expect(monthGrid("2026-12-01", 7)[0]?.[0]).toBe("2026-11-29");
  });

  it("minutes depuis minuit d'une heure murale", () => {
    expect(minutesOfDay("2026-12-01T09:30:00")).toBe(570);
    expect(minutesOfDay("2026-12-01T00:00:00")).toBe(0);
  });
});

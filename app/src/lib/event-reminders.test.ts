// Rappels d'un événement côté présentation : choix proposés, libellés,
// rappel par défaut, ajout du suivant.
import { beforeEach, describe, expect, it } from "vitest";
import {
  MAX_REMINDERS,
  beforeStart,
  defaultReminders,
  nextReminder,
  reminderChoices,
  reminderKey,
  reminderLabel,
  reminderOfKey,
} from "./event-reminders";
import type { ReminderDto } from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const relative = (seconds: number, fromEnd = false): ReminderDto => ({
  kind: "relative",
  seconds,
  from_end: fromEnd,
});

describe("rappels d'un événement", () => {
  beforeEach(() => setLocale("fr", { reload: false }));

  it("rappel avant le début, en minutes", () => {
    expect(beforeStart(10)).toEqual(relative(-600));
    expect(beforeStart(0)).toEqual(relative(0));
  });

  it("clé de choix aller-retour", () => {
    const absolute: ReminderDto = { kind: "absolute", utc: "2026-12-01T08:30:00" };
    for (const reminder of [relative(-600), relative(300, true), absolute]) {
      expect(reminderOfKey(reminderKey(reminder))).toEqual(reminder);
    }
    expect(reminderKey(relative(-600))).not.toBe(reminderKey(relative(-600, true)));
    expect(reminderOfKey("n'importe quoi")).toBeNull();
    expect(reminderOfKey("r:abc:0")).toBeNull();
  });

  it("libellés d'un événement à l'heure", () => {
    expect(reminderLabel(relative(0), false)).toBe("Au début de l'événement");
    expect(reminderLabel(relative(-60), false)).toBe("1 minute avant");
    expect(reminderLabel(relative(-600), false)).toBe("10 minutes avant");
    expect(reminderLabel(relative(-3600), false)).toBe("1 heure avant");
    expect(reminderLabel(relative(-7200), false)).toBe("2 heures avant");
    expect(reminderLabel(relative(-5400), false)).toBe("90 minutes avant");
    expect(reminderLabel(relative(-86400), false)).toBe("1 jour avant");
    expect(reminderLabel(relative(-2 * 86400), false)).toBe("2 jours avant");
    expect(reminderLabel(relative(-7 * 86400), false)).toBe("1 semaine avant");
    expect(reminderLabel(relative(300), false)).toBe("5 minutes après le début");
    expect(reminderLabel(relative(-300, true), false)).toBe("5 minutes avant la fin");
    expect(reminderLabel(relative(0, true), false)).toBe("À la fin de l'événement");
    expect(reminderLabel(relative(30), false)).toBe("30 secondes après le début");
  });

  it("libellés d'une journée entière : un jour et une heure", () => {
    expect(reminderLabel(relative(9 * 3600), true)).toBe("Le jour même à 9:00");
    expect(reminderLabel(relative(-15 * 3600), true)).toBe("La veille à 9:00");
    expect(reminderLabel(relative(-(2 * 86400 - 9 * 3600)), true)).toBe("2 jours avant à 9:00");
    expect(reminderLabel(relative(-86400), true)).toBe("La veille à 0:00");
    // Rapporté à la fin : libellé général.
    expect(reminderLabel(relative(-3600, true), true)).toBe("1 heure avant la fin");
  });

  it("instant fixé", () => {
    const label = reminderLabel({ kind: "absolute", utc: "2026-12-01T08:30:00" }, false);
    expect(label).toMatch(/^Le .*2026/);
  });

  it("choix proposés selon la forme de l'événement", () => {
    const timed = reminderChoices(false, []);
    expect(timed[0]).toEqual(relative(0));
    expect(timed).toContainEqual(relative(-600));
    expect(timed).toContainEqual(relative(-86400));
    const allDay = reminderChoices(true, []);
    expect(allDay).toContainEqual(relative(-15 * 3600));
    expect(allDay).not.toContainEqual(relative(-600));
    // Un rappel en cours hors de la liste reste proposé, une seule fois.
    const custom = relative(-420);
    const withCustom = reminderChoices(false, [custom, custom]);
    expect(withCustom.filter((r) => reminderKey(r) === reminderKey(custom))).toHaveLength(1);
  });

  it("rappel par défaut d'un nouvel événement", () => {
    expect(defaultReminders(10, false)).toEqual([relative(-600)]);
    expect(defaultReminders(null, false)).toEqual([]);
    expect(defaultReminders(10, true)).toEqual([]);
  });

  it("rappel suivant à ajouter : le premier choix libre, borné", () => {
    expect(nextReminder(false, [])).toEqual(relative(0));
    expect(nextReminder(false, [relative(0)])).toEqual(relative(-300));
    expect(nextReminder(true, [])).toEqual(relative(9 * 3600));
    const full = Array.from({ length: MAX_REMINDERS }, (_, i) => relative(-60 * (i + 1)));
    expect(nextReminder(false, full)).toBeNull();
  });

  it("libellés en anglais", () => {
    setLocale("en", { reload: false });
    expect(reminderLabel(relative(-600), false)).toBe("10 minutes before");
    expect(reminderLabel(relative(-86400), false)).toBe("1 day before");
    expect(reminderLabel(relative(-15 * 3600), true)).toMatch(/^The day before at 9:00/);
  });
});

describe("rappels d'une tâche, rapportés à son échéance", () => {
  beforeEach(() => setLocale("fr", { reload: false }));

  it("choix proposés depuis l'échéance, comme ceux que Rust rend", () => {
    const timed = reminderChoices(false, [], "due");
    expect(timed[0]).toEqual(relative(0, true));
    expect(timed).toContainEqual(relative(-600, true));
    expect(timed).not.toContainEqual(relative(-600));
    expect(reminderChoices(true, [], "due")).toContainEqual(relative(-15 * 3600, true));
    expect(nextReminder(false, [], "due")).toEqual(relative(0, true));
    expect(nextReminder(false, [relative(0, true)], "due")).toEqual(relative(-300, true));
  });

  it("libellés rapportés à l'échéance", () => {
    expect(reminderLabel(relative(0, true), false, "due")).toBe("À l'échéance");
    expect(reminderLabel(relative(-600, true), false, "due")).toBe("10 minutes avant");
    expect(reminderLabel(relative(3600, true), false, "due")).toBe("1 heure après l'échéance");
    expect(reminderLabel(relative(-15 * 3600, true), true, "due")).toBe("La veille à 9:00");
    expect(reminderLabel(relative(9 * 3600, true), true, "due")).toBe("Le jour même à 9:00");
    setLocale("en", { reload: false });
    expect(reminderLabel(relative(0, true), false, "due")).toBe("At the due time");
    expect(reminderLabel(relative(3600, true), false, "due")).toBe("1 hour after the due time");
  });
});

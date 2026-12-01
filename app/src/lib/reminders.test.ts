// Rappels de l'agenda : manqués présentés ensemble au lancement, sans
// notification ; rappels à échéance notifiés (titre et heure, une seule
// notification au-delà de trois) ; report et acquittement.
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  RemindersState,
  alertWhen,
  notificationTexts,
  snoozeLabel,
  type RemindersApi,
} from "./reminders.svelte";
import type { ReminderAlertDto, ReminderListDto } from "./ipc/api";
import { IpcFailure } from "./errors";
import { setLocale } from "./paraglide/runtime.js";

function alert(title: string, start = "2026-12-02T10:00:00", allDay = false): ReminderAlertDto {
  return {
    calendar: 1,
    uid: `${title}@norelly`,
    occurrence: start,
    start,
    all_day: allDay,
    title,
  };
}

function setup(lists: ReminderListDto[]) {
  let call = 0;
  const next = async () =>
    lists[Math.min(call++, lists.length - 1)] ?? { reminders: [], omitted: 0 };
  const api = {
    startReminders: vi.fn(next),
    listReminders: vi.fn(next),
    snoozeReminder: vi.fn(async () => undefined),
    dismissReminder: vi.fn(async () => undefined),
    dismissAllReminders: vi.fn(async () => 2),
    showNotification: vi.fn(async () => undefined),
  } satisfies RemindersApi;
  const state = new RemindersState(api, { zone: () => "Europe/Paris", locale: () => "fr" });
  return { api, state };
}

describe("rappels", () => {
  beforeEach(() => setLocale("fr", { reload: false }));

  it("au lancement, les rappels manqués s'affichent ensemble, sans notification", async () => {
    const { api, state } = setup([{ reminders: [alert("A"), alert("B")], omitted: 3 }]);
    await state.start();
    expect(api.startReminders).toHaveBeenCalledWith("Europe/Paris");
    expect(state.open).toBe(true);
    expect(state.missed).toBe(true);
    expect(state.alerts.map((a) => a.title)).toEqual(["A", "B"]);
    expect(state.omitted).toBe(3);
    expect(api.showNotification).not.toHaveBeenCalled();
  });

  it("rien de manqué : le panneau reste fermé", async () => {
    const { state } = setup([{ reminders: [], omitted: 0 }]);
    await state.start();
    expect(state.open).toBe(false);
  });

  it("un rappel à échéance est notifié (titre et heure) puis présenté", async () => {
    const { api, state } = setup([{ reminders: [alert("Point budget")], omitted: 0 }]);
    await state.onDue({ reminders: [alert("Point budget")] });
    expect(api.showNotification).toHaveBeenCalledWith(
      "Point budget",
      alertWhen(alert("Point budget"), "fr"),
    );
    expect(state.open).toBe(true);
    expect(state.missed).toBe(false);
  });

  it("au-delà de trois rappels ensemble, une seule notification", () => {
    const four = ["A", "B", "C", "D"].map((t) => alert(t));
    expect(notificationTexts(four.slice(0, 3), "fr")).toHaveLength(3);
    expect(notificationTexts(four, "fr")).toEqual([{ title: "4 rappels", body: "A et 3 autres" }]);
    expect(notificationTexts([], "fr")).toEqual([]);
    expect(notificationTexts([alert("  ")], "fr")[0]?.title).toBe("Sans titre");
  });

  it("texte de l'heure : jour et heure, ou journée entière", () => {
    expect(alertWhen(alert("A"), "fr")).toBe("mercredi 2 décembre à 10:00");
    expect(alertWhen(alert("A", "2026-12-24T00:00:00", true), "fr")).toBe(
      "jeudi 24 décembre, journée entière",
    );
  });

  it("reporter, ignorer, tout ignorer ; le panneau se ferme une fois vide", async () => {
    const a = alert("A");
    const b = alert("B");
    const { api, state } = setup([
      { reminders: [a, b], omitted: 0 },
      { reminders: [b], omitted: 0 },
      { reminders: [b], omitted: 0 },
      { reminders: [], omitted: 0 },
    ]);
    await state.start();
    await state.snooze(a, 10);
    expect(api.snoozeReminder).toHaveBeenCalledWith(a, 10);
    expect(state.alerts).toEqual([b]);
    expect(state.open).toBe(true);
    await state.dismiss(b);
    expect(api.dismissReminder).toHaveBeenCalledWith(b);
    await state.dismissAll();
    expect(api.dismissAllReminders).toHaveBeenCalled();
    expect(state.open).toBe(false);
  });

  it("un refus reste affiché, le panneau reste ouvert", async () => {
    const a = alert("A");
    const { api, state } = setup([{ reminders: [a], omitted: 0 }]);
    await state.start();
    api.snoozeReminder.mockRejectedValueOnce(new IpcFailure("not_found", "reminder"));
    await state.snooze(a, 5);
    expect(state.error).not.toBeNull();
    expect(state.open).toBe(true);
  });

  it("le bouton « Rappels » ouvre le panneau et relit la liste", async () => {
    const { api, state } = setup([{ reminders: [], omitted: 0 }]);
    await state.show();
    expect(api.listReminders).toHaveBeenCalledWith("Europe/Paris");
    expect(state.open).toBe(true);
    state.close();
    expect(state.open).toBe(false);
  });

  it("libellés des reports", () => {
    expect(snoozeLabel(5)).toBe("De 5 minutes");
    expect(snoozeLabel(60)).toBe("D'une heure");
    expect(snoozeLabel(1440)).toBe("D'un jour");
  });
});

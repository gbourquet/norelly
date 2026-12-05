// Rappels de l'agenda : manqués présentés ensemble au lancement, sans
// notification ; rappels à échéance notifiés (titre et heure, une seule
// notification au-delà de trois, décidé par Rust) ; report et
// acquittement.
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  RemindersState,
  alertKey,
  alertWhen,
  isTaskAlert,
  notificationText,
  snoozeLabel,
  type RemindersApi,
} from "./reminders.svelte";
import type { ReminderAlertDto, ReminderListDto } from "./ipc/api";
import { IpcFailure } from "./errors";
import { setLocale } from "./paraglide/runtime.js";

function alert(title: string, start = "2026-12-02T10:00:00", allDay = false): ReminderAlertDto {
  return {
    calendar: 1,
    task: 0,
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
    await state.onDue({
      notifications: [{ kind: "single", reminder: alert("Point budget") }],
    });
    expect(api.showNotification).toHaveBeenCalledWith(
      "Point budget",
      alertWhen(alert("Point budget"), "fr"),
    );
    expect(state.open).toBe(true);
    expect(state.missed).toBe(false);
  });

  it("affiche exactement les notifications décidées par Rust", async () => {
    const { api, state } = setup([{ reminders: [alert("A")], omitted: 0 }]);
    await state.onDue({
      notifications: [
        { kind: "single", reminder: alert("A") },
        { kind: "single", reminder: alert("B") },
      ],
    });
    expect(api.showNotification).toHaveBeenCalledTimes(2);
    api.showNotification.mockClear();
    // Rappels regroupés par Rust : une seule notification.
    await state.onDue({ notifications: [{ kind: "group", first: alert("A"), count: 4 }] });
    expect(api.showNotification).toHaveBeenCalledTimes(1);
    expect(api.showNotification).toHaveBeenCalledWith("4 rappels", "A et 3 autres");
  });

  it("texte d'une notification : seule ou groupée, « Sans titre » si vide", () => {
    expect(notificationText({ kind: "single", reminder: alert("A") }, "fr")).toEqual({
      title: "A",
      body: alertWhen(alert("A"), "fr"),
    });
    expect(notificationText({ kind: "group", first: alert("A"), count: 4 }, "fr")).toEqual({
      title: "4 rappels",
      body: "A et 3 autres",
    });
    expect(notificationText({ kind: "single", reminder: alert("  ") }, "fr").title).toBe(
      "Sans titre",
    );
  });

  it("texte de l'heure : jour et heure, ou journée entière", () => {
    expect(alertWhen(alert("A"), "fr")).toBe("mercredi 2 décembre à 10:00");
    expect(alertWhen(alert("A", "2026-12-24T00:00:00", true), "fr")).toBe(
      "jeudi 24 décembre, journée entière",
    );
  });

  it("rappel d'une tâche : son échéance, une clé à part de celle d'un événement", () => {
    const task: ReminderAlertDto = { ...alert("Rapport"), calendar: 0, task: 7 };
    expect(isTaskAlert(task)).toBe(true);
    expect(isTaskAlert(alert("A"))).toBe(false);
    expect(alertWhen(task, "fr")).toBe("Échéance : mercredi 2 décembre à 10:00");
    expect(alertWhen({ ...task, all_day: true, start: "2026-12-24T00:00:00" }, "fr")).toBe(
      "Échéance : jeudi 24 décembre",
    );
    expect(alertKey(task)).not.toBe(alertKey({ ...task, task: 0, calendar: 7 }));
    setLocale("en", { reload: false });
    expect(alertWhen(task, "en")).toBe("Due Wednesday, December 2 at 10:00 AM");
    setLocale("fr", { reload: false });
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

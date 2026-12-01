// Panneau des rappels : manqués présentés ensemble, chaque rappel avec
// « Reporter » et « Ignorer » visibles, « Tout ignorer », ouverture de
// l'événement ; champ « Rappels » du dialogue d'un événement.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/svelte";
import RemindersDialog from "./RemindersDialog.svelte";
import EventReminders from "./EventReminders.svelte";
import { RemindersState, type RemindersApi } from "../lib/reminders.svelte";
import { EventEditorState, type EventEditorApi } from "../lib/event-editor.svelte";
import type { ReminderAlertDto } from "../lib/ipc/api";

const alert: ReminderAlertDto = {
  calendar: 1,
  uid: "a@norelly",
  occurrence: "2026-12-02T09:00:00",
  start: "2026-12-02T10:00:00",
  all_day: false,
  title: "Point <b>budget</b>",
};

async function panel() {
  const api = {
    startReminders: vi.fn(async () => ({ reminders: [alert], omitted: 2 })),
    listReminders: vi.fn(async () => ({ reminders: [alert], omitted: 2 })),
    snoozeReminder: vi.fn(async () => undefined),
    dismissReminder: vi.fn(async () => undefined),
    dismissAllReminders: vi.fn(async () => 1),
    showNotification: vi.fn(async () => undefined),
  } satisfies RemindersApi;
  const reminders = new RemindersState(api, { zone: () => "Europe/Paris", locale: () => "fr" });
  await reminders.start();
  const onOpenEvent = vi.fn();
  render(RemindersDialog, { reminders, locale: "fr", onOpenEvent });
  return { api, onOpenEvent };
}

describe("panneau des rappels", () => {
  it("présente les rappels manqués, titre affiché échappé", async () => {
    await panel();
    expect(screen.getByText("Rappels manqués")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Point <b>budget</b>" })).toBeTruthy();
    expect(screen.getByText("mercredi 2 décembre à 10:00")).toBeTruthy();
    expect(screen.getByText("Et 2 rappels plus anciens, non affichés.")).toBeTruthy();
  });

  it("reporter, ignorer, tout ignorer et ouvrir l'événement à la souris", async () => {
    const { api, onOpenEvent } = await panel();
    const snooze = screen.getByRole("combobox", {
      name: "Reporter le rappel de « Point <b>budget</b> »",
    }) as HTMLSelectElement;
    await fireEvent.change(snooze, { target: { value: "10" } });
    expect(api.snoozeReminder).toHaveBeenCalledWith(alert, 10);
    await fireEvent.click(
      screen.getByRole("button", { name: "Ignorer le rappel de « Point <b>budget</b> »" }),
    );
    expect(api.dismissReminder).toHaveBeenCalledWith(alert);
    await fireEvent.click(screen.getByRole("button", { name: "Tout ignorer" }));
    expect(api.dismissAllReminders).toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Point <b>budget</b>" }));
    expect(onOpenEvent).toHaveBeenCalledWith(alert);
  });
});

describe("champ « Rappels » du dialogue", () => {
  it("ajouter, changer et retirer un rappel", async () => {
    const editor = new EventEditorState({} as EventEditorApi, {
      zone: () => "Europe/Paris",
      defaultCalendar: () => 1,
      defaultReminder: () => 10,
      onSaved: () => undefined,
    });
    editor.newEvent("2026-12-02", 600);
    render(EventReminders, { editor });
    const first = screen.getByRole("combobox", { name: "Rappel 1" }) as HTMLSelectElement;
    expect(first.selectedOptions[0]?.textContent?.trim()).toBe("10 minutes avant");
    await fireEvent.click(screen.getByRole("button", { name: "Ajouter un rappel" }));
    expect(editor.form.reminders).toHaveLength(2);
    await fireEvent.change(first, { target: { value: "r:-3600:0" } });
    expect(editor.form.reminders[0]).toEqual({ kind: "relative", seconds: -3600, from_end: false });
    const remove = screen.getAllByRole("button", { name: "Retirer ce rappel" });
    await fireEvent.click(remove[0] as HTMLElement);
    expect(editor.form.reminders).toHaveLength(1);
  });
});

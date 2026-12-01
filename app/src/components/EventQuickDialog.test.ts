// Création rapide depuis un créneau : le créneau écrit en toutes lettres,
// le titre seul, Entrée (envoi du formulaire) ou « Enregistrer » crée
// l'événement, « Plus d'options » ouvre le dialogue complet avec la saisie
// gardée, Échap annule, refus de Rust affiché.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import EventQuickDialog from "./EventQuickDialog.svelte";
import { EventEditorState, type EventEditorApi } from "../lib/event-editor.svelte";
import type { EventDraftDto } from "../lib/ipc/api";
import { IpcFailure } from "../lib/errors";

function setup() {
  const api = {
    createCalendarEvent: vi.fn<
      (calendar: number, draft: EventDraftDto) => Promise<{ calendar: number; uid: string }>
    >(async (calendar) => ({ calendar, uid: "new@norelly" })),
  };
  const saved = vi.fn(async () => undefined);
  const editor = new EventEditorState(api as unknown as EventEditorApi, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => 1,
    onSaved: saved,
  });
  render(EventQuickDialog, { editor, locale: "fr" });
  return { api, editor, saved };
}

describe("création rapide", () => {
  it("dit le créneau choisi et propose le titre seul", async () => {
    const { editor } = setup();
    editor.quickCreate("2026-12-02", 14 * 60 + 40);
    await screen.findByRole("dialog", { name: "Nouvel événement" });
    expect(screen.getByText("mercredi 2 décembre 2026, 14:30 – 15:30")).toBeInTheDocument();
    const title = screen.getByRole("textbox", { name: "Titre" });
    expect(title).toHaveAttribute("placeholder", "Ajouter un titre");
    expect(screen.getByText("Entrée pour enregistrer.")).toBeInTheDocument();
  });

  it("Entrée dans le titre enregistre l'événement et ferme", async () => {
    const { api, editor, saved } = setup();
    editor.quickCreate("2026-12-02", 600);
    const title = await screen.findByRole("textbox", { name: "Titre" });
    await fireEvent.input(title, { target: { value: "Café" } });
    // Entrée dans un champ envoie le formulaire (bouton d'envoi présent).
    const form = title.closest("form") as HTMLFormElement;
    expect(form.querySelector("button[type=submit]")).not.toBeNull();
    await fireEvent.submit(form);
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(1));
    expect(api.createCalendarEvent).toHaveBeenCalledWith(
      1,
      expect.objectContaining({ title: "Café" }),
    );
    expect(editor.mode).toBe("closed");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("le bouton Enregistrer fait la même chose à la souris", async () => {
    const { api, editor } = setup();
    editor.quickCreateAllDay("2026-12-24");
    expect(await screen.findByText("jeudi 24 décembre 2026, journée entière")).toBeInTheDocument();
    await fireEvent.input(screen.getByRole("textbox", { name: "Titre" }), {
      target: { value: "Réveillon" },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(api.createCalendarEvent).toHaveBeenCalledTimes(1));
    expect(api.createCalendarEvent.mock.calls[0]?.[1]).toMatchObject({
      title: "Réveillon",
      times: { kind: "all_day" },
    });
  });

  it("pendant l'enregistrement : boutons et titre désactivés, libellé d'attente", async () => {
    const { api, editor } = setup();
    let finish: () => void = () => undefined;
    api.createCalendarEvent.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = () => resolve({ calendar: 1, uid: "new@norelly" });
        }),
    );
    editor.quickCreate("2026-12-02", 600);
    await screen.findByRole("dialog");
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    const pending = await screen.findByRole("button", { name: "Enregistrement…" });
    expect(pending).toBeDisabled();
    expect(screen.getByRole("button", { name: "Plus d'options" })).toBeDisabled();
    expect(screen.getByRole("textbox", { name: "Titre" })).toBeDisabled();
    finish();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("un refus de Rust s'affiche, la saisie est gardée", async () => {
    const { api, editor } = setup();
    api.createCalendarEvent.mockRejectedValueOnce(new IpcFailure("event_end_before_start"));
    editor.quickCreate("2026-12-02", 600);
    const title = await screen.findByRole("textbox", { name: "Titre" });
    await fireEvent.input(title, { target: { value: "Café" } });
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "La fin de l'événement est avant son début.",
    );
    expect(screen.getByRole("textbox", { name: "Titre" })).toHaveValue("Café");
    expect(editor.mode).toBe("quick");
  });

  it("« Plus d'options » passe au dialogue complet, titre gardé", async () => {
    const { api, editor } = setup();
    editor.quickCreate("2026-12-02", 600);
    const title = await screen.findByRole("textbox", { name: "Titre" });
    await fireEvent.input(title, { target: { value: "Café" } });
    await fireEvent.click(screen.getByRole("button", { name: "Plus d'options" }));
    expect(editor.mode).toBe("edit");
    expect(editor.form.title).toBe("Café");
    expect(api.createCalendarEvent).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("Échap annule sans rien créer", async () => {
    const { api, editor } = setup();
    editor.quickCreate("2026-12-02", 600);
    await screen.findByRole("dialog");
    await fireEvent.keyDown(document.activeElement ?? window, { key: "Escape" });
    expect(editor.mode).toBe("closed");
    expect(api.createCalendarEvent).not.toHaveBeenCalled();
  });
});

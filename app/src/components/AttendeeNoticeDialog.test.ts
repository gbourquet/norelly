// Question « Prévenir les participants ? » d'une réunion modifiée ou
// supprimée : trois boutons à la souris, Échap annule.
import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/svelte";
import AttendeeNoticeDialog from "./AttendeeNoticeDialog.svelte";
import { NoticeQuestion } from "../lib/attendee-notice.svelte";

function show() {
  const question = new NoticeQuestion();
  render(AttendeeNoticeDialog, { question });
  return question;
}

describe("prévenir les participants", () => {
  it("fermée tant que rien n'est demandé", () => {
    show();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("modification : enregistrer et prévenir", async () => {
    const question = show();
    const answer = question.ask("edit");
    await screen.findByRole("dialog", { name: "Prévenir les participants ?" });
    expect(screen.getByText(/recevoir la réunion modifiée par mail/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Annuler" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Enregistrer sans prévenir" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer et prévenir" }));
    expect(await answer).toBe("send");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("suppression : supprimer sans prévenir", async () => {
    const question = show();
    const answer = question.ask("delete");
    await screen.findByRole("dialog", { name: "Prévenir les participants ?" });
    expect(screen.getByText(/recevoir l'annulation/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Supprimer et prévenir" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer sans prévenir" }));
    expect(await answer).toBe("skip");
  });

  it("Annuler : rien", async () => {
    const question = show();
    const answer = question.ask("delete");
    await screen.findByRole("dialog");
    await fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    expect(await answer).toBeNull();
  });

  it("Échap : rien", async () => {
    const question = show();
    const answer = question.ask("edit");
    await screen.findByRole("dialog");
    await fireEvent.keyDown(document.activeElement ?? window, { key: "Escape" });
    expect(await answer).toBeNull();
  });
});

// Question de portée d'une occurrence répétée : « Cet événement », « Cet
// événement et les suivants », « Tous les événements » en boutons radio,
// choix restreints quand toute la série change, Annuler, Échap.
import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/svelte";
import RecurringScopeDialog from "./RecurringScopeDialog.svelte";
import { ScopeQuestion } from "../lib/recurring-scope.svelte";

function show() {
  const question = new ScopeQuestion();
  render(RecurringScopeDialog, { question });
  return question;
}

describe("question de portée", () => {
  it("fermée tant que rien n'est demandé", () => {
    show();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("modifier : trois choix, le premier coché, le choix fait à la souris est rendu", async () => {
    const question = show();
    const answer = question.ask("edit");
    const dialog = await screen.findByRole("dialog", { name: "Modifier un événement répété" });
    const radios = screen.getAllByRole("radio") as HTMLInputElement[];
    expect(radios.map((r) => r.labels?.[0]?.textContent?.trim())).toEqual([
      "Cet événement",
      "Cet événement et les suivants",
      "Tous les événements",
    ]);
    expect(screen.getByRole("radio", { name: "Cet événement" })).toBeChecked();
    expect(screen.queryByText(/n'est pas proposé/)).toBeNull();
    expect(dialog).toContainElement(screen.getByRole("button", { name: "Annuler" }));
    await fireEvent.click(screen.getByRole("radio", { name: "Cet événement et les suivants" }));
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(await answer).toBe("following");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("supprimer : titre et bouton de suppression", async () => {
    const question = show();
    const answer = question.ask("delete");
    await screen.findByRole("dialog", { name: "Supprimer un événement répété" });
    expect(screen.queryByRole("button", { name: "Enregistrer" })).toBeNull();
    await fireEvent.click(screen.getByRole("radio", { name: "Tous les événements" }));
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer" }));
    expect(await answer).toBe("all");
  });

  it("choix restreints : « Cet événement » absent, et l'écran dit pourquoi", async () => {
    const question = show();
    const answer = question.ask("edit", ["following", "all"]);
    await screen.findByRole("dialog");
    expect(screen.queryByRole("radio", { name: "Cet événement" })).toBeNull();
    expect(screen.getAllByRole("radio")).toHaveLength(2);
    expect(screen.getByRole("radio", { name: "Cet événement et les suivants" })).toBeChecked();
    expect(screen.getByText(/« Cet événement » n'est pas proposé/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(await answer).toBe("following");
  });

  it("Annuler ne rend aucune portée", async () => {
    const question = show();
    const answer = question.ask("delete");
    await screen.findByRole("dialog");
    await fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    expect(await answer).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("Échap et le bouton Fermer annulent aussi", async () => {
    const question = show();
    const first = question.ask("edit");
    await screen.findByRole("dialog");
    await fireEvent.keyDown(document.activeElement ?? window, { key: "Escape" });
    expect(await first).toBeNull();
    const second = question.ask("edit");
    await screen.findByRole("dialog");
    await fireEvent.click(screen.getByRole("button", { name: "Fermer" }));
    expect(await second).toBeNull();
  });
});

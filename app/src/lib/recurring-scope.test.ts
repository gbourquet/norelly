// Question « cet événement / celui-ci et les suivants / tous les
// événements » posée avant de modifier ou supprimer une occurrence.
import { describe, expect, it } from "vitest";
import { ScopeQuestion } from "./recurring-scope.svelte";

describe("question de portée", () => {
  it("s'ouvre, propose « cet événement » d'abord, rend le choix", async () => {
    const question = new ScopeQuestion();
    expect(question.open).toBe(false);
    const answer = question.ask("edit");
    expect(question.open).toBe(true);
    expect(question.action).toBe("edit");
    expect(question.choices).toEqual(["this", "following", "all"]);
    expect(question.choice).toBe("this");
    question.choice = "following";
    question.confirm();
    expect(await answer).toBe("following");
    expect(question.open).toBe(false);
  });

  it("annulée : rien", async () => {
    const question = new ScopeQuestion();
    const answer = question.ask("delete");
    expect(question.action).toBe("delete");
    question.cancel();
    expect(await answer).toBeNull();
    expect(question.open).toBe(false);
  });

  it("choix restreints : le premier proposé est choisi", async () => {
    const question = new ScopeQuestion();
    const answer = question.ask("edit", ["following", "all"]);
    expect(question.choice).toBe("following");
    expect(question.restricted).toBe(true);
    question.confirm();
    expect(await answer).toBe("following");
  });

  it("une nouvelle question annule celle en cours", async () => {
    const question = new ScopeQuestion();
    const first = question.ask("edit");
    const second = question.ask("delete");
    expect(await first).toBeNull();
    question.choice = "all";
    question.confirm();
    expect(await second).toBe("all");
  });
});

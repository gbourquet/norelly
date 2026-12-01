// Question posée avant de modifier, déplacer ou supprimer une occurrence
// d'un événement répété, comme Gmail et Outlook : « Cet événement »,
// « Cet événement et les suivants », « Tous les événements » (runes
// Svelte 5). Le dialogue `RecurringScopeDialog` l'affiche ; `ask` rend le
// choix, ou `null` si l'utilisateur annule. Rust décide de l'effet
// (découpage de la série, exception), ADR-018.

import type { EditScopeDto } from "./ipc/api";

export type EditScope = EditScopeDto;
/** Ce que l'on fait de l'occurrence. */
export type ScopeAction = "edit" | "delete";

/** Les trois portées, dans l'ordre où elles sont proposées. */
export const ALL_SCOPES: readonly EditScope[] = ["this", "following", "all"];

export class ScopeQuestion {
  open = $state(false);
  action = $state<ScopeAction>("edit");
  choices = $state<EditScope[]>([...ALL_SCOPES]);
  choice = $state<EditScope>("this");
  #resolve: ((scope: EditScope | null) => void) | null = null;

  /** « Cet événement » n'est pas proposé (la modification concerne toute
   * la série : répétition ou agenda changés). */
  get restricted(): boolean {
    return !this.choices.includes("this");
  }

  /** Pose la question ; rend la portée choisie, ou `null` (annulée). Une
   * question encore ouverte est annulée. */
  ask(action: ScopeAction, choices: readonly EditScope[] = ALL_SCOPES): Promise<EditScope | null> {
    this.#settle(null);
    this.action = action;
    this.choices = choices.length > 0 ? [...choices] : [...ALL_SCOPES];
    this.choice = this.choices[0] ?? "this";
    this.open = true;
    return new Promise((resolve) => {
      this.#resolve = resolve;
    });
  }

  confirm(): void {
    this.#settle(this.choice);
  }

  cancel(): void {
    this.#settle(null);
  }

  #settle(scope: EditScope | null): void {
    const resolve = this.#resolve;
    this.#resolve = null;
    this.open = false;
    resolve?.(scope);
  }
}

// Actions d'une carte d'invitation (runes Svelte 5), en commandes du
// registre (ADR-005) : répondre, proposer un autre horaire, ajouter à
// l'agenda ou en retirer une mise à jour ou une annulation reçue, accepter
// ou refuser une proposition d'horaire. Une action n'est disponible que si
// la carte du message ouvert la propose, d'après ce que Rust a décidé
// (`respondable`, `review`, `counter`…) ; Rust revérifie tout à l'envoi.
// Le corps de chaque message ouvert publie ici sa carte et la façon d'en
// lancer les actions ; les commandes visent la carte du dernier message
// ouvert qui en propose.

import { SvelteMap } from "svelte/reactivity";
import type { Invitation } from "./ipc/api";
import { canProposeTime } from "./counter-proposal.svelte";
import { tooltip } from "./commands/describe";
import { formatShortcut, parseShortcut } from "./commands/shortcut";

export type InvitationAction =
  | "accept"
  | "maybe"
  | "decline"
  | "propose-time"
  | "add-to-calendar"
  | "remove-from-calendar"
  | "accept-proposal"
  | "decline-proposal";

/** Commande du registre et raccourci de chaque action. Maj + une lettre :
 * inactif pendant la saisie d'un commentaire. */
export const INVITATION_COMMANDS: Record<InvitationAction, { id: string; shortcut: string }> = {
  accept: { id: "invitation.accept", shortcut: "Shift+A" },
  maybe: { id: "invitation.maybe", shortcut: "Shift+M" },
  decline: { id: "invitation.decline", shortcut: "Shift+D" },
  "propose-time": { id: "invitation.propose-time", shortcut: "Shift+P" },
  "add-to-calendar": { id: "invitation.add-to-calendar", shortcut: "Shift+G" },
  "remove-from-calendar": { id: "invitation.remove-from-calendar", shortcut: "Shift+R" },
  "accept-proposal": { id: "invitation.accept-proposal", shortcut: "Shift+Y" },
  "decline-proposal": { id: "invitation.decline-proposal", shortcut: "Shift+N" },
};

/** Actions proposées par une carte, dans l'ordre de ses boutons. */
export function cardActions(card: Invitation | null): InvitationAction[] {
  if (card === null) return [];
  if (card.counter !== null) {
    return card.counter.state === "pending" ? ["accept-proposal", "decline-proposal"] : [];
  }
  const actions: InvitationAction[] = [];
  if (card.review.proposal === "add_to_calendar") actions.push("add-to-calendar");
  else if (card.review.proposal === "remove_from_calendar") actions.push("remove-from-calendar");
  if (card.respondable) actions.push("accept", "maybe", "decline");
  if (canProposeTime(card)) actions.push("propose-time");
  return actions;
}

/** Infobulle « Libellé — Touche » du bouton d'une action sur sa carte. */
export function invitationTooltip(action: InvitationAction, label: string): string {
  const keys = formatShortcut(parseShortcut(INVITATION_COMMANDS[action].shortcut)).join("+");
  return tooltip(label, keys);
}

/** Carte publiée par le corps d'un message ouvert. */
export interface CardHandle {
  actions: InvitationAction[];
  run: (action: InvitationAction) => void | Promise<void>;
}

export class InvitationActionsState {
  readonly #cards = new SvelteMap<number, CardHandle>();

  /** Publie la carte du message `message` ; renvoie son retrait, sans
   * effet si la carte a été republiée depuis. */
  publish(message: number, handle: CardHandle): () => void {
    this.#cards.set(message, handle);
    return () => {
      if (this.#cards.get(message) === handle) this.#cards.delete(message);
    };
  }

  /** Carte visée : celle du dernier message, dans l'ordre de la
   * conversation (`order`), qui propose une action. */
  #target(order: number[]): CardHandle | null {
    for (let i = order.length - 1; i >= 0; i -= 1) {
      const handle = this.#cards.get(order[i] ?? -1);
      if (handle !== undefined && handle.actions.length > 0) return handle;
    }
    return null;
  }

  /** Actions de la carte visée. */
  available(order: number[]): InvitationAction[] {
    return this.#target(order)?.actions ?? [];
  }

  /** Lance une action de la carte visée ; faux si elle ne la propose pas. */
  async run(order: number[], action: InvitationAction): Promise<boolean> {
    const target = this.#target(order);
    if (target === null || !target.actions.includes(action)) return false;
    await target.run(action);
    return true;
  }
}

/** Cartes des messages ouverts dans la vue de lecture. */
export const invitationActions = new InvitationActionsState();

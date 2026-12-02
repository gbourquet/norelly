// Actions d'une carte d'invitation (répondre, proposer un autre horaire,
// suivre une mise à jour ou une annulation, traiter une proposition) :
// disponibles selon ce que la carte propose (décidé par Rust dans le DTO),
// publiées par le corps du message pour les commandes du registre.
import { describe, expect, it, vi } from "vitest";
import type { Invitation } from "./ipc/api";
import {
  INVITATION_COMMANDS,
  InvitationActionsState,
  cardActions,
  invitationTooltip,
} from "./invitation-actions.svelte";

const base: Invitation = {
  method: "request",
  uid: "revue@example.com",
  title: "Revue de projet",
  location: "",
  start: "2026-12-02T14:00:00",
  end: "2026-12-02T15:00:00",
  all_day: false,
  recurring: false,
  status: null,
  organizer: {
    name: "Alice",
    address: "alice@example.org",
    role: "chair",
    partstat: "accepted",
    is_self: false,
  },
  attendees: [],
  organizer_check: "authenticated",
  own: "needs_action",
  in_calendar: { calendar: 3, uid: "revue@example.com" },
  pending: false,
  conflicts: [],
  respondable: true,
  responses_withheld: false,
  reply_to: null,
  notify_by_default: true,
  response_comment: "",
  review: { standing: "current", proposal: "nothing", is_update: false, changes: [] },
  counter: null,
  sent_counter: null,
};

const counter: NonNullable<Invitation["counter"]> = {
  proposer: {
    name: "Bob",
    address: "bob@example.org",
    role: "required",
    partstat: "tentative",
    is_self: false,
  },
  authenticated: true,
  current_start: "2026-12-02T10:00:00",
  current_end: "2026-12-02T11:00:00",
  comment: "",
  state: "pending",
};

describe("actions proposées par une carte", () => {
  it("sans carte : aucune", () => {
    expect(cardActions(null)).toEqual([]);
  });

  it("invitation à laquelle on peut répondre : les trois réponses et proposer un autre horaire", () => {
    expect(cardActions(base)).toEqual(["accept", "maybe", "decline", "propose-time"]);
  });

  it("réponse impossible : ni réponse ni autre horaire", () => {
    expect(cardActions({ ...base, respondable: false, own: null })).toEqual([]);
  });

  it("mise à jour à ajouter à l'agenda : l'ajout d'abord", () => {
    const card = {
      ...base,
      in_calendar: null,
      review: { ...base.review, proposal: "add_to_calendar" as const },
    };
    expect(cardActions(card)).toEqual(["add-to-calendar", "accept", "maybe", "decline"]);
  });

  it("annulation reçue : seulement le retrait de l'agenda", () => {
    const card: Invitation = {
      ...base,
      method: "cancel",
      status: "cancelled",
      respondable: false,
      review: { ...base.review, proposal: "remove_from_calendar" },
    };
    expect(cardActions(card)).toEqual(["remove-from-calendar"]);
  });

  it("proposition d'horaire à traiter : l'accepter ou la refuser, rien d'autre", () => {
    const card: Invitation = { ...base, method: "counter", counter };
    expect(cardActions(card)).toEqual(["accept-proposal", "decline-proposal"]);
  });

  it("proposition déjà traitée : aucune action", () => {
    const card: Invitation = {
      ...base,
      method: "counter",
      counter: { ...counter, state: "accepted" },
    };
    expect(cardActions(card)).toEqual([]);
  });
});

describe("commandes des actions", () => {
  it("une commande et un raccourci distincts par action", () => {
    const ids = Object.values(INVITATION_COMMANDS).map((c) => c.id);
    const keys = Object.values(INVITATION_COMMANDS).map((c) => c.shortcut);
    expect(new Set(ids).size).toBe(8);
    expect(new Set(keys).size).toBe(8);
    expect(INVITATION_COMMANDS.accept).toEqual({ id: "invitation.accept", shortcut: "Shift+A" });
  });

  it("infobulle « Libellé — Touche » du bouton d'une carte", () => {
    expect(invitationTooltip("accept", "Accepter l'invitation")).toBe(
      "Accepter l'invitation — Maj+A",
    );
    expect(invitationTooltip("decline-proposal", "Garder l'horaire")).toBe(
      "Garder l'horaire — Maj+N",
    );
  });
});

describe("cartes publiées par les messages ouverts", () => {
  it("vise la carte du dernier message ouvert qui propose une action", async () => {
    const state = new InvitationActionsState();
    const first = vi.fn();
    const last = vi.fn();
    state.publish(1, { actions: ["accept", "maybe", "decline"], run: first });
    state.publish(2, { actions: ["remove-from-calendar"], run: last });
    state.publish(3, { actions: [], run: vi.fn() });
    expect(state.available([1, 2, 3])).toEqual(["remove-from-calendar"]);
    expect(await state.run([1, 2, 3], "remove-from-calendar")).toBe(true);
    expect(last).toHaveBeenCalledWith("remove-from-calendar");
    expect(first).not.toHaveBeenCalled();
  });

  it("une action que la carte visée ne propose pas n'est pas lancée", async () => {
    const state = new InvitationActionsState();
    const run = vi.fn();
    state.publish(1, { actions: ["accept"], run });
    expect(await state.run([1], "decline")).toBe(false);
    expect(await state.run([], "accept")).toBe(false);
    expect(run).not.toHaveBeenCalled();
  });

  it("le retrait d'une carte (message refermé) la retire des actions", () => {
    const state = new InvitationActionsState();
    const off = state.publish(1, { actions: ["accept"], run: vi.fn() });
    expect(state.available([1])).toEqual(["accept"]);
    off();
    expect(state.available([1])).toEqual([]);
  });

  it("une carte republiée remplace l'ancienne ; l'ancien retrait ne l'efface pas", () => {
    const state = new InvitationActionsState();
    const off = state.publish(1, { actions: ["accept"], run: vi.fn() });
    state.publish(1, { actions: ["remove-from-calendar"], run: vi.fn() });
    off();
    expect(state.available([1])).toEqual(["remove-from-calendar"]);
  });
});

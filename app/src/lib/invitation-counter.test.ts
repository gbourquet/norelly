// Proposition d'un autre horaire reçue par l'organisateur : état décidé
// par Rust, horaires proposé et actuel (déjà dans le fuseau de
// l'utilisateur), sujet et texte lisible des messages envoyés.
import { describe, expect, it } from "vitest";
import type { Invitation } from "./ipc/api";
import { counterMail, counterStateText, currentWhen } from "./invitation-counter";

const proposal: NonNullable<Invitation["counter"]> = {
  proposer: {
    name: "Bob",
    address: "bob@example.org",
    role: "required",
    partstat: "tentative",
    is_self: false,
  },
  authenticated: false,
  current_start: "2026-12-02T10:00:00",
  current_end: "2026-12-02T11:00:00",
  comment: "Plutôt l'après-midi",
  state: "pending",
};

const card: Invitation = {
  method: "counter",
  uid: "revue@example.com",
  title: "Revue de projet",
  location: "",
  start: "2026-12-02T14:00:00",
  end: "2026-12-02T15:00:00",
  all_day: false,
  recurring: false,
  status: null,
  organizer: null,
  attendees: [],
  organizer_check: "mismatch",
  own: null,
  in_calendar: { calendar: 3, uid: "revue@example.com" },
  pending: false,
  conflicts: [],
  respondable: false,
  responses_withheld: false,
  reply_to: null,
  notify_by_default: true,
  response_comment: "",
  review: { standing: "current", proposal: "nothing", is_update: false, changes: [] },
  counter: proposal,
  sent_counter: null,
};

describe("proposition d'horaire", () => {
  it("dit où en est la proposition, rien tant qu'elle est à traiter", () => {
    expect(counterStateText("pending")).toBeNull();
    for (const state of ["accepted", "declined", "outdated", "unsupported"] as const) {
      expect(counterStateText(state)).not.toBe("");
      expect(counterStateText(state)).not.toBeNull();
    }
    expect(
      new Set(
        ["accepted", "declined", "outdated", "unsupported"].map((s) =>
          counterStateText(s as "accepted"),
        ),
      ).size,
    ).toBe(4);
  });

  it("montre l'horaire actuel de la réunion", () => {
    expect(currentWhen(card, "fr-FR")).toContain("10:00");
    expect(currentWhen({ ...card, counter: null }, "fr-FR")).toBeNull();
    const unknown = { ...card, counter: { ...proposal, current_start: null } };
    expect(currentWhen(unknown, "fr-FR")).toBeNull();
  });

  it("écrit un message lisible pour l'acceptation : le nouvel horaire", () => {
    const mail = counterMail(card, "fr-FR", true);
    expect(mail.subject).toContain("Revue de projet");
    expect(mail.subject).not.toMatch(/[\r\n]/);
    expect(mail.text).toContain("Revue de projet");
    expect(mail.text).toContain("14:00");
  });

  it("écrit un message lisible pour le refus : l'horaire maintenu", () => {
    const mail = counterMail(card, "fr-FR", false);
    expect(mail.subject).toContain("Revue de projet");
    expect(mail.text).toContain("10:00");
    expect(mail.subject).not.toBe(counterMail(card, "fr-FR", true).subject);
  });

  it("nomme une réunion sans titre", () => {
    const mail = counterMail({ ...card, title: "  " }, "fr-FR", true);
    expect(mail.subject.trim()).not.toBe("");
    expect(mail.subject).not.toMatch(/:\s*$/);
  });
});

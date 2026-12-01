// Carte d'une invitation reçue : quand (dans le fuseau de l'utilisateur,
// déjà appliqué par Rust), avertissement décidé par Rust sur
// l'organisateur, participants et réponses, titre selon la méthode.
import { describe, expect, it } from "vitest";
import type { Invitation, InvitationParticipant } from "./ipc/api";
import {
  SHOWN_ATTENDEES,
  invitationHeading,
  invitationWhen,
  organizerWarning,
  participantLabel,
  responseLabel,
  shownAttendees,
} from "./invitation";

const alice: InvitationParticipant = {
  name: "Alice Martin",
  address: "alice@example.com",
  role: "chair",
  partstat: "accepted",
  is_self: false,
};

const bob: InvitationParticipant = {
  name: "",
  address: "bob@example.org",
  role: "required",
  partstat: "needs_action",
  is_self: true,
};

const card: Invitation = {
  method: "request",
  uid: "revue@example.com",
  title: "Revue de projet",
  location: "Salle 3",
  start: "2026-12-02T10:00:00",
  end: "2026-12-02T11:00:00",
  all_day: false,
  recurring: false,
  status: "confirmed",
  organizer: alice,
  attendees: [bob],
  organizer_check: "unverified",
  own: "needs_action",
  in_calendar: { calendar: 3, uid: "revue@example.com" },
  pending: true,
  conflicts: [],
};

describe("carte d'une invitation", () => {
  it("dit quand, dans la langue, d'après les heures déjà dans le fuseau", () => {
    expect(invitationWhen(card, "fr")).toBe("mercredi 2 décembre 2026, 10:00 – 11:00");
    expect(invitationWhen({ ...card, start: null, end: null }, "fr")).toBeNull();
  });

  it("dit une journée entière, fin exclue", () => {
    const allDay = {
      ...card,
      all_day: true,
      start: "2026-12-24T00:00:00",
      end: "2026-12-25T00:00:00",
    };
    expect(invitationWhen(allDay, "fr")).toBe("jeudi 24 décembre 2026, journée entière");
  });

  it("avertit quand Rust signale l'expéditeur", () => {
    expect(organizerWarning(card)).toBeNull();
    expect(organizerWarning({ ...card, organizer_check: "authenticated" })).toBeNull();
    expect(organizerWarning({ ...card, organizer_check: "mismatch" })).toContain(
      "alice@example.com",
    );
    expect(organizerWarning({ ...card, organizer_check: "forged" })).not.toBeNull();
  });

  it("nomme un participant par son nom, sinon son adresse", () => {
    expect(participantLabel(alice)).toBe("Alice Martin");
    expect(participantLabel(bob)).toBe("bob@example.org");
  });

  it("libelle chaque réponse", () => {
    const labels = (
      ["needs_action", "accepted", "declined", "tentative", "delegated"] as const
    ).map(responseLabel);
    expect(new Set(labels).size).toBe(5);
    expect(labels.every((l) => l.length > 0)).toBe(true);
  });

  it("titre selon la méthode", () => {
    expect(invitationHeading(card)).not.toBe(invitationHeading({ ...card, method: "cancel" }));
  });

  it("montre les premiers participants, l'utilisateur d'abord", () => {
    const many = Array.from({ length: SHOWN_ATTENDEES + 3 }, (_, i) => ({
      ...bob,
      address: `p${i}@example.org`,
      is_self: i === SHOWN_ATTENDEES + 1,
    }));
    const shown = shownAttendees({ ...card, attendees: many });
    expect(shown.list).toHaveLength(SHOWN_ATTENDEES);
    expect(shown.list[0]?.is_self).toBe(true);
    expect(shown.more).toBe(3);
  });
});

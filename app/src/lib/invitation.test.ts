// Carte d'une invitation reçue : quand (dans le fuseau de l'utilisateur,
// déjà appliqué par Rust), avertissement décidé par Rust sur
// l'organisateur, participants et réponses, titre selon la méthode.
import { describe, expect, it } from "vitest";
import type { Invitation, InvitationParticipant } from "./ipc/api";
import {
  SHOWN_ATTENDEES,
  changeLines,
  invitationBadge,
  reviewNote,
  invitationHeading,
  invitationWhen,
  organizerWarning,
  participantLabel,
  responseLabel,
  shownAttendees,
  replyTexts,
  chosenResponse,
  calendarState,
  replyRecipientNote,
  withheldNote,
  sentCommentNote,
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
  respondable: true,
  responses_withheld: false,
  reply_to: "alice@example.com",
  notify_by_default: true,
  response_comment: "",
  conflicts: [],
  review: { standing: "current", proposal: "nothing", is_update: false, changes: [] },
  counter: null,
  sent_counter: null,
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

describe("mise à jour et annulation reçues", () => {
  const update: Invitation = {
    ...card,
    review: {
      standing: "current",
      proposal: "nothing",
      is_update: true,
      changes: [
        {
          kind: "time",
          previous_start: "2026-12-02T09:00:00",
          previous_end: "2026-12-02T10:00:00",
          all_day: false,
        },
        { kind: "location", previous: "Salle 1" },
        { kind: "location", previous: "" },
        { kind: "title", previous: "Revue" },
        { kind: "repeat" },
        { kind: "description" },
        { kind: "conference", previous: "" },
      ],
    },
  };

  it("annonce une mise à jour", () => {
    expect(invitationBadge(update)).toBe("Mise à jour");
    expect(invitationBadge(card)).toBeNull();
  });

  it("dit chaque changement avec la valeur précédente", () => {
    expect(changeLines(update, "fr")).toEqual([
      "Horaire modifié (avant : mercredi 2 décembre 2026, 9:00 – 10:00)",
      "Lieu modifié (avant : Salle 1)",
      "Lieu ajouté",
      "Titre modifié (avant : Revue)",
      "Répétition modifiée",
      "Description modifiée",
      "Lien de visio modifié",
    ]);
  });

  it("dit l'horaire d'origine d'une occurrence, ou qu'il est illisible", () => {
    const one = (change: Invitation["review"]["changes"][number]) =>
      changeLines({ ...update, review: { ...update.review, changes: [change] } }, "fr");
    expect(
      one({
        kind: "time",
        previous_start: "2026-12-02T09:00:00",
        previous_end: null,
        all_day: false,
      }),
    ).toEqual(["Horaire modifié (avant : mercredi 2 décembre 2026, 9:00)"]);
    expect(one({ kind: "time", previous_start: null, previous_end: null, all_day: false })).toEqual(
      ["Horaire modifié"],
    );
    expect(
      one({
        kind: "time",
        previous_start: "2026-12-24T00:00:00",
        previous_end: "2026-12-25T00:00:00",
        all_day: true,
      }),
    ).toEqual(["Horaire modifié (avant : jeudi 24 décembre 2026, journée entière)"]);
  });

  it("dit où en est l'agenda, d'après Rust", () => {
    const note = (standing: Invitation["review"]["standing"], method = card.method) =>
      reviewNote({ ...update, method, review: { ...update.review, standing } });
    expect(note("current")).toBe("Votre agenda est à jour.");
    expect(note("current", "cancel")).toBe("Marqué annulé dans votre agenda.");
    expect(note("outdated")).toBe(
      "Une version plus récente de cet événement est déjà dans votre agenda.",
    );
    expect(note("not_applied")).toContain("pas été appliqué");
    expect(note("absent")).toBe("Cet événement n'est pas dans votre agenda.");
    // Refusée : l'état de la carte le dit déjà.
    expect(
      reviewNote({
        ...update,
        own: "declined",
        in_calendar: null,
        review: { ...update.review, standing: "absent" },
      }),
    ).toBeNull();
    // Une invitation nouvelle, à jour : rien de plus que la carte.
    expect(reviewNote(card)).toBeNull();
  });
});

describe("avertissement d'une proposition d'horaire", () => {
  const proposal: Invitation = { ...card, method: "counter", organizer_check: "mismatch" };

  it("ne soupçonne pas l'organisateur : la proposition vient d'un participant", () => {
    const known: Invitation = {
      ...proposal,
      counter: {
        proposer: bob,
        authenticated: true,
        current_start: null,
        current_end: null,
        comment: "",
        state: "pending",
      },
    };
    expect(organizerWarning(known)).toBeNull();
  });

  it("signale une proposition que Rust n'a pas reconnue", () => {
    const warning = organizerWarning(proposal);
    expect(warning).not.toBeNull();
    expect(warning).not.toBe(organizerWarning({ ...card, organizer_check: "mismatch" }));
  });
});

describe("réponse à une invitation", () => {
  it("écrit le sujet et le texte de la réponse, selon la réponse", () => {
    expect(replyTexts(card, "accept", "")).toEqual({
      subject: "Accepté : Revue de projet",
      text: "J'ai accepté l'invitation « Revue de projet ».",
      comment: "",
    });
    expect(replyTexts(card, "tentative", "  Peut-être en retard ").subject).toBe(
      "Peut-être : Revue de projet",
    );
    expect(replyTexts(card, "tentative", "  Peut-être en retard ").comment).toBe(
      "Peut-être en retard",
    );
    expect(replyTexts(card, "decline", "").subject).toBe("Refusé : Revue de projet");
    expect(replyTexts({ ...card, title: " " }, "accept", "").subject).toBe("Accepté : Sans titre");
  });

  it("marque la réponse choisie", () => {
    expect(chosenResponse(card)).toBeNull();
    expect(chosenResponse({ ...card, own: "accepted" })).toBe("accept");
    expect(chosenResponse({ ...card, own: "tentative" })).toBe("tentative");
    expect(chosenResponse({ ...card, own: "declined" })).toBe("decline");
    expect(chosenResponse({ ...card, own: null })).toBeNull();
  });

  it("dit l'état dans l'agenda, refusée comprise", () => {
    expect(calendarState(card)).toBe("Ajoutée à votre agenda, en attente de votre réponse.");
    expect(calendarState({ ...card, pending: false, own: "accepted" })).toBe("Dans votre agenda.");
    expect(calendarState({ ...card, pending: false, own: "declined" })).toBe(
      "Refusée : elle n'apparaît plus dans votre agenda.",
    );
    expect(calendarState({ ...card, in_calendar: null })).toBeNull();
    // Refusée : l'événement a quitté l'agenda, la carte le dit.
    expect(calendarState({ ...card, in_calendar: null, pending: false, own: "declined" })).toBe(
      "Refusée : elle n'apparaît plus dans votre agenda.",
    );
  });

  it("dit à qui part la réponse, d'après Rust", () => {
    expect(replyRecipientNote(card)).toBe("La réponse sera envoyée à alice@example.com.");
    expect(replyRecipientNote({ ...card, reply_to: null })).toBeNull();
  });

  it("explique pourquoi les réponses sont indisponibles", () => {
    expect(withheldNote(card)).toBeNull();
    expect(withheldNote({ ...card, respondable: false, responses_withheld: true })).toContain(
      "répondez depuis le message de l'organisateur",
    );
  });

  it("rappelle le commentaire envoyé avec la réponse", () => {
    expect(sentCommentNote(card)).toBeNull();
    expect(sentCommentNote({ ...card, response_comment: "En congés" })).toBe(
      "Votre commentaire : « En congés »",
    );
  });
});

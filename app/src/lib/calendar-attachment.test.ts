// Fichier d'agenda joint à un mail : aperçu court de ce qu'il propose
// (heures déjà dans le fuseau de l'utilisateur, appliqué par Rust).
import { describe, expect, it } from "vitest";
import { type CalendarAttachmentOffer, attachmentOfferText } from "./calendar-attachment";

const trip = {
  title: "Train Paris-Lyon",
  location: "Gare de Lyon",
  start: "2025-06-11T15:30:00",
  all_day: false,
  recurring: false,
};
const ticket: CalendarAttachmentOffer = { events: 1, event: trip };

describe("attachmentOfferText", () => {
  it("montre le titre et le début d'un seul événement", () => {
    expect(attachmentOfferText(ticket, "fr")).toBe(
      "Train Paris-Lyon, mercredi 11 juin 2025 à 15:30",
    );
  });

  it("montre la date d'une journée entière", () => {
    const day = {
      ...ticket,
      event: { ...trip, title: "Salon", start: "2025-06-11", all_day: true },
    };
    expect(attachmentOfferText(day, "fr")).toBe("Salon, mercredi 11 juin 2025, journée entière");
  });

  it("nomme un événement sans titre et une date illisible", () => {
    const blank = { ...ticket, event: { ...trip, title: "  ", start: null } };
    expect(attachmentOfferText(blank, "fr")).toBe("Sans titre, Date illisible");
  });

  it("compte les événements d'un programme", () => {
    expect(attachmentOfferText({ events: 3, event: null }, "fr")).toBe("3 événements");
  });
});

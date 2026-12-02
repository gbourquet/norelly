// Réunion : compte expéditeur proposé, sujet et texte de l'invitation
// (lisible par les clients qui ne comprennent pas les invitations).
import { beforeEach, describe, expect, it } from "vitest";
import { defaultSender, invitationSubject, invitationText, noticeOf } from "./meeting";
import type { EventForm } from "./event-editor.svelte";
import { emptyRepeat } from "./repeat";
import { setLocale } from "./paraglide/runtime.js";
import type { AccountDto, CalendarDto } from "./ipc/api";

const form: EventForm = {
  title: "Revue de projet",
  calendar: 2,
  allDay: false,
  startDate: "2026-12-07",
  startTime: "10:00",
  endDate: "2026-12-07",
  endTime: "11:00",
  zone: "Europe/Paris",
  endZone: "Europe/Paris",
  location: "Salle 2",
  description: "Ordre du jour :\nbudget",
  conference: "https://visio.example/abc",
  transparency: "busy",
  mail: null,
  repeat: emptyRepeat(),
  reminders: [],
  attendees: [{ name: "Bob", address: "bob@example.org" }],
  sender: null,
};

const calendars = [
  { id: 1, owner: { kind: "this_computer" } },
  { id: 2, owner: { kind: "account", account: 7 } },
] as unknown as CalendarDto[];
const accounts = [{ id: 5 }, { id: 7 }] as unknown as AccountDto[];

beforeEach(() => {
  setLocale("fr", { reload: false });
});

describe("compte expéditeur", () => {
  it("celui de l'agenda, sinon le premier compte", () => {
    expect(defaultSender(2, calendars, accounts)).toBe(7);
    expect(defaultSender(1, calendars, accounts)).toBe(5);
    expect(defaultSender(null, calendars, accounts)).toBe(5);
    expect(defaultSender(1, calendars, [])).toBeNull();
  });

  it("le compte d'un agenda disparu n'est pas proposé", () => {
    expect(defaultSender(2, calendars, [{ id: 5 }] as unknown as AccountDto[])).toBe(5);
  });
});

describe("invitation", () => {
  it("sujet : titre et date", () => {
    expect(invitationSubject(form, "fr")).toBe(
      "Invitation : Revue de projet (lundi 7 décembre 2026, 10:00 – 11:00)",
    );
  });

  it("sans titre : un titre par défaut", () => {
    expect(invitationSubject({ ...form, title: "  " }, "fr")).toMatch(/^Invitation : Réunion \(/);
  });

  it("texte : titre, date et fuseau, lieu, visio, description", () => {
    expect(invitationText(form, "fr")).toBe(
      [
        "Revue de projet",
        "lundi 7 décembre 2026, 10:00 – 11:00 (Europe/Paris)",
        "Lieu : Salle 2",
        "Visio : https://visio.example/abc",
        "",
        "Ordre du jour :",
        "budget",
      ].join("\n"),
    );
  });

  it("journée entière, sans lieu ni description", () => {
    const allDay: EventForm = {
      ...form,
      allDay: true,
      location: "",
      conference: "",
      description: "",
    };
    expect(invitationText(allDay, "fr")).toBe(
      ["Revue de projet", "lundi 7 décembre 2026, journée entière"].join("\n"),
    );
  });

  it("en anglais", () => {
    setLocale("en", { reload: false });
    expect(invitationSubject(form, "en")).toMatch(/^Invitation: Revue de projet \(/);
    expect(invitationText(form, "en")).toContain("Location: Salle 2");
  });
});

describe("prévenir les participants", () => {
  it("mise à jour et annulation : sujet et texte", () => {
    const when = "lundi 7 décembre 2026, 10:00 – 11:00";
    expect(noticeOf(form, "fr")).toEqual({
      update_subject: `Mise à jour : Revue de projet (${when})`,
      update_text: invitationText(form, "fr"),
      cancel_subject: `Annulé : Revue de projet (${when})`,
      cancel_text: ["Cette réunion est annulée.", "", invitationText(form, "fr")].join("\n"),
    });
  });

  it("en anglais", () => {
    setLocale("en", { reload: false });
    const notice = noticeOf(form, "en");
    expect(notice.update_subject).toMatch(/^Updated: Revue de projet \(/);
    expect(notice.cancel_subject).toMatch(/^Cancelled: Revue de projet \(/);
    expect(notice.cancel_text).toMatch(/^This meeting has been cancelled\.\n/);
  });
});

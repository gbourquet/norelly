// Prévenir les participants d'une réunion modifiée ou supprimée : question
// posée à l'organisateur, réunions concernées, décompte des réponses.
import { describe, expect, it } from "vitest";
import { NoticeQuestion, notifiable, responseCounts } from "./attendee-notice.svelte";
import type { AttendeeDto, CalendarEventDto } from "./ipc/api";

function attendee(address: string, response: AttendeeDto["response"]): AttendeeDto {
  return { name: "", address, response };
}

const meeting = {
  organizer: { name: "Alice", address: "alice@example.com" },
  organizer_account: 7,
  attendees: [
    attendee("ALICE@example.com", "accepted"),
    attendee("bob@example.org", "needs_action"),
  ],
} as Pick<CalendarEventDto, "organizer" | "organizer_account" | "attendees">;

describe("question « Prévenir les participants ? »", () => {
  it("fermée tant que rien n'est demandé, puis rend le choix", async () => {
    const question = new NoticeQuestion();
    expect(question.open).toBe(false);
    const answer = question.ask("delete");
    expect(question.open).toBe(true);
    expect(question.action).toBe("delete");
    question.answer("send");
    expect(await answer).toBe("send");
    expect(question.open).toBe(false);
  });

  it("annulée : rien", async () => {
    const question = new NoticeQuestion();
    const answer = question.ask("edit");
    question.cancel();
    expect(await answer).toBeNull();
  });

  it("une nouvelle question annule celle encore ouverte", async () => {
    const question = new NoticeQuestion();
    const first = question.ask("edit");
    const second = question.ask("delete");
    expect(await first).toBeNull();
    question.answer("skip");
    expect(await second).toBe("skip");
  });
});

describe("réunions dont on prévient les participants", () => {
  it("organisée par un compte, avec un autre participant", () => {
    expect(notifiable(meeting)).toBe(true);
  });

  it("pas une invitation reçue, ni un événement sans autre participant", () => {
    expect(notifiable({ ...meeting, organizer_account: null })).toBe(false);
    expect(notifiable({ ...meeting, attendees: [attendee("alice@example.com", "accepted")] })).toBe(
      false,
    );
    expect(notifiable(null)).toBe(false);
  });
});

describe("décompte des réponses", () => {
  it("oui, peut-être, non, sans réponse ; l'organisateur n'est pas compté", () => {
    expect(
      responseCounts({
        ...meeting,
        attendees: [
          ...meeting.attendees,
          attendee("carol@example.net", "declined"),
          attendee("dave@example.com", "tentative"),
          attendee("erin@example.com", "accepted"),
          attendee("frank@example.com", "delegated"),
        ],
      }),
    ).toEqual({ accepted: 1, tentative: 1, declined: 1, waiting: 2 });
  });
});

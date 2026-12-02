// Proposer un autre horaire depuis la carte d'une invitation reçue : quand
// le proposer, saisie préremplie avec l'horaire prévu, horaire envoyé à
// Rust (qui le revalide), texte lisible du message pour les clients qui
// ignorent les contre-propositions, proposition envoyée ou refusée
// rappelée sur la carte, envoi et erreurs.
import { describe, expect, it, vi } from "vitest";
import type { Invitation } from "./ipc/api";
import { IpcFailure } from "./errors";
import {
  CounterProposalState,
  canProposeTime,
  counterFormOf,
  counterMail,
  counterTimes,
  sentCounterNote,
  type CounterApi,
} from "./counter-proposal.svelte";

const card: Invitation = {
  method: "request",
  uid: "revue@example.com",
  title: "Revue de projet",
  location: "",
  start: "2026-12-02T10:00:00",
  end: "2026-12-02T11:00:00",
  all_day: false,
  recurring: false,
  status: "confirmed",
  organizer: {
    name: "Alice Martin",
    address: "alice@example.com",
    role: "chair",
    partstat: "accepted",
    is_self: false,
  },
  attendees: [],
  organizer_check: "unverified",
  own: "needs_action",
  in_calendar: { calendar: 3, uid: "revue@example.com" },
  pending: true,
  conflicts: [],
  review: { standing: "current", proposal: "nothing", is_update: false, changes: [] },
  counter: null,
  sent_counter: null,
  respondable: true,
  responses_withheld: false,
  reply_to: null,
  notify_by_default: true,
  response_comment: "",
};

describe("proposer un autre horaire", () => {
  it("seulement pour une invitation de l'agenda, à un autre organisateur", () => {
    expect(canProposeTime(card)).toBe(true);
    expect(canProposeTime({ ...card, own: null })).toBe(false);
    expect(canProposeTime({ ...card, in_calendar: null })).toBe(false);
    expect(canProposeTime({ ...card, status: "cancelled" })).toBe(false);
    expect(canProposeTime({ ...card, method: "cancel" })).toBe(false);
    expect(
      canProposeTime({
        ...card,
        organizer: {
          name: "",
          address: "moi@example.com",
          role: "chair",
          partstat: "accepted",
          is_self: true,
        },
      }),
    ).toBe(false);
    expect(canProposeTime({ ...card, start: null, end: null })).toBe(false);
  });

  it("préremplit la saisie avec l'horaire prévu", () => {
    expect(counterFormOf(card)).toEqual({
      allDay: false,
      startDate: "2026-12-02",
      startTime: "10:00",
      endDate: "2026-12-02",
      endTime: "11:00",
      comment: "",
    });
    const allDay = {
      ...card,
      all_day: true,
      start: "2026-12-02T00:00:00",
      end: "2026-12-04T00:00:00",
    };
    expect(counterFormOf(allDay)).toMatchObject({
      allDay: true,
      startDate: "2026-12-02",
      endDate: "2026-12-03",
    });
  });

  it("envoie l'horaire saisi dans le fuseau de l'utilisateur", () => {
    const form = { ...counterFormOf(card), startDate: "2026-12-03", endDate: "2026-12-03" };
    expect(counterTimes(form, "Europe/Paris")).toEqual({
      kind: "timed",
      start: { date: { year: 2026, month: 12, day: 3 }, hour: 10, minute: 0 },
      start_zone: "Europe/Paris",
      end: { date: { year: 2026, month: 12, day: 3 }, hour: 11, minute: 0 },
      end_zone: "Europe/Paris",
    });
    expect(counterTimes({ ...form, allDay: true, endDate: "2026-12-04" }, "Europe/Paris")).toEqual({
      kind: "all_day",
      first: { year: 2026, month: 12, day: 3 },
      last: { year: 2026, month: 12, day: 4 },
    });
  });

  it("écrit un message lisible sans les contre-propositions", () => {
    const form = {
      ...counterFormOf(card),
      startDate: "2026-12-03",
      endDate: "2026-12-03",
      startTime: "14:00",
      endTime: "15:00",
      comment: "  Jeudi m'irait mieux.  ",
    };
    const mail = counterMail(card, form, "fr");
    expect(mail.subject).toBe("Nouvel horaire proposé : Revue de projet");
    expect(mail.text).toBe(
      "Je propose un autre horaire pour « Revue de projet » :\n" +
        "jeudi 3 décembre 2026, 14:00 – 15:00\n\n" +
        "Horaire prévu : mercredi 2 décembre 2026, 10:00 – 11:00\n\n" +
        "Jeudi m'irait mieux.",
    );
    expect(counterMail(card, { ...form, comment: "" }, "fr").text).not.toContain("\n\n\n");
  });

  it("rappelle la proposition envoyée, puis son refus", () => {
    expect(sentCounterNote(card, "fr")).toBeNull();
    const times = {
      kind: "timed" as const,
      start: "2026-12-03T14:00:00",
      start_zone: "Europe/Paris",
      end: "2026-12-03T15:00:00",
      end_zone: "Europe/Paris",
    };
    expect(sentCounterNote({ ...card, sent_counter: { times, declined: false } }, "fr")).toBe(
      "Vous avez proposé un autre horaire : jeudi 3 décembre 2026, 14:00 – 15:00.",
    );
    expect(sentCounterNote({ ...card, sent_counter: { times, declined: true } }, "fr")).toBe(
      "L'organisateur a refusé votre proposition (jeudi 3 décembre 2026, 14:00 – 15:00).",
    );
  });
});

describe("dialogue de proposition", () => {
  function setup(fail = false) {
    const api: CounterApi = {
      proposeNewTime: vi.fn(async () => {
        if (fail) throw new IpcFailure("event_end_before_start");
      }),
    };
    const sent = vi.fn();
    const state = new CounterProposalState(api, { zone: () => "Europe/Paris", onSent: sent });
    return { api, sent, state };
  }

  it("s'ouvre prérempli et refuse l'horaire prévu", async () => {
    const { api, state } = setup();
    state.start(7, card);
    expect(state.open).toBe(true);
    expect(state.unchanged).toBe(true);
    expect(await state.send("fr")).toBe(false);
    expect(api.proposeNewTime).not.toHaveBeenCalled();
    expect(state.error).toBe("Choisissez un horaire différent de celui prévu.");
  });

  it("envoie la proposition puis se ferme", async () => {
    const { api, sent, state } = setup();
    state.start(7, card);
    state.form.startTime = "14:00";
    state.form.endTime = "15:00";
    state.form.comment = "Plutôt l'après-midi";
    expect(await state.send("fr")).toBe(true);
    expect(api.proposeNewTime).toHaveBeenCalledWith(
      7,
      expect.objectContaining({
        comment: "Plutôt l'après-midi",
        subject: "Nouvel horaire proposé : Revue de projet",
        times: expect.objectContaining({ kind: "timed", start_zone: "Europe/Paris" }),
      }),
    );
    expect(sent).toHaveBeenCalledTimes(1);
    expect(state.open).toBe(false);
  });

  it("garde le dialogue ouvert et montre le refus de Rust", async () => {
    const { state } = setup(true);
    state.start(7, card);
    state.form.startTime = "14:00";
    state.form.endTime = "13:00";
    expect(await state.send("fr")).toBe(false);
    expect(state.open).toBe(true);
    expect(state.error).not.toBeNull();
    expect(state.busy).toBe(false);
  });
});

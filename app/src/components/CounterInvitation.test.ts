// Carte d'une proposition d'un autre horaire : qui propose, horaires
// proposé et actuel, message du participant ; « Accepter la proposition »
// et « Refuser » tant qu'elle est à traiter, avec le sujet et le texte
// lisible écrits par l'interface ; état une fois traitée ; échec affiché.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import CounterInvitation from "./CounterInvitation.svelte";
import type { Invitation } from "../lib/ipc/api";
import { IpcFailure } from "../lib/errors";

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
  counter,
  sent_counter: null,
};

function mount(state: NonNullable<Invitation["counter"]>["state"] = "pending") {
  const api = {
    acceptCounter: vi.fn(async () => null),
    declineCounter: vi.fn(async () => null),
  };
  const onAnswered = vi.fn();
  const shown = { ...counter, state };
  render(CounterInvitation, {
    props: {
      message: 42,
      card: { ...card, counter: shown },
      counter: shown,
      locale: "fr-FR",
      api,
      onAnswered,
    },
  });
  return { api, onAnswered };
}

describe("carte d'une proposition d'horaire", () => {
  it("montre qui propose, les deux horaires et son message, sans avertissement", () => {
    mount();
    expect(screen.getByText("Bob propose un autre horaire.")).toBeTruthy();
    expect(screen.getByText("Horaire proposé")).toBeTruthy();
    expect(screen.getByText("Horaire actuel")).toBeTruthy();
    expect(screen.getByText("Plutôt l'après-midi")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("accepte : la réunion déplacée, le message écrit dans la langue de l'utilisateur", async () => {
    const { api, onAnswered } = mount();
    await fireEvent.click(screen.getByRole("button", { name: "Accepter la proposition" }));
    await waitFor(() => expect(onAnswered).toHaveBeenCalled());
    expect(api.acceptCounter).toHaveBeenCalledWith(
      42,
      "Mis à jour : Revue de projet",
      expect.stringContaining("Revue de projet"),
    );
    expect(api.declineCounter).not.toHaveBeenCalled();
  });

  it("refuse : le participant prévenu", async () => {
    const { api, onAnswered } = mount();
    await fireEvent.click(screen.getByRole("button", { name: "Refuser" }));
    await waitFor(() => expect(onAnswered).toHaveBeenCalled());
    expect(api.declineCounter).toHaveBeenCalledWith(
      42,
      "Proposition refusée : Revue de projet",
      expect.stringContaining("Revue de projet"),
    );
  });

  it("une proposition traitée n'offre plus de bouton et dit son état", () => {
    mount("declined");
    expect(screen.queryByRole("button", { name: "Refuser" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Accepter la proposition" })).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("Proposition refusée");
  });

  it("affiche l'échec de l'envoi et garde les boutons", async () => {
    const { api, onAnswered } = mount();
    api.acceptCounter.mockRejectedValueOnce(new IpcFailure("counter_not_pending"));
    await fireEvent.click(screen.getByRole("button", { name: "Accepter la proposition" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("n'est plus à traiter");
    expect(onAnswered).not.toHaveBeenCalled();
    expect(
      (screen.getByRole("button", { name: "Accepter la proposition" }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);
  });
});

describe("boutons de la proposition et commandes du registre", () => {
  it("infobulle « Libellé — Touche » sur chaque bouton", () => {
    mount();
    expect(screen.getByRole("button", { name: "Accepter la proposition" }).title).toBe(
      "Déplacer la réunion à l'horaire proposé et prévenir tous les participants — Maj+Y",
    );
    expect(screen.getByRole("button", { name: "Refuser" }).title).toBe(
      "Garder l'horaire actuel et prévenir le participant — Maj+N",
    );
  });

  it("la commande du registre répond comme le bouton", async () => {
    const api = {
      acceptCounter: vi.fn(async () => null),
      declineCounter: vi.fn(async () => null),
    };
    const onAnswered = vi.fn();
    const { component } = render(CounterInvitation, {
      props: { message: 42, card, counter, locale: "fr-FR", api, onAnswered },
    });
    await component.answer(false);
    expect(api.declineCounter).toHaveBeenCalledWith(
      42,
      "Proposition refusée : Revue de projet",
      expect.stringContaining("Revue de projet"),
    );
    expect(onAnswered).toHaveBeenCalled();
  });
});

// Réponse à une invitation sur sa carte : chaque bouton porte l'infobulle
// « Libellé — Touche » de sa commande du registre, et la commande répond
// comme le bouton (avec le commentaire saisi sur la carte).
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/svelte";
import InvitationResponse from "./InvitationResponse.svelte";
import type { Invitation } from "../lib/ipc/api";

const card: Invitation = {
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

describe("réponse à une invitation", () => {
  it("infobulle « Libellé — Touche » sur chaque bouton", () => {
    render(InvitationResponse, { props: { card, onRespond: vi.fn(async () => undefined) } });
    expect(screen.getByRole("button", { name: "Accepter" }).title).toBe(
      "Accepter l'invitation : elle reste dans votre agenda — Maj+A",
    );
    expect(screen.getByRole("button", { name: "Peut-être" }).title).toContain("— Maj+M");
    expect(screen.getByRole("button", { name: "Refuser" }).title).toContain("— Maj+D");
  });

  it("la commande du registre répond comme le bouton, avec le commentaire saisi", async () => {
    const onRespond = vi.fn(async () => undefined);
    const { component } = render(InvitationResponse, { props: { card, onRespond } });
    await fireEvent.input(screen.getByRole("textbox"), { target: { value: "J'y serai" } });
    await component.respond("tentative");
    expect(onRespond).toHaveBeenCalledTimes(1);
    const [response, reply] = onRespond.mock.calls[0] as unknown as [string, unknown];
    expect(response).toBe("tentative");
    expect(JSON.stringify(reply)).toContain("J'y serai");
  });
});

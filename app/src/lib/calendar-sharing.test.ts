import { describe, expect, it, vi } from "vitest";
import type {
  CalendarDto,
  CalendarSharesDto,
  CalendarSharingDto,
  ShareAccessDto,
  ShareInvitationDto,
  ShareReplyDto,
} from "./ipc/api";
import { IpcFailure } from "./errors";
import { CalendarSharing, type CalendarSharingApi } from "./calendar-sharing.svelte";
import { m } from "./paraglide/messages.js";

const cal = (id: number, name = `Agenda ${id}`): CalendarDto => ({
  id,
  name,
  color: { background: "#3366cc", text: "#ffffff" },
  visible: true,
  primary: false,
  owner: { kind: "account", account: 7 },
  read_only: false,
});

const shares = (...ids: string[]): CalendarSharesDto => ({
  sharees: ids.map((id) => ({
    id: `mailto:${id}`,
    address: id,
    name: "",
    access: "read",
    status: "pending",
  })),
  omitted: 0,
});

const invitation = (uid: string, name = "Famille"): ShareInvitationDto => ({
  account_id: 7,
  uid,
  calendar_name: name,
  owner_name: "Bob",
  owner_address: "bob@example.com",
  access: "read_write",
});

function fakeApi() {
  return {
    calendarSharingSupport: vi.fn(async (): Promise<CalendarSharingDto[]> => [
      { calendar_id: 1, state: "available" },
      { calendar_id: 2, state: "not_owner" },
    ]),
    /* eslint-disable @typescript-eslint/no-unused-vars */
    calendarShares: vi.fn(async (id: number) => shares("carol@example.com")),
    shareCalendar: vi.fn(async (id: number, address: string, access: ShareAccessDto) =>
      shares("carol@example.com", address),
    ),
    unshareCalendar: vi.fn(async (id: number, sharee: string) => shares()),
    calendarShareInvitations: vi.fn(async () => [invitation("u1")]),
    replyCalendarShare: vi.fn(
      async (
        account: number,
        uid: string,
        accept: boolean,
        fallback: string,
      ): Promise<ShareReplyDto> =>
        accept
          ? { outcome: "linked", calendar_id: 12 }
          : { outcome: "declined", calendar_id: null },
    ),
    /* eslint-enable @typescript-eslint/no-unused-vars */
  } satisfies CalendarSharingApi;
}

function fakeView() {
  return { loadCalendars: vi.fn(async () => undefined), load: vi.fn(async () => undefined) };
}

describe("CalendarSharing", () => {
  it("lit l'état du partage de chaque agenda ; inconnu sans réponse", async () => {
    const sharing = new CalendarSharing(fakeApi(), fakeView());
    expect(sharing.stateOf(1)).toBe("unknown");
    await sharing.loadSupport();
    expect(sharing.stateOf(1)).toBe("available");
    expect(sharing.stateOf(2)).toBe("not_owner");
    expect(sharing.stateOf(3)).toBe("unknown");
  });

  it("un échec de lecture laisse tous les agendas en état inconnu", async () => {
    const api = fakeApi();
    api.calendarSharingSupport.mockRejectedValueOnce(new IpcFailure("internal"));
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.loadSupport();
    expect(sharing.stateOf(1)).toBe("unknown");
  });

  it("explique pourquoi le partage n'est pas proposé, rien s'il l'est", () => {
    const sharing = new CalendarSharing(fakeApi(), fakeView());
    expect(sharing.unavailableText("available")).toBeNull();
    expect(sharing.unavailableText("not_online")).toBe(m.calendar_share_not_online());
    expect(sharing.unavailableText("not_owner")).toBe(m.calendar_share_not_owner());
    expect(sharing.unavailableText("not_supported")).toBe(m.calendar_share_not_supported());
    expect(sharing.unavailableText("unknown")).toBe(m.calendar_share_unknown());
  });

  it("ouvre la fenêtre et relit les personnes qui ont accès", async () => {
    const api = fakeApi();
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.open(cal(1, "Famille"));
    expect(api.calendarShares).toHaveBeenCalledWith(1);
    expect(sharing.dialog?.name).toBe("Famille");
    expect(sharing.dialog?.sharees.map((s) => s.address)).toEqual(["carol@example.com"]);
    expect(sharing.dialog?.loading).toBe(false);
  });

  it("invite une adresse avec le droit choisi, puis vide le champ", async () => {
    const api = fakeApi();
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.open(cal(1));
    const dialog = sharing.dialog;
    if (dialog === null) throw new Error("fenêtre attendue");
    expect(dialog.canInvite).toBe(false);
    dialog.address = "  dave@example.com ";
    dialog.access = "read_write";
    expect(dialog.canInvite).toBe(true);
    await sharing.invite();
    expect(api.shareCalendar).toHaveBeenCalledWith(1, "dave@example.com", "read_write");
    expect(dialog.sharees.map((s) => s.address)).toEqual(["carol@example.com", "dave@example.com"]);
    expect(dialog.address).toBe("");
    expect(dialog.error).toBeNull();
  });

  it("un refus reste dans la fenêtre, l'adresse est gardée", async () => {
    const api = fakeApi();
    api.shareCalendar.mockRejectedValueOnce(new IpcFailure("calendar_share_own_address"));
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.open(cal(1));
    const dialog = sharing.dialog;
    if (dialog === null) throw new Error("fenêtre attendue");
    dialog.address = "alice@example.com";
    await sharing.invite();
    expect(dialog.error).toBe(m.err_calendar_share_own_address());
    expect(dialog.address).toBe("alice@example.com");
    expect(dialog.busy).toBe(false);
  });

  it("retire l'accès d'une personne par sa désignation", async () => {
    const api = fakeApi();
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.open(cal(1));
    await sharing.remove("mailto:carol@example.com");
    expect(api.unshareCalendar).toHaveBeenCalledWith(1, "mailto:carol@example.com");
    expect(sharing.dialog?.sharees).toEqual([]);
  });

  it("lit les invitations reçues ; un échec les vide sans bloquer", async () => {
    const api = fakeApi();
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.loadInvitations();
    expect(sharing.invitations.map((i) => i.uid)).toEqual(["u1"]);
    api.calendarShareInvitations.mockRejectedValueOnce(new IpcFailure("internal"));
    await sharing.loadInvitations();
    expect(sharing.invitations).toEqual([]);
  });

  it("accepte une invitation : agenda ajouté, listes relues, annonce", async () => {
    const api = fakeApi();
    const view = fakeView();
    const sharing = new CalendarSharing(api, view);
    await sharing.loadInvitations();
    api.calendarShareInvitations.mockResolvedValueOnce([]);
    await sharing.reply(invitation("u1", "Famille"), true);
    expect(api.replyCalendarShare).toHaveBeenCalledWith(7, "u1", true, "Famille");
    expect(view.loadCalendars).toHaveBeenCalled();
    expect(sharing.invitations).toEqual([]);
    expect(sharing.notice).toBe(m.calendar_share_accepted({ name: "Famille" }));
  });

  it("une invitation sans nom d'agenda donne un nom de repli", async () => {
    const api = fakeApi();
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.reply(invitation("u2", ""), true);
    expect(api.replyCalendarShare).toHaveBeenCalledWith(
      7,
      "u2",
      true,
      m.calendar_share_fallback_name({ owner: "Bob (bob@example.com)" }),
    );
  });

  it("le nom de repli suit la règle de l'invitant : nom et adresse quand elle est connue", () => {
    const sharing = new CalendarSharing(fakeApi(), fakeView());
    const name = (owner_name: string, owner_address: string | null) =>
      sharing.invitationName({ ...invitation("u1", ""), owner_name, owner_address });
    const fallback = (owner: string) => m.calendar_share_fallback_name({ owner });
    expect(name("Bob", "bob@example.com")).toBe(fallback("Bob (bob@example.com)"));
    expect(name("", "bob@example.com")).toBe(fallback("bob@example.com"));
    expect(name("Bob", null)).toBe(fallback("Bob"));
    expect(name("", null)).toBe(fallback(m.calendar_share_someone()));
  });

  it("l'invitant s'affiche avec son adresse quand elle est connue", () => {
    const sharing = new CalendarSharing(fakeApi(), fakeView());
    const from = (owner_name: string, owner_address: string | null) =>
      sharing.inviter({ ...invitation("u1"), owner_name, owner_address });
    // Le nom vient de Rust, déjà écarté s'il imite une adresse.
    expect(from("Bob", "bob@example.com")).toBe("Bob (bob@example.com)");
    expect(from("", "bob@example.com")).toBe("bob@example.com");
    expect(from("Bob", null)).toBe("Bob");
    expect(from("", null)).toBe(m.calendar_share_someone());
  });

  it("acceptée sans agenda désigné : invite à relier de nouveau", async () => {
    const api = fakeApi();
    api.replyCalendarShare.mockResolvedValueOnce({
      outcome: "accepted_not_linked",
      calendar_id: null,
    });
    const sharing = new CalendarSharing(api, fakeView());
    await sharing.reply(invitation("u1"), true);
    expect(sharing.notice).toBe(m.calendar_share_accepted_not_linked());
  });

  it("refuse une invitation : rien n'est ajouté, l'échec est affiché", async () => {
    const api = fakeApi();
    const view = fakeView();
    const sharing = new CalendarSharing(api, view);
    await sharing.reply(invitation("u1"), false);
    expect(api.replyCalendarShare).toHaveBeenCalledWith(7, "u1", false, "Famille");
    expect(view.loadCalendars).not.toHaveBeenCalled();
    expect(sharing.notice).toBeNull();
    api.replyCalendarShare.mockRejectedValueOnce(new IpcFailure("calendar_share_unknown"));
    await sharing.reply(invitation("u1"), false);
    expect(sharing.error).toBe(m.err_calendar_share_unknown());
  });
});

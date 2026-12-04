// Liste des agendas et ses dialogues : groupes par propriétaire, case
// pour afficher ou masquer, menu « ⋯ » (sans suppression pour un agenda
// principal), « Nouvel agenda », création et confirmation de suppression
// avec le nombre d'événements.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import CalendarList from "./CalendarList.svelte";
import CalendarDialog from "./CalendarDialog.svelte";
import DeleteCalendarDialog from "./DeleteCalendarDialog.svelte";
import { CommandRegistry } from "../lib/commands/registry";
import { CalendarManager, type CalendarManageApi } from "../lib/calendar-manage.svelte";
import { CalendarSharing, type CalendarSharingApi } from "../lib/calendar-sharing.svelte";
import CalendarShareDialog from "./CalendarShareDialog.svelte";
import { IpcFailure } from "../lib/errors";
import type { AccountDto, CalendarDto, CalendarOwnerDto } from "../lib/ipc/api";

const LOCAL: CalendarOwnerDto = { kind: "this_computer" };

const cal = (id: number, owner: CalendarOwnerDto, extra: Partial<CalendarDto> = {}) =>
  ({
    id,
    name: `Agenda ${id}`,
    color: { background: "#3366cc", text: "#ffffff" },
    visible: true,
    primary: false,
    owner,
    read_only: false,
    ...extra,
  }) satisfies CalendarDto;

const accounts = [{ id: 7, address: "alice@example.com" }] as AccountDto[];

function fakeApi() {
  return {
    createCalendar: vi.fn(async (owner: CalendarOwnerDto, name: string) => cal(9, owner, { name })),
    renameCalendar: vi.fn(async () => undefined),
    setCalendarColor: vi.fn(async () => undefined),
    setCalendarVisible: vi.fn(async () => undefined),
    calendarEventCount: vi.fn(async () => 3),
    deleteCalendar: vi.fn(async () => 3),
    exportCalendar: vi.fn(async () => ({ events: 5, file_name: "Sport.ics" })),
    subscribeCalendar: vi.fn(async (_url: string, name: string) => cal(10, LOCAL, { name })),
    refreshCalendarSubscription: vi.fn(async () => true),
    unsubscribeCalendar: vi.fn(async () => 2),
  } satisfies CalendarManageApi;
}

function fakeSharingApi() {
  return {
    calendarSharingSupport: vi.fn(async () => [
      { calendar_id: 2, state: "available" as const },
      { calendar_id: 3, state: "not_owner" as const },
    ]),
    calendarShares: vi.fn(async () => ({
      sharees: [
        {
          id: "mailto:carol@example.com",
          address: "carol@example.com",
          name: "Carol",
          access: "read" as const,
          status: "accepted" as const,
        },
      ],
      omitted: 0,
    })),
    shareCalendar: vi.fn(async () => ({ sharees: [], omitted: 0 })),
    unshareCalendar: vi.fn(async () => ({ sharees: [], omitted: 0 })),
    calendarShareInvitations: vi.fn(async () => [
      {
        account_id: 7,
        uid: "u1",
        calendar_name: "Famille",
        owner_name: "Bob",
        owner_address: "bob@example.com",
        fallback_name: "Bob (bob@example.com)",
        access: "read_write" as const,
      },
    ]),
    replyCalendarShare: vi.fn(async () => ({ outcome: "declined" as const, calendar_id: null })),
  } satisfies CalendarSharingApi;
}

function sharing(api = fakeSharingApi()) {
  return new CalendarSharing(api, {
    loadCalendars: async () => undefined,
    load: async () => undefined,
  });
}

function manager(api = fakeApi()) {
  return new CalendarManager(api, {
    loadCalendars: async () => undefined,
    load: async () => undefined,
  });
}

describe("liste des agendas", () => {
  const calendars = [
    cal(1, LOCAL, { name: "Sur cet ordinateur", primary: true }),
    cal(2, { kind: "account", account: 7 }, { name: "Agenda", primary: true }),
    cal(3, { kind: "account", account: 7 }, { name: "Sport", visible: false }),
    cal(4, LOCAL, {
      name: "Fériés",
      read_only: true,
      subscription: { host: "example.org", last_success: "2025-06-02T08:00:00", failure: null },
    }),
    cal(5, LOCAL, {
      name: "Matchs",
      read_only: true,
      subscription: { host: "club.example", last_success: null, failure: "not_found" },
    }),
    // Agenda en ligne sans droit d'écriture (marqué par Rust).
    cal(6, { kind: "account", account: 7 }, { name: "Équipe", read_only: true }),
  ];

  function show(api = fakeApi(), share = sharing()) {
    const registry = new CommandRegistry<unknown>();
    const created = vi.fn();
    registry.register({
      id: "calendar.new",
      title: "Nouvel agenda",
      group: "Agenda",
      run: created,
    });
    const subscribe = vi.fn();
    registry.register({
      id: "calendar.subscribe",
      title: "S'abonner à un agenda",
      group: "Agenda",
      run: subscribe,
    });
    registry.register({
      id: "calendar.import",
      title: "Importer un agenda",
      group: "Agenda",
      run: vi.fn(),
    });
    const onEdit = vi.fn();
    const onDelete = vi.fn();
    // `context` est aussi une option de `render` : propriétés sous `props`.
    render(CalendarList, {
      props: {
        calendars,
        accounts,
        manager: manager(api),
        sharing: share,
        registry,
        context: null,
        onEdit,
        onDelete,
      },
    });
    return { api, created, subscribe, onEdit, onDelete, share };
  }

  it("range les agendas sous leur propriétaire, avec une case par agenda", () => {
    show();
    expect(screen.getByRole("heading", { name: "Sur cet ordinateur" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "alice@example.com" })).toBeTruthy();
    const sport = screen.getByRole("checkbox", { name: "Afficher « Sport »" });
    expect((sport as HTMLInputElement).checked).toBe(false);
    expect(
      (screen.getByRole("checkbox", { name: "Afficher « Agenda »" }) as HTMLInputElement).checked,
    ).toBe(true);
  });

  it("la case affiche ou masque l'agenda", async () => {
    const { api } = show();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Afficher « Sport »" }));
    await waitFor(() => expect(api.setCalendarVisible).toHaveBeenCalledWith(3, true));
  });

  it("« Nouvel agenda » est un bouton visible qui lance la commande", async () => {
    const { created } = show();
    await fireEvent.click(screen.getByRole("button", { name: /Nouvel agenda/ }));
    expect(created).toHaveBeenCalled();
  });

  /** Ouvre le menu « ⋯ » d'un agenda (bits-ui l'ouvre au pointeur). */
  async function openMenu(name: string): Promise<HTMLElement> {
    const label = `Actions de l'agenda « ${name} »`;
    await fireEvent.pointerDown(screen.getByRole("button", { name: label }), {
      button: 0,
      pointerType: "mouse",
    });
    return screen.findByRole("menu", { name: label });
  }

  const entries = (menu: HTMLElement) =>
    within(menu)
      .getAllByRole("menuitem")
      .map((i) => i.textContent?.trim());

  it("le menu d'un agenda principal ne propose pas de le supprimer", async () => {
    show();
    expect(entries(await openMenu("Agenda"))).toEqual([
      "Renommer…",
      "Changer la couleur…",
      "Exporter…",
    ]);
  });

  it("le menu d'un autre agenda propose de le renommer, le recolorer, le supprimer", async () => {
    const { onEdit, onDelete } = show();
    let menu = await openMenu("Sport");
    expect(entries(menu)).toEqual(["Renommer…", "Changer la couleur…", "Exporter…", "Supprimer…"]);
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Supprimer…" }));
    expect(onDelete).toHaveBeenCalledWith(calendars[2]);
    expect(onEdit).not.toHaveBeenCalled();
    menu = await openMenu("Sport");
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Renommer…" }));
    menu = await openMenu("Sport");
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Changer la couleur…" }));
    expect(onEdit).toHaveBeenCalledTimes(2);
    expect(onEdit).toHaveBeenLastCalledWith(calendars[2]);
  });

  it("« Exporter… » enregistre l'agenda et dit où", async () => {
    const { api } = show();
    const menu = await openMenu("Sport");
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Exporter…" }));
    await waitFor(() =>
      expect(api.exportCalendar).toHaveBeenCalledWith(3, expect.any(String), expect.any(String)),
    );
    const status = await screen.findByRole("status");
    expect(status.textContent).toContain("Sport.ics");
  });

  it("« S'abonner à un agenda… » est un bouton visible qui lance la commande", async () => {
    const { subscribe } = show();
    await fireEvent.click(screen.getByRole("button", { name: /S'abonner à un agenda/ }));
    expect(subscribe).toHaveBeenCalled();
  });

  it("les actions rares sont dans « Plus… », sous la liste", async () => {
    show();
    const more = screen.getByRole("button", { name: "Plus…" });
    expect(screen.queryByRole("button", { name: /Importer un agenda/ })).toBeNull();
    await fireEvent.pointerDown(more, { button: 0, pointerType: "mouse" });
    const menu = await screen.findByRole("menu", { name: "Plus…" });
    expect(entries(menu)).toEqual(["Importer un agenda…"]);
  });

  it("un agenda abonné se signale en lecture seule, et son dernier échec", () => {
    show();
    expect(
      screen.getByRole("img", {
        name: "Agenda abonné (example.org) : en lecture seule, mis à jour automatiquement",
      }),
    ).toBeTruthy();
    expect(
      screen.getByRole("img", {
        name: "Dernière mise à jour impossible : Aucun agenda n'est publié à ce lien (ou plus).",
      }),
    ).toBeTruthy();
    // Aucune adresse complète n'est montrée.
    expect(document.body.textContent).not.toMatch(/https?:|webcal:/);
  });

  it("un agenda en ligne en lecture seule se signale, sans rien d'autre à faire", async () => {
    show();
    const label = "Agenda en ligne en lecture seule : il se modifie seulement sur le serveur";
    expect(screen.getAllByRole("img", { name: label })).toHaveLength(1);
    expect(entries(await openMenu("Équipe"))).toEqual([
      "Renommer…",
      "Changer la couleur…",
      "Exporter…",
      "Supprimer…",
    ]);
  });

  it("le menu d'un agenda abonné propose de le rafraîchir et de s'en désabonner", async () => {
    const { api, onDelete } = show();
    let menu = await openMenu("Fériés");
    expect(entries(menu)).toEqual([
      "Rafraîchir",
      "Renommer…",
      "Changer la couleur…",
      "Exporter…",
      "Se désabonner…",
    ]);
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Rafraîchir" }));
    await waitFor(() => expect(api.refreshCalendarSubscription).toHaveBeenCalledWith(4));
    menu = await openMenu("Fériés");
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Se désabonner…" }));
    expect(onDelete).toHaveBeenCalledWith(calendars[3]);
  });

  it("dit pourquoi un agenda n'a pas pu être affiché ou masqué", async () => {
    const api = fakeApi();
    api.setCalendarVisible.mockRejectedValueOnce(new IpcFailure("storage"));
    show(api);
    expect(screen.queryByRole("alert")).toBeNull();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Afficher « Sport »" }));
    expect((await screen.findByRole("alert")).textContent?.trim()).not.toBe("");
  });

  it("un agenda masqué est grisé dans la liste", () => {
    show();
    const sport = screen.getByRole("checkbox", { name: "Afficher « Sport »" }).closest("li");
    const agenda = screen.getByRole("checkbox", { name: "Afficher « Agenda »" }).closest("li");
    expect(sport).toHaveClass("hidden");
    expect(agenda).not.toHaveClass("hidden");
  });

  it("« Partager… » est proposé pour un agenda en ligne qui se partage", async () => {
    const api = fakeSharingApi();
    const share = sharing(api);
    await share.loadSupport();
    show(fakeApi(), share);
    render(CalendarShareDialog, { sharing: share });
    const menu = await openMenu("Agenda");
    expect(entries(menu)).toContain("Partager…");
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Partager…" }));
    await waitFor(() => expect(api.calendarShares).toHaveBeenCalledWith(2));
    const dialog = await screen.findByRole("dialog", { name: "Partager « Agenda »" });
    expect(await within(dialog).findByText("Carol")).toBeTruthy();
    // L'adresse, quand elle est connue, dit sans ambiguïté qui perd l'accès.
    const remove = within(dialog).getByRole("button", {
      name: "Retirer l'accès de Carol (carol@example.com)",
    });
    expect(remove.getAttribute("title")).toBe("Retirer l'accès de Carol (carol@example.com)");
  });

  it("« Retirer » nomme l'adresse seule, ou l'identifiant, quand le nom manque", async () => {
    const api: CalendarSharingApi = {
      ...fakeSharingApi(),
      calendarShares: vi.fn(async () => ({
        sharees: [
          {
            id: "mailto:carole@norelly.test",
            address: "carole@norelly.test",
            name: "",
            access: "read" as const,
            status: "pending" as const,
          },
          {
            id: "principal:/principals/users/bob",
            address: null,
            name: "",
            access: "read_write" as const,
            status: "accepted" as const,
          },
        ],
        omitted: 0,
      })),
    };
    const share = new CalendarSharing(api, {
      loadCalendars: async () => undefined,
      load: async () => undefined,
    });
    await share.loadSupport();
    show(fakeApi(), share);
    render(CalendarShareDialog, { sharing: share });
    const menu = await openMenu("Agenda");
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Partager…" }));
    const dialog = await screen.findByRole("dialog", { name: "Partager « Agenda »" });
    expect(
      await within(dialog).findByRole("button", {
        name: "Retirer l'accès de carole@norelly.test",
      }),
    ).toBeTruthy();
    expect(
      within(dialog).getByRole("button", {
        name: "Retirer l'accès de principal:/principals/users/bob",
      }),
    ).toBeTruthy();
  });

  it("sans partage possible, le menu dit pourquoi au lieu de le proposer", async () => {
    const share = sharing();
    await share.loadSupport();
    show(fakeApi(), share);
    const menu = await openMenu("Sport");
    expect(entries(menu)).not.toContain("Partager…");
    expect(menu.textContent).toContain("seul son propriétaire peut le partager");
  });

  it("une invitation reçue s'accepte ou se refuse par des boutons visibles", async () => {
    const api = fakeSharingApi();
    const share = sharing(api);
    await share.loadInvitations();
    show(fakeApi(), share);
    expect(screen.getByText("Bob (bob@example.com) vous invite à « Famille »")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Accepter l'invitation à « Famille »" }),
    ).toBeTruthy();
    await fireEvent.click(
      screen.getByRole("button", { name: "Refuser l'invitation à « Famille »" }),
    );
    await waitFor(() => expect(api.replyCalendarShare).toHaveBeenCalledWith(7, "u1", false));
  });

  it("chaque agenda a son menu « ⋯ »", () => {
    show();
    for (const name of ["Sur cet ordinateur", "Agenda", "Sport", "Fériés"]) {
      expect(screen.getByRole("button", { name: `Actions de l'agenda « ${name} »` })).toBeTruthy();
    }
  });
});

describe("dialogue d'un agenda", () => {
  it("crée un agenda pour le compte choisi, avec la couleur choisie", async () => {
    const api = fakeApi();
    const m = manager(api);
    m.startCreate();
    const onClose = vi.fn();
    render(CalendarDialog, { open: true, accounts, manager: m, onClose });
    await fireEvent.input(screen.getByLabelText("Nom"), { target: { value: "Travail" } });
    await fireEvent.change(screen.getByLabelText("Rattaché à"), {
      target: { value: "account:7" },
    });
    await fireEvent.click(screen.getByRole("radio", { name: "Vert" }));
    await fireEvent.click(screen.getByRole("button", { name: "Créer l'agenda" }));
    await waitFor(() =>
      expect(api.createCalendar).toHaveBeenCalledWith(
        { kind: "account", account: 7 },
        "Travail",
        "#2e8540",
      ),
    );
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("modifie un agenda sans proposer de changer son propriétaire", async () => {
    const m = manager();
    m.startEdit(cal(3, LOCAL, { name: "Sport" }));
    render(CalendarDialog, { open: true, accounts, manager: m, onClose: vi.fn() });
    expect(screen.getByRole("heading", { name: "Modifier l'agenda" })).toBeTruthy();
    expect(screen.queryByLabelText("Rattaché à")).toBeNull();
    expect((screen.getByLabelText("Nom") as HTMLInputElement).value).toBe("Sport");
  });
});

describe("abonnement à un agenda par lien", () => {
  it("s'abonne au lien collé, le nom restant facultatif", async () => {
    const api = fakeApi();
    const m = manager(api);
    m.startSubscribe();
    const onClose = vi.fn();
    render(CalendarDialog, { open: true, accounts, manager: m, onClose });
    expect(screen.getByRole("heading", { name: "S'abonner à un agenda" })).toBeTruthy();
    expect(screen.queryByLabelText("Rattaché à")).toBeNull();
    const confirm = screen.getByRole("button", { name: "S'abonner" });
    expect((confirm as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.input(screen.getByLabelText("Lien de l'agenda"), {
      target: { value: "webcal://example.org/feries.ics" },
    });
    await fireEvent.click(screen.getByRole("radio", { name: "Turquoise" }));
    await fireEvent.click(confirm);
    await waitFor(() =>
      expect(api.subscribeCalendar).toHaveBeenCalledWith(
        "webcal://example.org/feries.ics",
        "",
        "#138d90",
      ),
    );
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("un lien refusé est expliqué, le dialogue reste ouvert", async () => {
    const api = fakeApi();
    api.subscribeCalendar.mockRejectedValueOnce(new IpcFailure("calendar_feed_invalid"));
    const m = manager(api);
    m.startSubscribe();
    const onClose = vi.fn();
    render(CalendarDialog, { open: true, accounts, manager: m, onClose });
    await fireEvent.input(screen.getByLabelText("Lien de l'agenda"), {
      target: { value: "https://example.org/page.html" },
    });
    await fireEvent.click(screen.getByRole("button", { name: "S'abonner" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/agenda lisible/);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("se désabonner : l'agenda part, on pourra se réabonner", async () => {
    const api = fakeApi();
    const m = manager(api);
    await m.startDelete(
      cal(4, LOCAL, {
        name: "Fériés",
        subscription: { host: "example.org", last_success: null, failure: null },
      }),
    );
    const onClose = vi.fn();
    render(DeleteCalendarDialog, { open: true, manager: m, onClose });
    const dialog = screen.getByRole("dialog");
    expect(
      within(dialog).getByRole("heading", { name: "Se désabonner de « Fériés » ?" }),
    ).toBeTruthy();
    await fireEvent.click(within(dialog).getByRole("button", { name: "Se désabonner" }));
    await waitFor(() => expect(api.unsubscribeCalendar).toHaveBeenCalledWith(4));
    expect(api.deleteCalendar).not.toHaveBeenCalled();
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });
});

describe("suppression d'un agenda", () => {
  it("dit combien d'événements disparaissent, puis supprime", async () => {
    const api = fakeApi();
    const m = manager(api);
    await m.startDelete(cal(3, LOCAL, { name: "Sport" }));
    const onClose = vi.fn();
    render(DeleteCalendarDialog, { open: true, manager: m, onClose });
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("Ses 3 événements seront supprimés eux aussi.")).toBeTruthy();
    await fireEvent.click(within(dialog).getByRole("button", { name: "Supprimer l'agenda" }));
    await waitFor(() => expect(api.deleteCalendar).toHaveBeenCalledWith(3));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("un agenda vide ou à un seul événement le dit aussi", async () => {
    const api = fakeApi();
    api.calendarEventCount.mockResolvedValueOnce(1);
    const m = manager(api);
    await m.startDelete(cal(3, LOCAL));
    render(DeleteCalendarDialog, { open: true, manager: m, onClose: vi.fn() });
    expect(screen.getByText("Son seul événement sera supprimé lui aussi.")).toBeTruthy();
  });

  it("un échec de la suppression est dit, la confirmation reste ouverte", async () => {
    const api = fakeApi();
    api.calendarEventCount.mockResolvedValueOnce(0);
    api.deleteCalendar.mockRejectedValueOnce(new IpcFailure("storage"));
    const m = manager(api);
    await m.startDelete(cal(3, LOCAL, { name: "Sport" }));
    const onClose = vi.fn();
    render(DeleteCalendarDialog, { open: true, manager: m, onClose });
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("Cet agenda ne contient aucun événement.")).toBeTruthy();
    expect(within(dialog).queryByRole("alert")).toBeNull();
    await fireEvent.click(within(dialog).getByRole("button", { name: "Supprimer l'agenda" }));
    expect((await within(dialog).findByRole("alert")).textContent?.trim()).not.toBe("");
    expect(onClose).not.toHaveBeenCalled();
  });
});

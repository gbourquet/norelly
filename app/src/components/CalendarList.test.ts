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
  } satisfies CalendarManageApi;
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
  ];

  function show(api = fakeApi()) {
    const registry = new CommandRegistry<unknown>();
    const created = vi.fn();
    registry.register({
      id: "calendar.new",
      title: "Nouvel agenda",
      group: "Agenda",
      run: created,
    });
    const onEdit = vi.fn();
    const onDelete = vi.fn();
    // `context` est aussi une option de `render` : propriétés sous `props`.
    render(CalendarList, {
      props: {
        calendars,
        accounts,
        manager: manager(api),
        registry,
        context: null,
        onEdit,
        onDelete,
      },
    });
    return { api, created, onEdit, onDelete };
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

  it("chaque agenda a son menu « ⋯ »", () => {
    show();
    for (const name of ["Sur cet ordinateur", "Agenda", "Sport"]) {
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
});

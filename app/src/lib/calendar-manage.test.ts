import { describe, expect, it, vi } from "vitest";
import type {
  AccountDto,
  CalendarDto,
  CalendarExportOutcomeDto,
  CalendarOwnerDto,
} from "./ipc/api";
import { IpcFailure } from "./errors";
import {
  CALENDAR_COLORS,
  CalendarManager,
  groupCalendars,
  type CalendarManageApi,
} from "./calendar-manage.svelte";

const LOCAL: CalendarOwnerDto = { kind: "this_computer" };
const account = (id: number): CalendarOwnerDto => ({ kind: "account", account: id });

const cal = (
  id: number,
  owner: CalendarOwnerDto,
  extra: Partial<CalendarDto> = {},
): CalendarDto => ({
  id,
  name: `Agenda ${id}`,
  color: { background: "#3366cc", text: "#ffffff" },
  visible: true,
  primary: false,
  owner,
  ...extra,
});

const accounts = [
  { id: 7, address: "alice@example.com" },
  { id: 3, address: "bob@example.com" },
] as AccountDto[];

function fakeApi() {
  return {
    createCalendar: vi.fn(async (owner: CalendarOwnerDto, name: string, color: string) =>
      cal(9, owner, { name, color: { background: color, text: "#ffffff" } }),
    ),
    /* eslint-disable @typescript-eslint/no-unused-vars */
    renameCalendar: vi.fn(async (id: number, name: string) => undefined),
    setCalendarColor: vi.fn(async (id: number, color: string) => undefined),
    setCalendarVisible: vi.fn(async (id: number, visible: boolean) => undefined),
    calendarEventCount: vi.fn(async (id: number) => 4),
    deleteCalendar: vi.fn(async (id: number) => 4),
    exportCalendar: vi.fn(
      async (
        id: number,
        title: string,
        filter: string,
      ): Promise<CalendarExportOutcomeDto | null> => ({
        events: 12,
        file_name: "Agenda 4.ics",
      }),
    ),
    /* eslint-enable @typescript-eslint/no-unused-vars */
  } satisfies CalendarManageApi;
}

function setup() {
  const api = fakeApi();
  const view = {
    loadCalendars: vi.fn(async () => undefined),
    load: vi.fn(async () => undefined),
  };
  return { api, view, manager: new CalendarManager(api, view) };
}

describe("groupes de la liste des agendas", () => {
  it("cet ordinateur d'abord, puis chaque compte dans l'ordre des comptes", () => {
    const calendars = [
      cal(1, LOCAL, { primary: true }),
      cal(2, account(3), { primary: true }),
      cal(3, account(7), { primary: true }),
      cal(4, account(7)),
      cal(5, LOCAL),
    ];
    const groups = groupCalendars(calendars, accounts);
    expect(groups.map((g) => [g.title, g.calendars.map((c) => c.id)])).toEqual([
      [null, [1, 5]],
      ["alice@example.com", [3, 4]],
      ["bob@example.com", [2]],
    ]);
    expect(groups[0]?.owner).toEqual(LOCAL);
  });

  it("omet un compte sans agenda et garde un agenda de compte inconnu", () => {
    const groups = groupCalendars([cal(1, LOCAL), cal(2, account(42))], accounts);
    expect(groups.map((g) => [g.title, g.calendars.map((c) => c.id)])).toEqual([
      [null, [1]],
      ["", [2]],
    ]);
  });
});

describe("gestion des agendas", () => {
  it("crée un agenda pour le propriétaire choisi puis relit la liste", async () => {
    const { api, view, manager } = setup();
    manager.startCreate(account(7));
    expect(manager.form?.mode).toBe("new");
    expect(manager.form?.color).toBe(CALENDAR_COLORS[0]?.hex);
    expect(manager.form?.canSubmit).toBe(false);
    if (manager.form === null) throw new Error("formulaire");
    manager.form.name = "  Travail ";
    manager.form.color = "#2e8540";
    expect(manager.form.canSubmit).toBe(true);
    expect(await manager.save()).toBe(true);
    expect(api.createCalendar).toHaveBeenCalledWith(account(7), "Travail", "#2e8540");
    expect(view.loadCalendars).toHaveBeenCalled();
    expect(manager.form).toBeNull();
  });

  it("propose cet ordinateur par défaut", () => {
    const { manager } = setup();
    manager.startCreate();
    expect(manager.form?.owner).toEqual(LOCAL);
  });

  it("garde le formulaire et affiche le refus de Rust", async () => {
    const { api, manager } = setup();
    api.createCalendar.mockRejectedValueOnce(new IpcFailure("calendar_exists", "calendar_name"));
    manager.startCreate();
    if (manager.form === null) throw new Error("formulaire");
    manager.form.name = "Travail";
    expect(await manager.save()).toBe(false);
    expect(manager.form?.error).toMatch(/déjà/);
    expect(manager.form?.busy).toBe(false);
  });

  it("modifie nom et couleur, sans appel pour ce qui n'a pas changé", async () => {
    const { api, view, manager } = setup();
    const target = cal(4, LOCAL, { name: "Sport" });
    manager.startEdit(target);
    expect(manager.form?.mode).toBe("edit");
    expect(manager.form?.name).toBe("Sport");
    if (manager.form === null) throw new Error("formulaire");
    manager.form.color = "#c0392b";
    expect(await manager.save()).toBe(true);
    expect(api.renameCalendar).not.toHaveBeenCalled();
    expect(api.setCalendarColor).toHaveBeenCalledWith(4, "#c0392b");
    expect(view.loadCalendars).toHaveBeenCalled();
    // La couleur des événements affichés change : la période est relue.
    expect(view.load).toHaveBeenCalled();

    manager.startEdit(target);
    if (manager.form === null) throw new Error("formulaire");
    manager.form.name = "Course";
    expect(await manager.save()).toBe(true);
    expect(api.renameCalendar).toHaveBeenCalledWith(4, "Course");
  });

  it("masque ou affiche un agenda, puis relit la liste et la période", async () => {
    const { api, view, manager } = setup();
    await manager.toggle(cal(4, LOCAL, { visible: true }));
    expect(api.setCalendarVisible).toHaveBeenCalledWith(4, false);
    expect(view.loadCalendars).toHaveBeenCalled();
    expect(view.load).toHaveBeenCalled();
    await manager.toggle(cal(4, LOCAL, { visible: false }));
    expect(api.setCalendarVisible).toHaveBeenLastCalledWith(4, true);
  });

  it("signale un échec de l'affichage", async () => {
    const { api, manager } = setup();
    api.setCalendarVisible.mockRejectedValueOnce(new IpcFailure("not_found", "calendar"));
    await manager.toggle(cal(4, LOCAL));
    expect(manager.error).not.toBeNull();
  });

  it("compte les événements avant de supprimer, puis supprime", async () => {
    const { api, view, manager } = setup();
    const pending = manager.startDelete(cal(4, LOCAL, { name: "Sport" }));
    expect(manager.deletion?.count).toBeNull();
    await pending;
    expect(api.calendarEventCount).toHaveBeenCalledWith(4);
    expect(manager.deletion?.count).toBe(4);
    expect(manager.deletion?.name).toBe("Sport");
    expect(await manager.confirmDelete()).toBe(true);
    expect(api.deleteCalendar).toHaveBeenCalledWith(4);
    expect(view.loadCalendars).toHaveBeenCalled();
    expect(view.load).toHaveBeenCalled();
    expect(manager.deletion).toBeNull();
  });

  it("ne propose pas de supprimer un agenda principal", async () => {
    const { api, manager } = setup();
    await manager.startDelete(cal(1, LOCAL, { primary: true }));
    expect(manager.deletion).toBeNull();
    expect(api.calendarEventCount).not.toHaveBeenCalled();
  });

  it("garde la confirmation et affiche un refus de suppression", async () => {
    const { api, manager } = setup();
    api.deleteCalendar.mockRejectedValueOnce(new IpcFailure("calendar_primary", "calendar"));
    await manager.startDelete(cal(4, LOCAL));
    expect(await manager.confirmDelete()).toBe(false);
    expect(manager.deletion?.error).not.toBeNull();
    expect(manager.deletion?.busy).toBe(false);
  });

  it("exporte un agenda et dit où il est enregistré", async () => {
    const { api, manager } = setup();
    manager.error = "ancien échec";
    await manager.exportCalendar(cal(4, LOCAL));
    expect(api.exportCalendar).toHaveBeenCalledTimes(1);
    const [id, title, filter] = api.exportCalendar.mock.calls[0] ?? [];
    expect(id).toBe(4);
    expect(title).toContain("Agenda 4");
    expect(filter).toContain(".ics");
    expect(manager.error).toBeNull();
    expect(manager.notice).toContain("Agenda 4.ics");
    expect(manager.notice).toContain("12");
  });

  it("export annulé : rien à dire ; refusé : l'erreur est affichée", async () => {
    const { api, manager } = setup();
    api.exportCalendar.mockResolvedValueOnce(null);
    await manager.exportCalendar(cal(4, LOCAL));
    expect(manager.notice).toBeNull();
    expect(manager.error).toBeNull();

    api.exportCalendar.mockRejectedValueOnce(new IpcFailure("calendar_export_empty"));
    await manager.exportCalendar(cal(4, LOCAL));
    expect(manager.notice).toBeNull();
    expect(manager.error).not.toBeNull();
  });

  it("palette : couleurs distinctes, chacune nommée", () => {
    const hexes = CALENDAR_COLORS.map((c) => c.hex);
    expect(new Set(hexes).size).toBe(hexes.length);
    expect(hexes.every((h) => /^#[0-9a-f]{6}$/.test(h))).toBe(true);
    expect(CALENDAR_COLORS.every((c) => c.label().length > 0)).toBe(true);
  });
});

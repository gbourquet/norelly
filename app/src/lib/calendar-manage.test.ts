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
  feedFailureText,
  groupCalendars,
  isSubscribed,
  writableCalendars,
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
  read_only: false,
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
    subscribeCalendar: vi.fn(async (url: string, name: string, color: string) =>
      cal(10, LOCAL, {
        name: name || "example.org",
        color: { background: color, text: "#ffffff" },
        subscription: { host: "example.org", last_success: null, failure: null },
      }),
    ),
    refreshCalendarSubscription: vi.fn(async (id: number) => true),
    unsubscribeCalendar: vi.fn(async (id: number) => 3),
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

  const subscribed = (id: number, extra: Partial<CalendarDto> = {}) =>
    cal(id, LOCAL, {
      name: "Fériés",
      read_only: true,
      subscription: { host: "example.org", last_success: "2025-06-02T08:00:00", failure: null },
      ...extra,
    });

  it("s'abonne à un lien : le lien suffit, le nom est facultatif", async () => {
    const { api, view, manager } = setup();
    manager.startSubscribe();
    expect(manager.form?.mode).toBe("subscribe");
    expect(manager.form?.canSubmit).toBe(false);
    if (manager.form === null) throw new Error("formulaire");
    manager.form.url = "  webcal://example.org/feries.ics ";
    expect(manager.form.canSubmit).toBe(true);
    manager.form.color = "#138d90";
    expect(await manager.save()).toBe(true);
    expect(api.subscribeCalendar).toHaveBeenCalledWith(
      "webcal://example.org/feries.ics",
      "",
      "#138d90",
    );
    expect(api.createCalendar).not.toHaveBeenCalled();
    expect(view.loadCalendars).toHaveBeenCalled();
    expect(view.load).toHaveBeenCalled();
    expect(manager.form).toBeNull();
  });

  it("garde le formulaire d'abonnement et affiche le refus de Rust", async () => {
    const { api, manager } = setup();
    api.subscribeCalendar.mockRejectedValueOnce(new IpcFailure("calendar_feed_not_found", null));
    manager.startSubscribe();
    if (manager.form === null) throw new Error("formulaire");
    manager.form.url = "https://example.org/absent.ics";
    expect(await manager.save()).toBe(false);
    expect(manager.form?.error).toMatch(/Aucun agenda/);
  });

  it("rafraîchit un agenda abonné, puis relit la liste et la période", async () => {
    const { api, view, manager } = setup();
    const pending = manager.refresh(subscribed(5));
    expect(manager.refreshing).toBe(5);
    await pending;
    expect(api.refreshCalendarSubscription).toHaveBeenCalledWith(5);
    expect(manager.refreshing).toBeNull();
    expect(view.loadCalendars).toHaveBeenCalled();
    expect(view.load).toHaveBeenCalled();
    // Un agenda ordinaire ne se rafraîchit pas.
    await manager.refresh(cal(4, LOCAL));
    expect(api.refreshCalendarSubscription).toHaveBeenCalledTimes(1);
  });

  it("signale l'échec d'un rafraîchissement", async () => {
    const { api, manager } = setup();
    api.refreshCalendarSubscription.mockRejectedValueOnce(
      new IpcFailure("calendar_feed_unreachable", null),
    );
    await manager.refresh(subscribed(5));
    expect(manager.error).toMatch(/joindre/);
    expect(manager.refreshing).toBeNull();
  });

  it("se désabonne d'un agenda abonné au lieu de le supprimer", async () => {
    const { api, manager } = setup();
    await manager.startDelete(subscribed(5));
    expect(manager.deletion?.unsubscribe).toBe(true);
    expect(await manager.confirmDelete()).toBe(true);
    expect(api.unsubscribeCalendar).toHaveBeenCalledWith(5);
    expect(api.deleteCalendar).not.toHaveBeenCalled();
  });

  it("un agenda en lecture seule ne reçoit pas de nouvel événement", () => {
    // Agenda en ligne sans droit d'écriture : marqué par Rust, comme un
    // abonnement, sans en être un.
    const shared = cal(4, account(7), { read_only: true });
    const calendars = [subscribed(1), cal(2, LOCAL), cal(3, account(7)), shared];
    expect(isSubscribed(subscribed(1))).toBe(true);
    expect(isSubscribed(cal(2, LOCAL))).toBe(false);
    expect(isSubscribed(shared)).toBe(false);
    expect(writableCalendars(calendars).map((c) => c.id)).toEqual([2, 3]);
  });

  it("explique chaque cause d'échec d'un abonnement", () => {
    for (const failure of [
      "unreachable",
      "timeout",
      "certificate",
      "not_found",
      "unauthorized",
      "server",
      "too_large",
      "redirect",
      "not_icalendar",
      "too_many_events",
      "link_unavailable",
    ] as const) {
      expect(feedFailureText(failure).length).toBeGreaterThan(0);
    }
    expect(feedFailureText("unauthorized")).toMatch(/refuse/);
    expect(feedFailureText("link_unavailable")).toMatch(/trousseau/);
  });
});

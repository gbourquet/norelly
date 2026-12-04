// Vue Agenda dans l'application : bascule Courrier / Agenda, commandes
// de navigation actives dans l'agenda seulement, agendas principaux créés
// avec des noms dans la langue de l'interface (ADR-011).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ConversationDto } from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const periods = vi.hoisted(() => ({ calls: [] as unknown[][] }));
const plannings = vi.hoisted(() => ({ calls: [] as unknown[][] }));
const ensured = vi.hoisted(() => ({ names: [] as unknown[], created: 0 }));
const picked = vi.hoisted(() => ({ args: [] as unknown[], result: null as unknown }));

vi.mock("./ipc/api", () => ({
  IpcFailure: class extends Error {},
  api: {
    listConversations: vi.fn(async () => ({ items: [], next: null })),
    listContacts: vi.fn(async () => ({ items: [], next: null })),
    listCalendars: vi.fn(async () => []),
    ensurePrimaryCalendars: vi.fn(async (names: unknown) => {
      ensured.names.push(names);
      return ensured.created;
    }),
    readCalendarPeriod: vi.fn(async (...args: unknown[]) => {
      periods.calls.push(args);
      return { occurrences: [], failed: [] };
    }),
    previewCalendarImport: vi.fn(async (...args: unknown[]) => {
      picked.args = args;
      if (picked.result instanceof Error) throw picked.result;
      return picked.result;
    }),
    previewCalendarAttachmentImport: vi.fn(async (...args: unknown[]) => {
      picked.args = args;
      if (picked.result instanceof Error) throw picked.result;
      return picked.result;
    }),
    discardCalendarImport: vi.fn(async () => undefined),
    ensureDefaultTaskList: vi.fn(async () => false),
    readCalendarPlanning: vi.fn(async (...args: unknown[]) => {
      plannings.calls.push(args);
      return { occurrences: [], failed: [], next: null };
    }),
  },
}));

const {
  app,
  calendar,
  calendarImport,
  calendarManager,
  calendarSearch,
  eventEditor,
  mail,
  registerAppCommands,
  registry,
  search,
} = await import("./app.svelte");

const conversation: ConversationDto = {
  id: 1,
  account: 1,
  mailbox: 1,
  date: 0,
  subject: "Bonjour",
  senders: [],
  messages: 1,
  unread: 0,
  flagged: false,
  has_attachments: false,
  labels: [],
};

function enabled(id: string): boolean {
  const command = registry.get(id);
  if (command === undefined) throw new Error(`commande ${id} absente`);
  return registry.isEnabled(command, app.context());
}

const run = (id: string) => registry.execute(id, app.context());

describe("vue Agenda", () => {
  let off: () => void = () => undefined;

  beforeEach(() => {
    off = registerAppCommands();
    mail.conversations = [conversation];
    mail.selectedIndex = 0;
    periods.calls = [];
    plannings.calls = [];
  });

  afterEach(() => {
    off();
    app.showMail();
    mail.conversations = [];
    setLocale("fr", { reload: false });
  });

  it("« Nouvel agenda » ouvre l'agenda et le dialogue de création", async () => {
    expect(await run("calendar.new")).toBe(true);
    expect(app.view).toBe("calendar");
    expect(app.dialog).toBe("calendar-edit");
    expect(calendarManager.form?.mode).toBe("new");
    app.close();
    expect(app.dialog).toBeNull();
    expect(calendarManager.form).toBeNull();
  });

  it("« Importer un agenda » : sélecteur aux libellés traduits, aperçu dans sa fenêtre", async () => {
    picked.result = null;
    expect(await run("calendar.import")).toBe(true);
    expect(app.view).toBe("calendar");
    expect(app.dialog).toBeNull();
    expect(picked.args).toEqual(["Choisir l'agenda à importer", "Agendas (iCalendar, vCalendar)"]);

    picked.result = {
      token: 3,
      file_name: "Personnel.ics",
      events: 1,
      invalid: 0,
      new_calendar: { added: 1, updated: 0, ignored: 0 },
      calendars: [],
    };
    await run("calendar.import");
    expect(app.dialog).toBe("calendar-import");
    expect(calendarImport.preview?.file_name).toBe("Personnel.ics");
    app.close();
    expect(calendarImport.preview).toBeNull();

    // Fichier refusé : message, pas de fenêtre.
    const { IpcFailure } = await import("./errors");
    picked.result = new IpcFailure("calendar_import_unknown_format");
    await run("calendar.import");
    expect(app.dialog).toBeNull();
    expect(mail.notice?.text).toContain("pas un agenda lisible");
  });

  it("« Ajouter à l'agenda » d'une pièce jointe : aperçu dans la fenêtre d'import, courrier gardé", async () => {
    picked.result = {
      token: 4,
      file_name: "billet.ics",
      events: 1,
      invalid: 0,
      new_calendar: { added: 1, updated: 0, ignored: 0 },
      calendars: [],
    };
    await app.addAttachmentToCalendar(12, "2");
    expect(picked.args).toEqual([12, "2"]);
    expect(app.view).toBe("mail");
    expect(app.dialog).toBe("calendar-import");
    expect(calendarImport.preview?.file_name).toBe("billet.ics");
    app.close();

    // Rien à ajouter : message, pas de fenêtre.
    picked.result = null;
    await app.addAttachmentToCalendar(12, "2");
    expect(app.dialog).toBeNull();
    expect(mail.notice?.text).toBe("Ce fichier ne contient aucun événement à ajouter.");

    // Refus : message traduit, pas de fenêtre.
    const { IpcFailure } = await import("./errors");
    picked.result = new IpcFailure("calendar_import_too_many_events");
    await app.addAttachmentToCalendar(12, "2");
    expect(app.dialog).toBeNull();
    expect(mail.notice?.text).not.toBe("Ce fichier ne contient aucun événement à ajouter.");
  });

  it("« Ouvrir l'agenda » affiche la semaine en cours et masque le courrier", async () => {
    expect(enabled("action.archive")).toBe(true);
    expect(await run("calendar.open")).toBe(true);
    expect(app.view).toBe("calendar");
    expect(calendar.view).toBe("week");
    expect(calendar.showsToday).toBe(true);
    expect(periods.calls).toHaveLength(1);
    for (const id of ["action.archive", "conversation.next", "conversation.open"])
      expect(enabled(id), id).toBe(false);
    expect(app.context().calendarView).toBe(true);
  });

  it("navigation active dans l'agenda seulement", async () => {
    for (const id of ["calendar.today", "calendar.next", "calendar.previous"])
      expect(enabled(id), id).toBe(false);
    await run("calendar.open");
    for (const id of ["calendar.today", "calendar.next", "calendar.previous"])
      expect(enabled(id), id).toBe(true);
    const first = calendar.days[0];
    await run("calendar.next");
    expect(calendar.days[0]).not.toBe(first);
    await run("calendar.today");
    expect(calendar.days[0]).toBe(first);
  });

  it("vue jour et vue semaine ouvrent l'agenda", async () => {
    expect(await run("calendar.day")).toBe(true);
    expect(app.view).toBe("calendar");
    expect(calendar.view).toBe("day");
    expect(calendar.days).toHaveLength(1);
    await run("calendar.week");
    expect(calendar.days).toHaveLength(7);
  });

  it("vue mois et planning ouvrent l'agenda ; la vue choisie est retenue", async () => {
    expect(await run("calendar.month")).toBe(true);
    expect(app.view).toBe("calendar");
    expect(calendar.view).toBe("month");
    expect(calendar.days).toHaveLength(42);
    expect(localStorage.getItem("norelly.calendar.view")).toBe("month");
    app.showMail();
    expect(await run("calendar.agenda")).toBe(true);
    expect(calendar.view).toBe("agenda");
    expect(plannings.calls).toHaveLength(1);
    await run("calendar.week");
  });

  it("raccourcis 3 et 4 : mois et planning", () => {
    expect(registry.get("calendar.month")?.shortcut).toBe("3");
    expect(registry.get("calendar.agenda")?.shortcut).toBe("4");
  });

  it("« Nouvel événement » ouvre l'agenda et le dialogue, toujours disponible", async () => {
    const command = registry.get("calendar.new-event");
    expect(command?.shortcut).toBe("Shift+C");
    expect(enabled("calendar.new-event")).toBe(true);
    expect(await run("calendar.new-event")).toBe(true);
    expect(app.view).toBe("calendar");
    expect(eventEditor.mode).toBe("edit");
    expect(eventEditor.editing).toBeNull();
    expect(eventEditor.form.startDate).toBe(calendar.today);
    eventEditor.close();
  });

  it("l'agenda proposé est le premier agenda affiché", async () => {
    await run("calendar.open");
    calendar.calendars = [
      {
        id: 4,
        name: "Masqué",
        color: { background: "#000000", text: "#ffffff" },
        visible: false,
        primary: true,
        owner: { kind: "this_computer" },
        read_only: false,
      },
      {
        id: 7,
        name: "Agenda",
        color: { background: "#000000", text: "#ffffff" },
        visible: true,
        primary: true,
        owner: { kind: "account", account: 1 },
        read_only: false,
      },
    ];
    await run("calendar.new-event");
    expect(eventEditor.form.calendar).toBe(7);
    eventEditor.close();
    calendar.calendars = [];
  });

  it("« / » cherche dans l'agenda quand il est affiché, dans le courrier sinon", async () => {
    const command = registry.get("search.open");
    expect(command?.shortcut).toBe("/");
    expect(command?.title).toBe("Rechercher");
    await run("calendar.open");
    const focus = calendarSearch.focusRequest;
    expect(await run("search.open")).toBe(true);
    expect(app.view).toBe("calendar");
    expect(calendarSearch.focusRequest).toBe(focus + 1);
    expect(search.active).toBe(false);
    app.showMail();
    expect(await run("search.open")).toBe(true);
    expect(search.active).toBe(true);
    expect(calendarSearch.focusRequest).toBe(focus + 1);
    search.close();
  });

  it("« Ouvrir le courrier » revient au courrier", async () => {
    await run("calendar.open");
    expect(await run("mail.open")).toBe(true);
    expect(app.view).toBe("mail");
    expect(enabled("action.archive")).toBe(true);
  });

  it("« Courrier » depuis les contacts revient au courrier", async () => {
    await app.showContacts();
    expect(app.view).toBe("contacts");
    expect(await run("mail.open")).toBe(true);
    expect(app.view).toBe("mail");
  });

  it("les agendas principaux sont nommés dans la langue de l'interface", async () => {
    ensured.names = [];
    setLocale("fr", { reload: false });
    await app.ensurePrimaryCalendars();
    setLocale("en", { reload: false });
    await app.ensurePrimaryCalendars();
    expect(ensured.names).toEqual([
      { this_computer: "Sur cet ordinateur", account: "Agenda" },
      { this_computer: "On this computer", account: "Calendar" },
    ]);
  });
});

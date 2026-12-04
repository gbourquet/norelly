// Vue principale de l'agenda (jour, semaine) : barre de navigation et
// choix de la vue, recherche, bouton « Rappels », en-têtes des jours,
// bandeau « Journée entière », événements à la couleur de leur agenda et
// côte à côte quand ils se chevauchent, ligne de l'heure actuelle,
// créneaux cliquables, ouverture d'un événement, câblage du glisser, états
// d'erreur, et aiguillage vers le mois, le planning ou les résultats de
// recherche. La logique du glisser est testée par `event-drag.test.ts`.
import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { tick } from "svelte";
import CalendarView from "./CalendarView.svelte";
import { CalendarState, type CalendarApi } from "../lib/calendar.svelte";
import { CalendarSearchState, type CalendarSearchApi } from "../lib/calendar-search.svelte";
import { CommandRegistry } from "../lib/commands/registry";
import type { EventDrag } from "../lib/event-drag.svelte";
import type { CalendarDto, CalendarOccurrence } from "../lib/ipc/api";

/** Heure du système : mardi 1er décembre 2026, 10 h 30 au départ. */
let now = new Date(2026, 11, 1, 10, 30);
const clock = () => now;

const calendarDto = (id: number, background: string): CalendarDto => ({
  id,
  name: `Agenda ${id}`,
  color: { background, text: "#ffffff" },
  visible: true,
  primary: id === 1,
  owner: { kind: "this_computer" },
  read_only: false,
});

const occurrence = (
  title: string,
  start: string,
  end: string,
  extra: Partial<CalendarOccurrence> = {},
): CalendarOccurrence => ({
  calendar: 1,
  uid: title,
  recurrence_id: null,
  title,
  location: "",
  start,
  end,
  all_day: false,
  truncated: false,
  pending: false,
  ...extra,
});

function fakeApi() {
  return {
    listCalendars: vi.fn(async () => []),
    ensurePrimaryCalendars: vi.fn(async () => 0),
    readCalendarPeriod: vi.fn(async () => ({ occurrences: [], failed: [] })),
    readCalendarPlanning: vi.fn(async () => ({ occurrences: [], failed: [], next: null })),
    searchCalendarEvents: vi.fn(async () => ({
      occurrences: [occurrence("Dentiste", "2026-12-15T09:00:00", "2026-12-15T09:30:00")],
      failed: [],
      next: null,
    })),
  } satisfies CalendarApi & CalendarSearchApi;
}

/** Commandes de la barre, chacune espionnée. */
const COMMANDS = [
  ["calendar.today", "Revenir à aujourd'hui", "T"],
  ["calendar.previous", "Période précédente", "K"],
  ["calendar.next", "Période suivante", "J"],
  ["calendar.day", "Afficher un jour", "1"],
  ["calendar.week", "Afficher la semaine", "2"],
  ["calendar.month", "Afficher le mois", "3"],
  ["calendar.agenda", "Afficher le planning", "4"],
  ["search.open", "Rechercher", "/"],
  ["calendar.reminders", "Rappels", undefined],
] as const;

/** Faux glisser : espions et état fixé avant le rendu. */
function fakeDrag(state: Partial<EventDrag> = {}) {
  return {
    occurrence: null,
    mode: "move",
    preview: null,
    saving: false,
    error: null,
    readOnly: false,
    dragging: false,
    press: vi.fn(),
    move: vi.fn(),
    release: vi.fn(async () => true),
    cancel: vi.fn(),
    suppressClick: vi.fn(() => false),
    ...state,
  } as unknown as EventDrag & {
    press: ReturnType<typeof vi.fn>;
    move: ReturnType<typeof vi.fn>;
    release: ReturnType<typeof vi.fn>;
    cancel: ReturnType<typeof vi.fn>;
    suppressClick: ReturnType<typeof vi.fn>;
  };
}

interface Options {
  view?: CalendarState["view"];
  occurrences?: CalendarOccurrence[];
  reminderCount?: number;
  drag?: EventDrag;
  slots?: boolean;
  disabled?: string[];
}

function show(options: Options = {}) {
  const api = fakeApi();
  const calendar = new CalendarState(api, {
    clock,
    zone: () => "Europe/Paris",
    locale: () => "fr",
    storage: { getItem: () => null, setItem: () => undefined },
  });
  calendar.view = options.view ?? "week";
  calendar.calendars = [calendarDto(1, "#3366cc"), calendarDto(2, "#2e8540")];
  calendar.occurrences = options.occurrences ?? [];
  // Le glisser tient l'occurrence de la grille elle-même (même objet).
  const dragged = options.drag as { occurrence: CalendarOccurrence | null } | undefined;
  if (dragged?.occurrence) {
    const uid = dragged.occurrence.uid;
    dragged.occurrence = calendar.occurrences.find((o) => o.uid === uid) ?? null;
  }
  const search = new CalendarSearchState(api, () => "Europe/Paris");
  const registry = new CommandRegistry<unknown>();
  const runs = new Map<string, ReturnType<typeof vi.fn>>();
  for (const [id, title, shortcut] of COMMANDS) {
    const run = vi.fn();
    runs.set(id, run);
    registry.register({
      id,
      title,
      group: "Agenda",
      shortcut,
      when: () => !(options.disabled ?? []).includes(id),
      run,
    });
  }
  const onSlot = vi.fn();
  const onAllDaySlot = vi.fn();
  const onOpen = vi.fn();
  const slots = options.slots ?? true;
  render(CalendarView, {
    props: {
      calendar,
      search,
      registry,
      context: null,
      onSlot: slots ? onSlot : undefined,
      onAllDaySlot: slots ? onAllDaySlot : undefined,
      onOpen,
      reminderCount: options.reminderCount ?? 0,
      drag: options.drag,
    },
  });
  return { api, calendar, search, runs, onSlot, onAllDaySlot, onOpen };
}

const toolbar = () => screen.getByRole("toolbar", { name: "Navigation dans l'agenda" });
const column = (day: string) => screen.getByRole("list", { name: `Événements du ${day}` });
const band = () => screen.getByRole("list", { name: "Événements sur la journée entière" });
const eventButton = (label: string) =>
  screen.getByRole("button", { name: `Ouvrir l'événement : ${label}` });
const rect = (left: number, right: number, top: number, height: number) =>
  ({
    left,
    right,
    top,
    height,
    bottom: top + height,
    width: right - left,
    x: left,
    y: top,
  }) as DOMRect;

/** Colonnes de la semaine : 100 px de large chacune, 1 px par minute. */
function placeColumns(): void {
  screen.getAllByRole("list", { name: /^Événements du / }).forEach((el, i) => {
    el.getBoundingClientRect = () => rect(i * 100, (i + 1) * 100, 0, 1440);
  });
  band().getBoundingClientRect = () => rect(0, 700, 0, 20);
}

afterEach(() => {
  now = new Date(2026, 11, 1, 10, 30);
  vi.useRealTimers();
});

describe("barre de l'agenda", () => {
  it("Aujourd'hui, précédent et suivant lancent leur commande, avec leur raccourci", async () => {
    const { runs } = show();
    const bar = toolbar();
    const today = within(bar).getByRole("button", { name: "Aujourd'hui" });
    expect(today.getAttribute("title")).toBe("Aujourd'hui — T");
    await fireEvent.click(today);
    expect(runs.get("calendar.today")).toHaveBeenCalled();
    await fireEvent.click(within(bar).getByRole("button", { name: "Semaine précédente" }));
    expect(runs.get("calendar.previous")).toHaveBeenCalled();
    await fireEvent.click(within(bar).getByRole("button", { name: "Semaine suivante" }));
    expect(runs.get("calendar.next")).toHaveBeenCalled();
  });

  it("une commande indisponible grise son bouton", () => {
    show({ disabled: ["calendar.next"] });
    expect(screen.getByRole("button", { name: "Semaine suivante" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Semaine précédente" })).toBeEnabled();
  });

  it("le titre donne la période ; en vue jour, précédent et suivant changent de jour", () => {
    show({ view: "day" });
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("mardi 1er décembre 2026");
    expect(screen.getByRole("button", { name: "Jour précédent" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Jour suivant" })).toBeTruthy();
  });

  it("le titre de la semaine couvre ses sept jours", () => {
    show();
    const title = screen.getByRole("heading", { level: 1 }).textContent ?? "";
    expect(title).toMatch(/30/);
    expect(title).toMatch(/6 déc/);
    expect(title).toMatch(/2026/);
  });

  it("le bouton de la vue affichée est pressé ; chaque vue lance sa commande", async () => {
    const { runs } = show();
    const views = screen.getByRole("group", { name: "Affichage de l'agenda" });
    const week = within(views).getByRole("button", { name: "Semaine" });
    expect(week.getAttribute("aria-pressed")).toBe("true");
    for (const [name, id] of [
      ["Jour", "calendar.day"],
      ["Mois", "calendar.month"],
      ["Planning", "calendar.agenda"],
    ] as const) {
      const button = within(views).getByRole("button", { name });
      expect(button.getAttribute("aria-pressed")).toBe("false");
      await fireEvent.click(button);
      expect(runs.get(id)).toHaveBeenCalled();
    }
  });

  it("« Rappels » lance sa commande et affiche le nombre de rappels en attente", async () => {
    const { runs } = show({ reminderCount: 3 });
    const reminders = screen.getByRole("button", { name: "Rappels (3)" });
    await fireEvent.click(reminders);
    expect(runs.get("calendar.reminders")).toHaveBeenCalled();
  });

  it("sans rappel en attente, le bouton dit seulement « Rappels »", () => {
    show();
    expect(screen.getByRole("button", { name: "Rappels" })).toBeTruthy();
  });
});

describe("recherche dans l'agenda", () => {
  const field = () => screen.getByRole("searchbox", { name: "Rechercher dans l'agenda" });

  it("le champ est libellé, avec son raccourci dans l'infobulle", () => {
    show();
    const input = field();
    expect(input.getAttribute("placeholder")).toBe("Rechercher un événement");
    expect(input.getAttribute("title")).toBe("Rechercher dans l'agenda — /");
  });

  it("Entrée affiche les résultats à la place de la grille ; un résultat ouvre son jour", async () => {
    const { api, calendar } = show();
    await fireEvent.input(field(), { target: { value: "dent" } });
    await fireEvent.keyDown(field(), { key: "Enter" });
    const results = await screen.findByRole("region", { name: "Événements trouvés" });
    expect(api.searchCalendarEvents).toHaveBeenCalledWith("dent", "Europe/Paris", null, 30);
    expect(screen.queryByRole("list", { name: /^Événements du / })).toBeNull();
    const result = await within(results).findByRole("button", { name: /^Dentiste/ });
    await fireEvent.click(result);
    expect(calendar.view).toBe("day");
    expect(calendar.anchor).toBe("2026-12-15");
    expect(screen.queryByRole("region", { name: "Événements trouvés" })).toBeNull();
    expect((field() as HTMLInputElement).value).toBe("");
  });

  it("Flèche bas passe au premier résultat", async () => {
    show();
    await fireEvent.input(field(), { target: { value: "dent" } });
    await fireEvent.keyDown(field(), { key: "Enter" });
    const result = await screen.findByRole("button", { name: /^Dentiste/ });
    await fireEvent.keyDown(field(), { key: "ArrowDown" });
    expect(document.activeElement).toBe(result);
  });

  it("le bouton « Fermer la recherche » referme et rend le focus au champ", async () => {
    const { search } = show();
    expect(screen.queryByRole("button", { name: "Fermer la recherche" })).toBeNull();
    await fireEvent.input(field(), { target: { value: "dent" } });
    await fireEvent.keyDown(field(), { key: "Enter" });
    await screen.findByRole("region", { name: "Événements trouvés" });
    await fireEvent.click(screen.getByRole("button", { name: "Fermer la recherche" }));
    expect(search.active).toBe(false);
    expect(document.activeElement).toBe(field());
    expect(screen.getAllByRole("list", { name: /^Événements du / })).toHaveLength(7);
  });

  it("Échap referme la recherche", async () => {
    const { search } = show();
    await fireEvent.input(field(), { target: { value: "dent" } });
    await fireEvent.keyDown(field(), { key: "Enter" });
    await screen.findByRole("region", { name: "Événements trouvés" });
    await fireEvent.keyDown(field(), { key: "Escape" });
    expect(search.active).toBe(false);
    expect(search.query).toBe("");
  });

  it("une saisie en cours de composition n'est pas validée", async () => {
    const { api } = show();
    await fireEvent.input(field(), { target: { value: "dent" } });
    await fireEvent.keyDown(field(), { key: "Enter", isComposing: true });
    expect(api.searchCalendarEvents).not.toHaveBeenCalled();
  });

  it("une demande de focus (« / ») place le curseur dans le champ", async () => {
    const { search } = show();
    search.open();
    await tick();
    expect(document.activeElement).toBe(field());
  });
});

describe("grille des jours et des heures", () => {
  it("la semaine a sept colonnes ; aujourd'hui est marqué", () => {
    show();
    expect(screen.getAllByRole("list", { name: /^Événements du / })).toHaveLength(7);
    const current = document.querySelector('[aria-current="date"]');
    expect(current?.textContent).toBe("1");
    expect(current?.closest(".day-head")?.textContent).toMatch(/mar\./);
  });

  it("la vue jour n'a qu'une colonne", () => {
    show({ view: "day" });
    expect(screen.getAllByRole("list", { name: /^Événements du / })).toHaveLength(1);
    expect(column("mardi 1er décembre")).toBeTruthy();
  });

  it("un événement montre titre, horaire et lieu, à la couleur de son agenda", () => {
    show({
      occurrences: [
        occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:30:00", {
          calendar: 2,
          location: "Salle A",
        }),
      ],
    });
    const button = within(column("mardi 1er décembre")).getByRole("button", {
      name: "Ouvrir l'événement : Réunion, 14:00 – 15:30, Salle A",
    });
    expect(button.textContent).toContain("Salle A");
    const item = button.closest("li") as HTMLElement;
    expect(item.style.background).toBe("rgb(46, 133, 64)");
    // 14 h sur 24 h, 1 h 30 de haut.
    expect(item.style.top).toBe(`${(14 * 60 * 100) / 1440}%`);
    expect(item.style.height).toBe(`${(90 * 100) / 1440}%`);
  });

  it("un événement d'un agenda inconnu prend la couleur d'accent ; sans titre, il le dit", () => {
    show({
      occurrences: [
        occurrence("  ", "2026-12-02T09:00:00", "2026-12-02T10:00:00", { calendar: 9 }),
      ],
    });
    const button = eventButton("(Sans titre), 9:00 – 10:00");
    expect((button.closest("li") as HTMLElement).style.background).toBe("var(--color-accent)");
  });

  it("deux événements qui se chevauchent sont côte à côte", () => {
    show({
      occurrences: [
        occurrence("A", "2026-12-01T09:00:00", "2026-12-01T11:00:00"),
        occurrence("B", "2026-12-01T10:00:00", "2026-12-01T12:00:00"),
      ],
    });
    const a = eventButton("A, 9:00 – 11:00").closest("li") as HTMLElement;
    const b = eventButton("B, 10:00 – 12:00").closest("li") as HTMLElement;
    expect([a.style.left, a.style.width]).toEqual(["0%", "50%"]);
    expect([b.style.left, b.style.width]).toEqual(["50%", "50%"]);
  });

  it("un événement qui passe minuit est décrit du premier au dernier jour", () => {
    show({
      occurrences: [occurrence("Train de nuit", "2026-12-01T22:00:00", "2026-12-02T06:00:00")],
    });
    const label = "Train de nuit, du 1er décembre 22:00 au 2 décembre 6:00";
    // Un morceau dans chaque colonne.
    expect(
      within(column("mardi 1er décembre")).getByRole("button", {
        name: `Ouvrir l'événement : ${label}`,
      }),
    ).toBeTruthy();
    expect(
      within(column("mercredi 2 décembre")).getByRole("button", {
        name: `Ouvrir l'événement : ${label}`,
      }),
    ).toBeTruthy();
  });

  it("un clic sur un événement l'ouvre", async () => {
    const o = occurrence("Réunion", "2026-12-01T14:00:00", "2026-12-01T15:00:00");
    const { onOpen } = show({ occurrences: [o] });
    await fireEvent.click(eventButton("Réunion, 14:00 – 15:00"));
    expect(onOpen).toHaveBeenCalledWith(o);
  });

  it("la ligne de l'heure actuelle est dans la colonne d'aujourd'hui, et suit l'horloge", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    show();
    const line = within(column("mardi 1er décembre")).getByRole("listitem", {
      name: "Maintenant : 10:30",
    });
    expect(line.style.top).toBe(`${(630 * 100) / 1440}%`);
    expect(
      within(column("mercredi 2 décembre")).queryByRole("listitem", { name: /^Maintenant/ }),
    ).toBeNull();
    now = new Date(2026, 11, 1, 11, 15);
    vi.advanceTimersByTime(30_000);
    await tick();
    expect(screen.getByRole("listitem", { name: "Maintenant : 11:15" })).toBeTruthy();
  });

  it("un autre jour que celui d'aujourd'hui n'a pas de ligne de l'heure actuelle", async () => {
    const { calendar } = show({ view: "day" });
    expect(screen.getByRole("listitem", { name: /^Maintenant/ })).toBeTruthy();
    calendar.anchor = "2026-12-02";
    await tick();
    expect(column("mercredi 2 décembre")).toBeTruthy();
    expect(screen.queryByRole("listitem", { name: /^Maintenant/ })).toBeNull();
  });
});

describe("bandeau « Journée entière »", () => {
  it("une journée entière y est une barre, libellée comme telle", async () => {
    const o = occurrence("Congés", "2026-12-02T00:00:00", "2026-12-03T00:00:00", { all_day: true });
    const { onOpen } = show({ occurrences: [o] });
    const button = within(band()).getByRole("button", {
      name: "Ouvrir l'événement : Congés, Journée entière",
    });
    const bar = button.closest("li") as HTMLElement;
    // Mercredi : troisième colonne de la semaine.
    expect(bar.style.gridColumn).toBe("3 / 4");
    await fireEvent.click(button);
    expect(onOpen).toHaveBeenCalledWith(o);
    expect(
      within(column("mercredi 2 décembre")).queryByRole("button", { name: /Congés/ }),
    ).toBeNull();
  });

  it("une barre de plusieurs jours donne ses dates et son lieu", () => {
    show({
      occurrences: [
        occurrence("Salon", "2026-12-01T00:00:00", "2026-12-04T00:00:00", {
          all_day: true,
          location: "Lyon",
          calendar: 2,
        }),
      ],
    });
    const button = within(band()).getByRole("button", {
      name: "Ouvrir l'événement : Salon, du 1er décembre au 3 décembre, Lyon",
    });
    const bar = button.closest("li") as HTMLElement;
    expect(bar.style.gridColumn).toBe("2 / 5");
    expect(bar.style.background).toBe("rgb(46, 133, 64)");
  });

  it("un événement horaire de 24 heures ou plus y est aussi, avec ses heures", () => {
    show({ occurrences: [occurrence("Garde", "2026-12-01T08:00:00", "2026-12-02T08:00:00")] });
    expect(
      within(band()).getByRole("button", {
        name: "Ouvrir l'événement : Garde, du 1er décembre au 2 décembre",
      }),
    ).toBeTruthy();
  });

  it("un événement horaire de minuit à minuit garde ses heures, titre et lieu dits une fois", () => {
    show({
      occurrences: [
        occurrence("Veille", "2026-12-01T00:00:00", "2026-12-02T00:00:00", { location: "Poste" }),
      ],
    });
    expect(
      within(band()).getByRole("button", {
        name: "Ouvrir l'événement : Veille, du 1er décembre 0:00 au 2 décembre 0:00, Poste",
      }),
    ).toBeTruthy();
  });
});

describe("créneaux libres", () => {
  it("un clic dans une colonne propose d'y créer un événement à l'heure pointée", async () => {
    const { onSlot } = show();
    const slot = within(column("mardi 1er décembre")).getByRole("button", {
      name: "Créer un événement le mardi 1er décembre à 9:00",
    });
    slot.getBoundingClientRect = () => rect(0, 100, 0, 1440);
    await fireEvent.click(slot, { detail: 1, clientY: 600 });
    expect(onSlot).toHaveBeenCalledWith("2026-12-01", 600);
  });

  it("activé sans pointeur, le créneau propose 9 h", async () => {
    const { onSlot } = show();
    await fireEvent.click(
      screen.getByRole("button", { name: "Créer un événement le mercredi 2 décembre à 9:00" }),
      { detail: 0 },
    );
    expect(onSlot).toHaveBeenCalledWith("2026-12-02", 540);
  });

  it("le survol montre le créneau d'une demi-heure proposé", async () => {
    show();
    const slot = screen.getByRole("button", {
      name: "Créer un événement le mardi 1er décembre à 9:00",
    });
    slot.getBoundingClientRect = () => rect(0, 100, 0, 1440);
    await fireEvent.mouseMove(slot, { clientY: 625 });
    expect(within(column("mardi 1er décembre")).getByText("+ 10:00")).toBeTruthy();
    await fireEvent.mouseLeave(slot);
    expect(screen.queryByText("+ 10:00")).toBeNull();
  });

  it("un clic dans le bandeau propose une journée entière", async () => {
    const { onAllDaySlot } = show();
    await fireEvent.click(
      screen.getByRole("button", { name: "Créer un événement sur la journée du jeudi 3 décembre" }),
    );
    expect(onAllDaySlot).toHaveBeenCalledWith("2026-12-03");
  });

  it("sans création possible, aucun créneau n'est proposé", () => {
    show({ slots: false });
    expect(screen.queryByRole("button", { name: /^Créer un événement/ })).toBeNull();
  });
});

describe("glisser un événement", () => {
  const meeting = occurrence("Réunion", "2026-12-01T10:00:00", "2026-12-01T11:00:00");
  const holiday = occurrence("Congés", "2026-12-02T00:00:00", "2026-12-03T00:00:00", {
    all_day: true,
  });

  it("appuyer, déplacer et relâcher passent au glisser le point de la grille", async () => {
    const drag = fakeDrag();
    show({ occurrences: [meeting], drag });
    placeColumns();
    const button = eventButton("Réunion, 10:00 – 11:00");
    await fireEvent.pointerDown(button, { button: 0, clientX: 150, clientY: 610 });
    expect(drag.press).toHaveBeenCalledWith(meeting, "move", expect.anything(), {
      day: "2026-12-01",
      minutes: 610,
    });
    await fireEvent.pointerMove(window, { clientX: 250, clientY: 700 });
    expect(drag.move).toHaveBeenCalledWith(250, 700, { day: "2026-12-02", minutes: 700 });
    await fireEvent.pointerUp(window);
    expect(drag.release).toHaveBeenCalledTimes(1);
    // Relâché : les mouvements suivants ne concernent plus le glisser.
    await fireEvent.pointerMove(window, { clientX: 300, clientY: 700 });
    await fireEvent.pointerUp(window);
    expect(drag.move).toHaveBeenCalledTimes(1);
    expect(drag.release).toHaveBeenCalledTimes(1);
  });

  it("sans appui sur un événement, bouger la souris ne fait rien", async () => {
    const drag = fakeDrag();
    show({ occurrences: [meeting], drag });
    await fireEvent.pointerMove(window, { clientX: 250, clientY: 700 });
    await fireEvent.pointerUp(window);
    await fireEvent.pointerCancel(window);
    expect(drag.move).not.toHaveBeenCalled();
    expect(drag.release).not.toHaveBeenCalled();
    expect(drag.cancel).not.toHaveBeenCalled();
  });

  it("un autre bouton que le principal ne lance pas de glisser", async () => {
    const drag = fakeDrag();
    show({ occurrences: [meeting], drag });
    await fireEvent.pointerDown(eventButton("Réunion, 10:00 – 11:00"), { button: 2 });
    expect(drag.press).not.toHaveBeenCalled();
  });

  it("la poignée du bord bas redimensionne", async () => {
    const drag = fakeDrag();
    show({ occurrences: [meeting], drag });
    placeColumns();
    const handle = eventButton("Réunion, 10:00 – 11:00")
      .closest("li")
      ?.querySelector(".resize-handle") as HTMLElement;
    expect(handle.getAttribute("title")).toBe("Tirer pour changer l'heure de fin");
    const notPrevented = await fireEvent.pointerDown(handle, {
      button: 0,
      clientX: 150,
      clientY: 660,
    });
    expect(notPrevented).toBe(false);
    expect(drag.press).toHaveBeenCalledWith(meeting, "resize", expect.anything(), {
      day: "2026-12-01",
      minutes: 660,
    });
  });

  it("sans glisser, pas de poignée", () => {
    show({ occurrences: [meeting] });
    expect(document.querySelector(".resize-handle")).toBeNull();
  });

  it("une barre du bandeau se glisse par jour", async () => {
    const drag = fakeDrag();
    show({ occurrences: [holiday], drag });
    placeColumns();
    await fireEvent.pointerDown(eventButton("Congés, Journée entière"), {
      button: 0,
      clientX: 250,
      clientY: 10,
    });
    expect(drag.press).toHaveBeenCalledWith(holiday, "band", expect.anything(), {
      day: "2026-12-02",
      minutes: 0,
    });
  });

  it("un glisser interrompu par le système est annulé", async () => {
    const drag = fakeDrag();
    show({ occurrences: [meeting], drag });
    placeColumns();
    await fireEvent.pointerDown(eventButton("Réunion, 10:00 – 11:00"), { button: 0 });
    await fireEvent.pointerCancel(window);
    expect(drag.cancel).toHaveBeenCalled();
    expect(drag.release).toHaveBeenCalled();
  });

  it("hors glisser, Échap est laissé passer", async () => {
    const idle = fakeDrag();
    show({ drag: idle });
    const passed = await fireEvent.keyDown(window, { key: "Escape" });
    expect(passed).toBe(true);
    expect(idle.cancel).not.toHaveBeenCalled();
  });

  it("Échap pendant le glisser l'annule", async () => {
    const drag = fakeDrag({ dragging: true });
    show({ drag });
    const passed = await fireEvent.keyDown(window, { key: "Escape" });
    expect(passed).toBe(false);
    expect(drag.cancel).toHaveBeenCalled();
  });

  it("le clic qui suit un glisser n'ouvre pas l'événement", async () => {
    const drag = fakeDrag();
    drag.suppressClick.mockReturnValueOnce(true);
    const { onOpen } = show({ occurrences: [meeting], drag });
    await fireEvent.click(eventButton("Réunion, 10:00 – 11:00"));
    expect(onOpen).not.toHaveBeenCalled();
    await fireEvent.click(eventButton("Réunion, 10:00 – 11:00"));
    expect(onOpen).toHaveBeenCalledWith(meeting);
  });

  it("pendant le glisser, un fantôme montre le nouvel horaire, annoncé aux lecteurs d'écran", () => {
    const drag = fakeDrag({
      occurrence: meeting,
      mode: "move",
      preview: { start: "2026-12-02T14:00:00", end: "2026-12-02T15:00:00" },
      dragging: true,
    });
    show({ occurrences: [meeting], drag });
    expect(screen.getByRole("status", { name: "" }).textContent).toBe(
      "Nouvel horaire : 14:00 – 15:00",
    );
    const ghost = column("mercredi 2 décembre").querySelector(".drag-ghost") as HTMLElement;
    expect(ghost.textContent?.trim()).toBe("14:00 – 15:00");
    expect(ghost.getAttribute("aria-hidden")).toBe("true");
    expect(eventButton("Réunion, 10:00 – 11:00").closest("li")?.classList).toContain("moving");
  });

  it("le fantôme d'une barre du bandeau donne ses jours", () => {
    const drag = fakeDrag({
      occurrence: holiday,
      mode: "band",
      preview: { start: "2026-12-03T00:00:00", end: "2026-12-05T00:00:00" },
      dragging: true,
    });
    show({ occurrences: [holiday], drag });
    const ghost = band().querySelector(".drag-ghost") as HTMLElement;
    expect(ghost.textContent).toContain("Congés · du jeu. 3 décembre au ven. 4 décembre");
    expect(ghost.style.gridColumn).toBe("4 / 6");
  });

  it("le fantôme d'une barre d'un seul jour donne ce jour", () => {
    const drag = fakeDrag({
      occurrence: holiday,
      mode: "band",
      preview: { start: "2026-12-04T00:00:00", end: "2026-12-05T00:00:00" },
      dragging: true,
    });
    show({ occurrences: [holiday], drag });
    expect(band().querySelector(".drag-ghost")?.textContent).toContain("Congés · ven. 4 décembre");
  });

  it("un refus ou un événement en lecture seule est signalé", () => {
    show({ drag: fakeDrag({ error: "Serveur injoignable", readOnly: true }) });
    expect(screen.getByRole("alert").textContent).toBe(
      "Impossible de déplacer l'événement. Serveur injoignable",
    );
    expect(
      screen.getByText("Cet événement est en lecture seule : il ne peut pas être déplacé."),
    ).toBeTruthy();
  });
});

describe("états et autres vues", () => {
  it("une lecture en échec est signalée", () => {
    const { calendar } = show();
    calendar.error = "Base illisible";
    return waitFor(() =>
      expect(screen.getByRole("alert").textContent).toBe(
        "Impossible de lire l'agenda. Base illisible",
      ),
    );
  });

  it("les événements illisibles et les séries tronquées sont signalés", async () => {
    const { calendar } = show();
    calendar.failed = [{ calendar: 1, uid: "x" }] as typeof calendar.failed;
    calendar.occurrences = [
      occurrence("Cours", "2026-12-01T09:00:00", "2026-12-01T10:00:00", { truncated: true }),
    ];
    await tick();
    expect(screen.getByText(/1 événement\(s\) n'ont pas pu être affichés/)).toBeTruthy();
    expect(screen.getByText(/seuls les premiers sont affichés/)).toBeTruthy();
  });

  it("passer de la semaine au mois puis revenir réaffiche la grille des heures", async () => {
    const { calendar } = show();
    calendar.view = "month";
    await expect(tick()).resolves.toBeUndefined();
    expect(document.querySelector(".day-column")).toBeNull();
    calendar.view = "week";
    await expect(tick()).resolves.toBeUndefined();
    expect(screen.getAllByRole("list", { name: /^Événements du / })).toHaveLength(7);
  });

  it("la vue mois affiche la grille du mois, titrée par le mois", () => {
    show({ view: "month" });
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("décembre 2026");
    expect(screen.getByRole("button", { name: "Mois suivant" })).toBeTruthy();
    expect(screen.queryByRole("list", { name: /^Événements du / })).toBeNull();
    expect(screen.getAllByRole("button", { name: /^Ouvrir le / }).length).toBe(42);
  });

  it("le planning affiche les prochains événements à partir du jour choisi", async () => {
    const { calendar } = show({ view: "agenda" });
    calendar.planning = [occurrence("Dentiste", "2026-12-15T09:00:00", "2026-12-15T09:30:00")];
    calendar.planningEnded = true;
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe(
      "À partir du 1er décembre 2026",
    );
    const planning = await screen.findByRole("list", { name: "Prochains événements" });
    expect(within(planning).getByText("Dentiste")).toBeTruthy();
    expect(document.querySelector(".day-column")).toBeNull();
  });

  it("en vue mois, un clic sur un événement ouvre sa fiche", async () => {
    const o = occurrence("Point", "2026-12-03T09:00:00", "2026-12-03T10:00:00");
    const { onOpen } = show({ view: "month", occurrences: [o] });
    await fireEvent.click(screen.getByRole("button", { name: /^Ouvrir l'événement : Point/ }));
    expect(onOpen).toHaveBeenCalledWith(o);
  });

  it("dans le planning, un clic sur un événement ouvre sa fiche", async () => {
    const { calendar, onOpen } = show({ view: "agenda" });
    const o = occurrence("Dentiste", "2026-12-15T09:00:00", "2026-12-15T09:30:00");
    calendar.planning = [o];
    calendar.planningEnded = true;
    const planning = await screen.findByRole("list", { name: "Prochains événements" });
    await fireEvent.click(
      within(planning).getByRole("button", { name: /^Ouvrir l.événement : Dentiste/ }),
    );
    expect(onOpen).toHaveBeenCalledWith(o);
  });
});

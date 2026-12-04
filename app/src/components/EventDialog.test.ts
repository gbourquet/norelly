// Dialogue complet d'un événement : champs saisis à la souris et envoyés à
// Rust, agenda avec l'adresse du compte, journée entière, fin qui suit le
// début, fuseau et « autre fuseau pour la fin », répétition (choix
// simples, personnalisée, règle reçue gardée en lecture seule), refus de
// Rust affichés, Annuler, portée demandée pour une occurrence.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import EventDialog from "./EventDialog.svelte";
import RecurringScopeDialog from "./RecurringScopeDialog.svelte";
import { EventEditorState, type EventEditorApi } from "../lib/event-editor.svelte";
import type {
  AccountDto,
  CalendarDto,
  CalendarEventDto,
  CalendarOwnerDto,
  EventDraftDto,
} from "../lib/ipc/api";
import { IpcFailure } from "../lib/errors";

const cal = (id: number, name: string, owner: CalendarOwnerDto): CalendarDto => ({
  id,
  name,
  color: { background: "#3366cc", text: "#ffffff" },
  visible: true,
  primary: false,
  owner,
  read_only: false,
});

const calendars = [
  cal(1, "Sur cet ordinateur", { kind: "this_computer" }),
  cal(2, "Agenda", { kind: "account", account: 7 }),
  cal(3, "Orphelin", { kind: "account", account: 99 }),
];
const accounts = [{ id: 7, address: "alice@example.com" }] as AccountDto[];

const meeting: CalendarEventDto = {
  calendar: 2,
  uid: "abc@norelly",
  title: "Vol pour Montréal",
  times: {
    kind: "timed",
    start: "2026-12-02T09:30:00",
    start_zone: "Europe/Paris",
    end: "2026-12-02T11:00:00",
    end_zone: "America/Montreal",
  },
  location: "",
  description: "",
  conference: "",
  url: "",
  transparency: "busy",
  mail: null,
  reminders: [],
  editable: true,
  occurrence: null,
  repeat: { kind: "never" },
  organizer: null,
  organizer_account: null,
  attendees: [],
};

type Created = { calendar: number; uid: string };

function setup(event: CalendarEventDto = meeting, list: CalendarDto[] = calendars) {
  const api = {
    createCalendarEvent: vi.fn<(calendar: number, draft: EventDraftDto) => Promise<Created>>(
      async (calendar) => ({ calendar, uid: "new@norelly" }),
    ),
    getCalendarEvent: vi.fn(async () => event),
    updateCalendarEvent: vi.fn<
      (c: number, uid: string, target: number, draft: EventDraftDto) => Promise<Created>
    >(async (_c, uid, target) => ({ calendar: target, uid })),
    deleteCalendarEvent: vi.fn(async () => undefined),
    getCalendarOccurrence: vi.fn(async () => event),
    updateCalendarOccurrence: vi.fn(
      async (_c: number, uid: string, _choice: unknown, target: number) => ({
        calendar: target,
        uid,
      }),
    ),
    deleteCalendarOccurrence: vi.fn(async () => undefined),
    openExternal: vi.fn(async () => undefined),
  } satisfies EventEditorApi;
  const saved = vi.fn(async () => undefined);
  const editor = new EventEditorState(api, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => list[0]?.id ?? null,
    onSaved: saved,
  });
  render(EventDialog, { editor, calendars: list, accounts, zone: "Europe/Paris", locale: "fr" });
  render(RecurringScopeDialog, { question: editor.scope });
  return { api, editor, saved };
}

/** Dialogue d'un nouvel événement le mercredi 2 décembre 2026, 11 h. */
async function create(list: CalendarDto[] = calendars) {
  const ctx = setup(meeting, list);
  ctx.editor.newEvent("2026-12-02", 600);
  const dialog = await screen.findByRole("dialog", { name: "Nouvel événement" });
  return { ...ctx, dialog };
}

/** Dialogue de modification de `event`, ouvert depuis sa fiche. */
async function edit(event: CalendarEventDto) {
  const ctx = setup(event);
  await ctx.editor.show(event.calendar, event.uid, event.occurrence);
  ctx.editor.edit();
  const dialog = await screen.findByRole("dialog", { name: "Modifier l'événement" });
  return { ...ctx, dialog };
}

const field = (name: string) => screen.getByRole("textbox", { name }) as HTMLInputElement;
const select = (name: string) => screen.getByRole("combobox", { name }) as HTMLSelectElement;
const input = (name: string) => screen.getByLabelText(name) as HTMLInputElement;
const save = () => fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
const selectedText = (el: HTMLSelectElement) => el.selectedOptions[0]?.textContent?.trim();

async function sentDraft(api: ReturnType<typeof setup>["api"]): Promise<EventDraftDto> {
  await waitFor(() => expect(api.createCalendarEvent).toHaveBeenCalledTimes(1));
  return api.createCalendarEvent.mock.calls[0]?.[1] as EventDraftDto;
}

describe("dialogue d'un événement : saisie", () => {
  it("chaque champ a son libellé ; les agendas d'un compte disent son adresse", async () => {
    await create();
    expect(field("Titre")).toHaveAttribute("placeholder", "Ajouter un titre");
    const agenda = select("Agenda");
    expect([...agenda.options].map((o) => o.textContent?.trim())).toEqual([
      "Sur cet ordinateur",
      "Agenda (alice@example.com)",
      "Orphelin",
    ]);
    expect(input("Date de début")).toHaveValue("2026-12-02");
    expect(input("Heure de début")).toHaveValue("11:00");
    expect(input("Date de fin")).toHaveValue("2026-12-02");
    expect(input("Heure de fin")).toHaveValue("12:00");
    expect(select("Fuseau horaire").value).toBe("Europe/Paris");
    expect(screen.getByRole("checkbox", { name: "Autre fuseau pour la fin" })).not.toBeChecked();
    expect(selectedText(select("Répéter"))).toBe("Ne se répète pas");
    expect(screen.getByRole("radio", { name: "Occupé" })).toBeChecked();
    expect(screen.getByRole("group", { name: "Rappels" })).toBeInTheDocument();
  });

  it("tout ce qui est saisi à la souris part dans le brouillon", async () => {
    const { api, saved, editor } = await create();
    await fireEvent.input(field("Titre"), { target: { value: "Atelier" } });
    await fireEvent.change(select("Agenda"), { target: { value: "2" } });
    await fireEvent.input(field("Lieu"), { target: { value: "Salle 4" } });
    await fireEvent.input(screen.getByRole("textbox", { name: "Lien de visio" }), {
      target: { value: "https://visio.example/x" },
    });
    await fireEvent.input(field("Description"), { target: { value: "Apporter <b>café</b>" } });
    await fireEvent.click(screen.getByRole("radio", { name: "Libre" }));
    await save();
    const draft = await sentDraft(api);
    expect(api.createCalendarEvent.mock.calls[0]?.[0]).toBe(2);
    expect(draft).toMatchObject({
      title: "Atelier",
      location: "Salle 4",
      conference: "https://visio.example/x",
      description: "Apporter <b>café</b>",
      transparency: "free",
      repeat: { kind: "never" },
      times: {
        kind: "timed",
        start: { date: { year: 2026, month: 12, day: 2 }, hour: 11, minute: 0 },
        start_zone: "Europe/Paris",
        end: { date: { year: 2026, month: 12, day: 2 }, hour: 12, minute: 0 },
        end_zone: "Europe/Paris",
      },
    });
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(1));
    expect(editor.mode).toBe("closed");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("changer le début déplace la fin, durée gardée", async () => {
    await create();
    await fireEvent.change(input("Heure de début"), { target: { value: "14:30" } });
    expect(input("Heure de fin")).toHaveValue("15:30");
    await fireEvent.change(input("Date de début"), { target: { value: "2026-12-05" } });
    expect(input("Date de fin")).toHaveValue("2026-12-05");
    expect(input("Heure de début")).toHaveValue("14:30");
    // La fin se règle à part.
    await fireEvent.input(input("Heure de fin"), { target: { value: "17:00" } });
    await fireEvent.change(input("Heure de début"), { target: { value: "15:00" } });
    expect(input("Heure de fin")).toHaveValue("17:30");
  });

  it("journée entière : plus d'heures ni de fuseau, dates seules envoyées", async () => {
    const { api } = await create();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Journée entière" }));
    expect(screen.queryByLabelText("Heure de début")).toBeNull();
    expect(screen.queryByLabelText("Heure de fin")).toBeNull();
    expect(screen.queryByRole("combobox", { name: "Fuseau horaire" })).toBeNull();
    expect(screen.queryByRole("checkbox", { name: "Autre fuseau pour la fin" })).toBeNull();
    await fireEvent.change(input("Date de début"), { target: { value: "2026-12-24" } });
    expect(input("Date de fin")).toHaveValue("2026-12-24");
    await save();
    expect((await sentDraft(api)).times).toEqual({
      kind: "all_day",
      first: { year: 2026, month: 12, day: 24 },
      last: { year: 2026, month: 12, day: 24 },
    });
  });

  it("fuseau : la fin suit, sauf « Autre fuseau pour la fin »", async () => {
    const { api, editor } = await create();
    await fireEvent.change(select("Fuseau horaire"), { target: { value: "Europe/London" } });
    expect(editor.form.endZone).toBe("Europe/London");
    expect(screen.queryByRole("combobox", { name: "Fuseau horaire de la fin" })).toBeNull();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Autre fuseau pour la fin" }));
    const endZone = select("Fuseau horaire de la fin");
    // Deux fuseaux : le premier se lit « Début ».
    expect(screen.getByText("Début", { selector: ".zones span" })).toBeInTheDocument();
    await fireEvent.change(endZone, { target: { value: "America/Toronto" } });
    await fireEvent.change(select("Fuseau horaire"), { target: { value: "Europe/Paris" } });
    expect(editor.form.endZone).toBe("America/Toronto");
    await save();
    expect((await sentDraft(api)).times).toMatchObject({
      start_zone: "Europe/Paris",
      end_zone: "America/Toronto",
    });
  });

  it("décocher « Autre fuseau pour la fin » remet le fuseau du début", async () => {
    const { editor } = await create();
    const other = screen.getByRole("checkbox", { name: "Autre fuseau pour la fin" });
    await fireEvent.click(other);
    await fireEvent.change(select("Fuseau horaire de la fin"), { target: { value: "UTC" } });
    await fireEvent.click(other);
    expect(screen.queryByRole("combobox", { name: "Fuseau horaire de la fin" })).toBeNull();
    expect(editor.form.endZone).toBe("Europe/Paris");
  });

  it("Annuler ferme sans rien envoyer", async () => {
    const { api, editor } = await create();
    await fireEvent.input(field("Titre"), { target: { value: "Brouillon" } });
    await fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    expect(editor.mode).toBe("closed");
    expect(api.createCalendarEvent).not.toHaveBeenCalled();
  });

  it("pendant l'enregistrement : boutons désactivés, libellé d'attente", async () => {
    const { api } = await create();
    let finish: () => void = () => undefined;
    api.createCalendarEvent.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = () => resolve({ calendar: 1, uid: "new@norelly" });
        }),
    );
    await save();
    expect(await screen.findByRole("button", { name: "Enregistrement…" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Annuler" })).toBeDisabled();
    finish();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});

describe("dialogue d'un événement : refus", () => {
  it("fin avant le début, refusée par Rust : message affiché, saisie gardée", async () => {
    const { api, editor } = await create();
    api.createCalendarEvent.mockRejectedValueOnce(new IpcFailure("event_end_before_start"));
    await fireEvent.input(field("Titre"), { target: { value: "Atelier" } });
    await save();
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "La fin de l'événement est avant son début.",
    );
    expect(field("Titre")).toHaveValue("Atelier");
    expect(editor.mode).toBe("edit");
  });

  it("champ refusé par Rust : le champ est nommé", async () => {
    const { api } = await create();
    api.createCalendarEvent.mockRejectedValueOnce(new IpcFailure("invalid_input", "event_title"));
    await save();
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Valeur refusée : titre de l'événement.",
    );
    api.createCalendarEvent.mockRejectedValueOnce(new IpcFailure("invalid_input", "event_times"));
    await save();
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Valeur refusée : début et fin de l'événement.",
      ),
    );
  });

  it("date de fin effacée : le formulaire la réclame, rien n'est envoyé", async () => {
    const { api } = await create();
    const end = input("Date de fin");
    expect(end).toBeRequired();
    await fireEvent.input(end, { target: { value: "" } });
    await save();
    expect(end.validity.valueMissing).toBe(true);
    expect(api.createCalendarEvent).not.toHaveBeenCalled();
  });

  it("aucun agenda : il faut en choisir un", async () => {
    const { api } = await create([]);
    await save();
    expect(await screen.findByRole("alert")).toHaveTextContent("Choisissez un agenda.");
    expect(api.createCalendarEvent).not.toHaveBeenCalled();
  });
});

describe("dialogue d'un événement : répétition", () => {
  it("choix simples écrits selon le jour du début", async () => {
    const { api } = await create();
    const repeat = select("Répéter");
    expect([...repeat.options].map((o) => o.textContent?.trim())).toEqual([
      "Ne se répète pas",
      "Chaque jour",
      "Chaque semaine le mercredi",
      "Chaque mois le 2",
      "Chaque année le 2 décembre",
      "Personnalisée…",
    ]);
    await fireEvent.change(repeat, { target: { value: "monthly" } });
    expect(screen.queryByLabelText("Intervalle")).toBeNull();
    await save();
    expect((await sentDraft(api)).repeat).toEqual({
      kind: "simple",
      repeat: { frequency: "monthly", interval: 1, weekdays: [], end: { kind: "never" } },
    });
  });

  it("personnalisée : intervalle, jours, fin après N fois", async () => {
    const { api } = await create();
    await fireEvent.change(select("Répéter"), { target: { value: "custom" } });
    const interval = screen.getByRole("spinbutton", { name: "Intervalle" });
    expect(select("Unité").value).toBe("weekly");
    // Le jour du début est coché d'office.
    const days = within(screen.getByRole("group", { name: "Les jours" }));
    expect(days.getAllByRole("checkbox")).toHaveLength(7);
    expect(days.getByRole("checkbox", { name: "mer." })).toBeChecked();
    await fireEvent.input(interval, { target: { value: "2" } });
    await fireEvent.click(days.getByRole("checkbox", { name: "lun." }));
    // La fin « Jamais » d'abord : date et nombre de fois inactifs.
    expect(screen.getByRole("radio", { name: "Jamais" })).toBeChecked();
    const count = screen.getByRole("spinbutton", { name: "Nombre de fois" });
    expect(count).toBeDisabled();
    await fireEvent.click(screen.getByRole("radio", { name: "Après" }));
    expect(count).toBeEnabled();
    expect(count).toBeRequired();
    await fireEvent.input(count, { target: { value: "5" } });
    await save();
    expect((await sentDraft(api)).repeat).toEqual({
      kind: "simple",
      repeat: {
        frequency: "weekly",
        interval: 2,
        weekdays: ["monday", "wednesday"],
        end: { kind: "after", count: 5 },
      },
    });
  });

  it("personnalisée par jours, jusqu'à une date : pas de choix de jours", async () => {
    const { api } = await create();
    await fireEvent.change(select("Répéter"), { target: { value: "custom" } });
    await fireEvent.change(select("Unité"), { target: { value: "daily" } });
    expect(screen.queryByRole("group", { name: "Les jours" })).toBeNull();
    // Deux champs distincts pour un lecteur d'écran : fin de l'événement
    // et fin de la répétition.
    expect(screen.getAllByLabelText("Date de fin")).toHaveLength(1);
    const until = screen.getByLabelText("Date de fin de la répétition");
    expect(until).toBeDisabled();
    await fireEvent.click(screen.getByRole("radio", { name: "Le" }));
    expect(until).toBeEnabled();
    await fireEvent.input(until, { target: { value: "2026-12-31" } });
    await save();
    expect((await sentDraft(api)).repeat).toEqual({
      kind: "simple",
      repeat: {
        frequency: "daily",
        interval: 1,
        weekdays: [],
        end: { kind: "on_date", date: { year: 2026, month: 12, day: 31 } },
      },
    });
  });

  it("une règle reçue d'ailleurs est résumée et gardée telle quelle", async () => {
    const { api } = await edit({
      ...meeting,
      times: { ...meeting.times, end_zone: "Europe/Paris" } as CalendarEventDto["times"],
      repeat: {
        kind: "custom",
        frequency: "monthly",
        interval: 1,
        end: { kind: "after", count: 10 },
      },
    });
    expect(selectedText(select("Répéter"))).toBe("Répétition personnalisée, 10 fois");
    expect(
      screen.getByText(
        "Cette répétition a été créée dans une autre application : elle est gardée telle quelle.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText("Intervalle")).toBeNull();
    await save();
    await waitFor(() => expect(api.updateCalendarEvent).toHaveBeenCalledTimes(1));
    expect(api.updateCalendarEvent.mock.calls[0]?.[3]).toMatchObject({ repeat: { kind: "keep" } });
  });
});

describe("dialogue d'un événement : modification", () => {
  it("s'ouvre sur les valeurs lues ; un fuseau de fin distinct est montré", async () => {
    const { api } = await edit(meeting);
    expect(field("Titre")).toHaveValue("Vol pour Montréal");
    expect(selectedText(select("Agenda"))).toBe("Agenda (alice@example.com)");
    expect(input("Heure de début")).toHaveValue("09:30");
    expect(screen.getByRole("checkbox", { name: "Autre fuseau pour la fin" })).toBeChecked();
    expect(select("Fuseau horaire de la fin").value).toBe("America/Montreal");
    await save();
    await waitFor(() =>
      expect(api.updateCalendarEvent).toHaveBeenCalledWith(
        2,
        "abc@norelly",
        2,
        expect.objectContaining({ title: "Vol pour Montréal" }),
      ),
    );
  });

  it("une occurrence demande la portée avant d'enregistrer", async () => {
    const key = { kind: "zoned", local: "2026-12-09T09:30:00", zone: "Europe/Paris" } as const;
    const { api } = await edit({
      ...meeting,
      occurrence: key,
      repeat: {
        kind: "simple",
        repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "never" } },
      },
    });
    await save();
    const scope = await screen.findByRole("dialog", { name: "Modifier un événement répété" });
    await fireEvent.click(within(scope).getByRole("radio", { name: "Tous les événements" }));
    await fireEvent.click(within(scope).getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(api.updateCalendarOccurrence).toHaveBeenCalledTimes(1));
    expect(api.updateCalendarOccurrence.mock.calls[0]?.[2]).toEqual({
      occurrence: key,
      scope: "all",
    });
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
  });
});

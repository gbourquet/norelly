// Fiche d'un événement : quand, répétition, agenda, lieu, visio et page
// ouvertes dans le navigateur, mail d'origine, disponibilité, rappels,
// description en texte échappé ; Modifier, Supprimer avec confirmation
// (portée pour une occurrence) ; série reçue sans elle en lecture seule.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import EventDetailsDialog from "./EventDetailsDialog.svelte";
import RecurringScopeDialog from "./RecurringScopeDialog.svelte";
import { EventEditorState, type EventEditorApi } from "../lib/event-editor.svelte";
import type { CalendarDto, CalendarEventDto, MailLinkDto } from "../lib/ipc/api";
import { IpcFailure } from "../lib/errors";

const calendars: CalendarDto[] = [
  {
    id: 2,
    name: "Travail",
    color: { background: "#3366cc", text: "#ffffff" },
    visible: true,
    primary: true,
    owner: { kind: "this_computer" },
    read_only: false,
  },
  {
    id: 3,
    name: "Fériés",
    color: { background: "#2e8540", text: "#ffffff" },
    visible: true,
    primary: false,
    owner: { kind: "account", account: 1 },
    // Agenda en ligne sans droit d'écriture, marqué par Rust.
    read_only: true,
  },
];

const mail: MailLinkDto = { account: 1, message_id: "<m1@example.com>" };

const meeting: CalendarEventDto = {
  calendar: 2,
  uid: "abc@norelly",
  title: "Point budget",
  times: {
    kind: "timed",
    start: "2026-12-02T09:30:00",
    start_zone: "Europe/Paris",
    end: "2026-12-02T11:00:00",
    end_zone: "Europe/Paris",
  },
  location: "Salle 2",
  description: "Ordre du jour <script>alert(1)</script>",
  conference: "https://visio.example/abc",
  url: "https://agenda.example/evt",
  transparency: "busy",
  mail: null,
  reminders: [{ kind: "relative", seconds: -600, from_end: false }],
  editable: true,
  occurrence: null,
  repeat: { kind: "never" },
  organizer: null,
  organizer_account: null,
  attendees: [],
};

function setup(
  event: CalendarEventDto = meeting,
  openMail: (link: MailLinkDto) => Promise<boolean> = async () => true,
) {
  const api = {
    createCalendarEvent: vi.fn(),
    getCalendarEvent: vi.fn(async () => event),
    updateCalendarEvent: vi.fn(),
    deleteCalendarEvent: vi.fn(async () => undefined),
    getCalendarOccurrence: vi.fn(async () => event),
    updateCalendarOccurrence: vi.fn(),
    deleteCalendarOccurrence: vi.fn(async () => undefined),
    openExternal: vi.fn(async () => undefined),
  } satisfies EventEditorApi;
  const saved = vi.fn(async () => undefined);
  const opened = vi.fn(openMail);
  const editor = new EventEditorState(api, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => 2,
    onSaved: saved,
    openMail: opened,
  });
  render(EventDetailsDialog, { editor, calendars, locale: "fr", zone: "Europe/Paris" });
  render(RecurringScopeDialog, { question: editor.scope });
  return { api, editor, saved, openMail: opened };
}

async function open(event: CalendarEventDto = meeting, openMail?: () => Promise<boolean>) {
  const ctx = setup(event, openMail);
  await ctx.editor.show(event.calendar, event.uid, event.occurrence);
  const dialog = await screen.findByRole("dialog");
  return { ...ctx, dialog };
}

describe("fiche d'un événement", () => {
  it("présente l'événement : quand, agenda, lieu, disponibilité, rappels", async () => {
    const { dialog } = await open();
    expect(screen.getByRole("dialog", { name: "Point budget" })).toBe(dialog);
    const d = within(dialog);
    expect(d.getByText("mercredi 2 décembre 2026, 9:30 – 11:00")).toBeInTheDocument();
    expect(d.queryByText(/Fuseau horaire :/)).toBeNull();
    expect(d.getByText("Travail")).toBeInTheDocument();
    expect(d.getByText("Salle 2")).toBeInTheDocument();
    expect(d.getByText("Disponibilité : Occupé")).toBeInTheDocument();
    expect(d.getByText("Rappels : 10 minutes avant")).toBeInTheDocument();
    // Pas de répétition, pas de mail d'origine, pas de lecture seule.
    expect(d.queryByLabelText("Répéter")).toBeNull();
    expect(d.queryByRole("button", { name: "Ouvrir le mail d'origine" })).toBeNull();
    expect(d.queryByRole("status")).toBeNull();
  });

  it("la description s'affiche en texte : une balise reste du texte", async () => {
    const { dialog } = await open();
    expect(within(dialog).getByText("Ordre du jour <script>alert(1)</script>")).toBeInTheDocument();
    expect(dialog.querySelector("script")).toBeNull();
  });

  it("visio et page de l'événement s'ouvrent dans le navigateur par Rust", async () => {
    const { api } = await open();
    const join = screen.getByRole("button", { name: "Rejoindre la visio" });
    expect(join).toHaveAttribute("title", "Ouvrir dans le navigateur : https://visio.example/abc");
    expect(screen.getByText("https://visio.example/abc")).toBeInTheDocument();
    await fireEvent.click(join);
    expect(api.openExternal).toHaveBeenCalledWith("https://visio.example/abc");
    await fireEvent.click(screen.getByRole("button", { name: "Ouvrir la page de l'événement" }));
    expect(api.openExternal).toHaveBeenLastCalledWith("https://agenda.example/evt");
  });

  it("un lien refusé par Rust s'affiche en erreur", async () => {
    const { api } = await open();
    api.openExternal.mockRejectedValueOnce(new IpcFailure("invalid_input", "event_title"));
    await fireEvent.click(screen.getByRole("button", { name: "Rejoindre la visio" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Valeur refusée : titre de l'événement.",
    );
  });

  it("sans titre, sans lieu, sans lien, libre, sans rappel ; autre fuseau signalé", async () => {
    const { dialog } = await open({
      ...meeting,
      title: "  ",
      location: " ",
      description: "",
      conference: "",
      url: "",
      transparency: "free",
      reminders: [],
      calendar: 99,
      times: { ...meeting.times, start_zone: "America/New_York" } as CalendarEventDto["times"],
    });
    const d = within(dialog);
    expect(screen.getByRole("dialog", { name: "(Sans titre)" })).toBe(dialog);
    expect(d.getByText("Fuseau horaire : America/New_York")).toBeInTheDocument();
    expect(d.getByText("Disponibilité : Libre")).toBeInTheDocument();
    expect(d.getByText("Aucun rappel")).toBeInTheDocument();
    expect(d.queryByRole("button", { name: "Rejoindre la visio" })).toBeNull();
    expect(d.queryByRole("button", { name: "Ouvrir la page de l'événement" })).toBeNull();
    expect(d.queryByText("Travail")).toBeNull();
  });

  it("une journée entière répétée dit sa répétition", async () => {
    const { dialog } = await open({
      ...meeting,
      times: { kind: "all_day", first: "2026-12-24", last: "2026-12-24" },
      repeat: {
        kind: "simple",
        repeat: {
          frequency: "weekly",
          interval: 1,
          weekdays: [],
          end: { kind: "after", count: 10 },
        },
      },
      occurrence: { kind: "date", date: "2026-12-24" },
    });
    const d = within(dialog);
    expect(d.getByText("jeudi 24 décembre 2026, journée entière")).toBeInTheDocument();
    expect(d.getByText("Chaque semaine le jeudi, 10 fois")).toBeInTheDocument();
  });

  it("Modifier ouvre le dialogue complet sur les valeurs lues", async () => {
    const { editor } = await open();
    await fireEvent.click(screen.getByRole("button", { name: "Modifier" }));
    expect(editor.mode).toBe("edit");
    expect(editor.form.title).toBe("Point budget");
    expect(editor.editing).toEqual({ calendar: 2, uid: "abc@norelly" });
  });

  it("Supprimer demande confirmation ; Annuler revient à la fiche", async () => {
    const { api } = await open();
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer" }));
    const confirm = screen.getByRole("alertdialog", { name: "Supprimer" });
    expect(
      within(confirm).getByText("Supprimer cet événement ? Cette action est définitive."),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Modifier" })).toBeNull();
    await fireEvent.click(within(confirm).getByRole("button", { name: "Annuler" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.getByRole("button", { name: "Modifier" })).toBeInTheDocument();
    expect(api.deleteCalendarEvent).not.toHaveBeenCalled();
  });

  it("« Oui, supprimer » supprime, relit la grille et ferme", async () => {
    const { api, saved } = await open();
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer" }));
    await fireEvent.click(screen.getByRole("button", { name: "Oui, supprimer" }));
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(1));
    expect(api.deleteCalendarEvent).toHaveBeenCalledWith(2, "abc@norelly");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("pendant la suppression : boutons désactivés, libellé d'attente", async () => {
    const { api } = await open();
    let finish: () => void = () => undefined;
    api.deleteCalendarEvent.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = () => resolve(undefined);
        }),
    );
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer" }));
    await fireEvent.click(screen.getByRole("button", { name: "Oui, supprimer" }));
    expect(await screen.findByRole("button", { name: "Suppression…" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Annuler" })).toBeDisabled();
    finish();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("supprimer une occurrence pose la question de portée", async () => {
    const key = { kind: "zoned", local: "2026-12-09T09:30:00", zone: "Europe/Paris" } as const;
    const { api } = await open({
      ...meeting,
      occurrence: key,
      repeat: {
        kind: "simple",
        repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "never" } },
      },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer" }));
    // Pas de confirmation en plus : la question de portée en tient lieu.
    expect(screen.queryByRole("alertdialog")).toBeNull();
    await screen.findByRole("dialog", { name: "Supprimer un événement répété" });
    await fireEvent.click(screen.getByRole("radio", { name: "Cet événement et les suivants" }));
    const scope = screen.getByRole("dialog", { name: "Supprimer un événement répété" });
    await fireEvent.click(within(scope).getByRole("button", { name: "Supprimer" }));
    await waitFor(() =>
      expect(api.deleteCalendarOccurrence).toHaveBeenCalledWith(2, "abc@norelly", {
        occurrence: key,
        scope: "following",
      }),
    );
  });

  it("une série reçue sans elle est en lecture seule", async () => {
    const { dialog } = await open({ ...meeting, editable: false });
    expect(within(dialog).getByRole("status")).toHaveTextContent(
      "Cet événement vient d'une série reçue sans elle",
    );
    expect(screen.queryByRole("button", { name: "Modifier" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Supprimer" })).toBeNull();
  });

  it("un événement d'un agenda en ligne en lecture seule s'ouvre en consultation", async () => {
    const { dialog } = await open({ ...meeting, calendar: 3, editable: false });
    expect(within(dialog).getByRole("status")).toHaveTextContent(
      "Cet événement vient d'un agenda en ligne en lecture seule",
    );
    expect(screen.queryByRole("button", { name: "Modifier" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Supprimer" })).toBeNull();
  });

  it("« Ouvrir le mail d'origine » rouvre le mail et ferme la fiche", async () => {
    const { editor, openMail } = await open({ ...meeting, mail });
    await fireEvent.click(screen.getByRole("button", { name: "Ouvrir le mail d'origine" }));
    expect(openMail).toHaveBeenCalledWith(mail);
    await waitFor(() => expect(editor.mode).toBe("closed"));
  });

  it("mail d'origine introuvable : la fiche le dit et reste ouverte", async () => {
    const { editor } = await open({ ...meeting, mail }, async () => false);
    await fireEvent.click(screen.getByRole("button", { name: "Ouvrir le mail d'origine" }));
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Le mail d'origine n'est plus disponible",
    );
    expect(screen.queryByRole("button", { name: "Ouvrir le mail d'origine" })).toBeNull();
    expect(editor.mode).toBe("details");
  });

  it("événement illisible (supprimé ailleurs) : la fiche montre l'erreur seule", async () => {
    const { api, editor } = setup();
    api.getCalendarEvent.mockRejectedValueOnce(new IpcFailure("event_end_before_start"));
    await editor.show(2, "abc@norelly");
    const dialog = await screen.findByRole("dialog", { name: "Événement" });
    expect(within(dialog).getByRole("alert")).toHaveTextContent(
      "La fin de l'événement est avant son début.",
    );
    expect(within(dialog).queryByRole("button", { name: "Modifier" })).toBeNull();
  });
});

describe("réponses des participants", () => {
  const organized: CalendarEventDto = {
    ...meeting,
    organizer: { name: "Alice", address: "alice@example.com" },
    organizer_account: 7,
    attendees: [
      { name: "Alice", address: "alice@example.com", response: "accepted" },
      { name: "Bob", address: "bob@example.org", response: "accepted" },
      { name: "", address: "carol@example.net", response: "declined" },
      { name: "Dave", address: "dave@example.com", response: "tentative" },
      { name: "Erin", address: "erin@example.com", response: "needs_action" },
    ],
  };

  it("décompte et réponse de chacun, l'organisateur à part", async () => {
    const { dialog } = await open(organized);
    const d = within(dialog);
    expect(d.getByText("Réponses : 1 oui, 1 peut-être, 1 non, 1 sans réponse")).toBeInTheDocument();
    const list = d.getByRole("list", { name: "Participants" });
    expect(
      within(list)
        .getAllByRole("listitem")
        .map((i) => i.textContent?.trim()),
    ).toEqual([
      "Bob : a accepté",
      "carol@example.net : a refusé",
      "Dave : peut-être",
      "Erin : sans réponse",
    ]);
  });

  it("événement sans participant : rien", async () => {
    const { dialog } = await open();
    expect(within(dialog).queryByRole("list", { name: "Participants" })).toBeNull();
    expect(within(dialog).queryByText(/^Réponses :/)).toBeNull();
  });

  it("réunion organisée : Supprimer pose la question de prévenir", async () => {
    const { dialog, editor } = await open(organized);
    await fireEvent.click(within(dialog).getByRole("button", { name: "Supprimer" }));
    expect(editor.notice.open).toBe(true);
    expect(within(dialog).queryByRole("alertdialog")).toBeNull();
  });
});

describe("envoyer l'événement par mail", () => {
  function withMail(event: CalendarEventDto = meeting) {
    const api = {
      createCalendarEvent: vi.fn(),
      getCalendarEvent: vi.fn(async () => event),
      updateCalendarEvent: vi.fn(),
      deleteCalendarEvent: vi.fn(async () => undefined),
      getCalendarOccurrence: vi.fn(async () => event),
      updateCalendarOccurrence: vi.fn(),
      deleteCalendarOccurrence: vi.fn(async () => undefined),
      openExternal: vi.fn(async () => undefined),
    } satisfies EventEditorApi;
    const send = vi.fn(async () => undefined);
    const editor = new EventEditorState(api, {
      zone: () => "Europe/Paris",
      defaultCalendar: () => 2,
      onSaved: async () => undefined,
      mail: { available: () => true, send },
    });
    render(EventDetailsDialog, { editor, calendars, locale: "fr", zone: "Europe/Paris" });
    return { editor, send };
  }

  it("un bouton libellé ouvre un message avec l'événement, la fiche se ferme", async () => {
    const { editor, send } = withMail();
    await editor.show(2, "abc@norelly");
    const dialog = await screen.findByRole("dialog");
    const button = within(dialog).getByRole("button", { name: "Envoyer par mail" });
    expect(button.getAttribute("title")).toBe("Joindre cet événement à un nouveau message");
    await fireEvent.click(button);
    await waitFor(() => expect(send).toHaveBeenCalledWith(2, "abc@norelly"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("proposé aussi pour une occurrence en lecture seule", async () => {
    const { editor } = withMail({ ...meeting, editable: false });
    await editor.show(2, "abc@norelly");
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "Envoyer par mail" })).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: "Modifier" })).toBeNull();
  });

  it("absent sans le service d'envoi", async () => {
    const { dialog } = await open();
    expect(within(dialog).queryByRole("button", { name: "Envoyer par mail" })).toBeNull();
  });
});

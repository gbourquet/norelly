// Aperçu d'un import d'agenda à la souris : agenda de destination des
// événements, liste de destination des tâches, chiffres de ce que
// l'import va faire, confirmation et refus affichés.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import CalendarImportDialog from "./CalendarImportDialog.svelte";
import { CalendarImportState, type CalendarImportApi } from "../lib/calendar-import.svelte";
import { IpcFailure } from "../lib/errors";
import type { AccountDto, CalendarDto, CalendarImportPreviewDto } from "../lib/ipc/api";

function calendar(id: number, name: string): CalendarDto {
  return {
    id,
    name,
    color: { background: "#3366cc", text: "#ffffff" },
    visible: true,
    primary: id === 1,
    owner: { kind: "this_computer" },
    read_only: false,
  };
}

const calendars = [calendar(1, "Personnel"), calendar(2, "Travail")];
const accounts = [{ id: 7, address: "alice@example.com" }] as AccountDto[];

const tasks = {
  tasks: 3,
  invalid: 1,
  lists: [
    { list: 4, name: "Projets", is_default: false, counts: { added: 1, updated: 2, ignored: 1 } },
    { list: 9, name: "Mes tâches", is_default: true, counts: { added: 3, updated: 0, ignored: 0 } },
  ],
};

function preview(over: Partial<CalendarImportPreviewDto> = {}): CalendarImportPreviewDto {
  return {
    token: 7,
    file_name: "Agenda.ics",
    events: 5,
    invalid: 1,
    new_calendar: { added: 5, updated: 0, ignored: 0 },
    calendars: [
      {
        calendar: 1,
        counts: { added: 2, updated: 1, ignored: 2 },
        updated_titles: ["Revue de projet"],
      },
      { calendar: 2, counts: { added: 0, updated: 0, ignored: 5 }, updated_titles: [] },
    ],
    tasks: null,
    ...over,
  };
}

const tasksOnly = (): CalendarImportPreviewDto =>
  preview({
    file_name: "Tâches.ics",
    events: 0,
    invalid: 0,
    new_calendar: { added: 0, updated: 0, ignored: 0 },
    calendars: [],
    tasks,
  });

const outcome = {
  calendar: null,
  counts: { added: 0, updated: 0, ignored: 0 },
  task_list: 4,
  tasks: { added: 1, updated: 2, ignored: 1 },
};

function fakeApi(result: CalendarImportPreviewDto) {
  return {
    previewCalendarImport: vi.fn(async () => result),
    previewCalendarAttachmentImport: vi.fn(async () => result),
    applyCalendarImport: vi.fn(async () => outcome),
    discardCalendarImport: vi.fn<(token: number) => Promise<void>>(async () => {}),
    ensureDefaultTaskList: vi.fn<(name: string) => Promise<boolean>>(async () => false),
  } satisfies CalendarImportApi;
}

async function opened(result: CalendarImportPreviewDto, withAccounts = false) {
  const api = fakeApi(result);
  const form = new CalendarImportState(api);
  await form.choose("t", "f", calendars);
  const onImported = vi.fn();
  const onClose = vi.fn();
  render(CalendarImportDialog, {
    open: true,
    form,
    calendars,
    accounts: withAccounts ? accounts : [],
    onImported,
    onClose,
  });
  return { api, form, onImported, onClose };
}

const importButton = () => screen.getByRole("button", { name: "Importer" }) as HTMLButtonElement;

describe("aperçu d'un import d'agenda", () => {
  it("fichier de tâches seules : pas d'agenda demandé, « Mes tâches » proposée", async () => {
    const { api, onImported } = await opened(tasksOnly());
    expect(screen.getByText(/Tâches\.ics/).textContent).toContain("3 tâche(s)");
    expect(screen.queryByLabelText("Importer dans")).toBeNull();
    const list = screen.getByLabelText("Mettre les tâches dans") as HTMLSelectElement;
    expect(list.value).toBe("9");
    const summary = screen.getByRole("region", { name: "Ce que l'import va faire des tâches" });
    expect(within(summary).getByText("3 tâche(s) ajoutée(s)")).toBeTruthy();
    expect(within(summary).getByText("1 tâche(s) illisible(s), laissée(s) de côté")).toBeTruthy();
    expect(within(summary).queryByText(/mise\(s\) à jour/)).toBeNull();

    // Une autre liste : ses propres chiffres, puis import dans cette liste.
    await fireEvent.change(list, { target: { value: "4" } });
    expect(within(summary).getByText("1 tâche(s) ajoutée(s)")).toBeTruthy();
    expect(within(summary).getByText("2 tâche(s) mise(s) à jour")).toBeTruthy();
    expect(
      within(summary).getByText("1 tâche(s) déjà dans la liste, laissée(s) de côté"),
    ).toBeTruthy();
    await fireEvent.click(importButton());
    await waitFor(() => expect(onImported).toHaveBeenCalledWith(outcome));
    expect(api.applyCalendarImport).toHaveBeenCalledWith(7, null, 4);
  });

  it("événements et tâches : agenda et liste choisis ensemble", async () => {
    const { api, onImported } = await opened(preview({ tasks }));
    expect(screen.getByText(/Agenda\.ics : 5 événement\(s\)/)).toBeTruthy();
    const target = screen.getByLabelText("Importer dans") as HTMLSelectElement;
    expect(target.value).toBe("1");
    const summary = screen.getByRole("region", { name: "Ce que l'import va faire" });
    expect(within(summary).getByText("2 événement(s) ajouté(s)")).toBeTruthy();
    expect(within(summary).getByText("1 événement(s) mis à jour")).toBeTruthy();
    expect(within(summary).getByText(/2 événement\(s\) déjà dans l'agenda/)).toBeTruthy();
    expect(within(summary).getByText(/1 événement\(s\) illisible/)).toBeTruthy();
    // Les événements modifiés sont nommés.
    expect(within(summary).getByText("Revue de projet")).toBeTruthy();
    await fireEvent.click(importButton());
    await waitFor(() => expect(onImported).toHaveBeenCalled());
    expect(api.applyCalendarImport).toHaveBeenCalledWith(7, { kind: "existing", calendar: 1 }, 9);
  });

  it("rien de neuf dans l'agenda choisi : signalé, import impossible", async () => {
    await opened(preview());
    await fireEvent.change(screen.getByLabelText("Importer dans"), { target: { value: "2" } });
    expect(screen.getByRole("status").textContent).toContain("rien à importer");
    expect(importButton().disabled).toBe(true);
  });

  it("nouvel agenda : nom, propriétaire et couleur choisis", async () => {
    const { api, onImported } = await opened(preview(), true);
    await fireEvent.change(screen.getByLabelText("Importer dans"), {
      target: { value: "new" },
    });
    const name = screen.getByLabelText("Nom") as HTMLInputElement;
    expect(name.value).toBe("Agenda");
    await fireEvent.input(name, { target: { value: "  " } });
    // Sans nom, pas d'import.
    expect(importButton().disabled).toBe(true);
    await fireEvent.input(name, { target: { value: "Vacances" } });
    await fireEvent.change(screen.getByLabelText("Rattaché à"), {
      target: { value: "account:7" },
    });
    const colors = screen.getAllByRole("radio");
    const last = colors[colors.length - 1] as HTMLInputElement;
    await fireEvent.click(last);
    await fireEvent.click(importButton());
    await waitFor(() => expect(onImported).toHaveBeenCalled());
    expect(api.applyCalendarImport).toHaveBeenCalledWith(
      7,
      { kind: "new", owner: { kind: "account", account: 7 }, name: "Vacances", color: last.value },
      null,
    );
  });

  it("import refusé : erreur affichée, aperçu gardé pour réessayer", async () => {
    const { api, onImported } = await opened(tasksOnly());
    api.applyCalendarImport.mockRejectedValueOnce(new IpcFailure("storage"));
    await fireEvent.click(importButton());
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(onImported).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Mettre les tâches dans")).toBeTruthy();
  });

  it("« Annuler » ferme", async () => {
    const { onClose } = await opened(tasksOnly());
    await fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    expect(onClose).toHaveBeenCalledOnce();
  });
});

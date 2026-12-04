import { describe, expect, it, vi } from "vitest";
import type { CalendarDto, CalendarImportPreviewDto } from "./ipc/api";
import { IpcFailure } from "./errors";
import { CalendarImportState, type CalendarImportApi } from "./calendar-import.svelte";

function calendar(id: number, name: string, primary = false): CalendarDto {
  return {
    id,
    name,
    color: { background: "#3366cc", text: "#ffffff" },
    visible: true,
    primary,
    owner: { kind: "this_computer" },
    read_only: false,
  };
}

const calendars = [calendar(1, "Sur cet ordinateur", true), calendar(2, "Travail")];

function preview(over: Partial<CalendarImportPreviewDto> = {}): CalendarImportPreviewDto {
  return {
    token: 7,
    file_name: "Personnel.ics",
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
    ...over,
  };
}

function fakeApi(result: CalendarImportPreviewDto | null | Error = preview()) {
  return {
    previewCalendarImport: vi.fn(async () => {
      if (result instanceof Error) throw result;
      return result;
    }),
    previewCalendarAttachmentImport: vi.fn(async () => {
      if (result instanceof Error) throw result;
      return result;
    }),
    applyCalendarImport: vi.fn(async () => ({
      calendar: 1,
      counts: { added: 2, updated: 1, ignored: 2 },
    })),
    discardCalendarImport: vi.fn<(token: number) => Promise<void>>(async () => {}),
  } satisfies CalendarImportApi;
}

describe("import d'un agenda", () => {
  it("ouvre le sélecteur, propose le premier agenda et en chiffre l'import", async () => {
    const api = fakeApi();
    const state = new CalendarImportState(api);
    expect(await state.choose("Choisir", "Agendas", calendars)).toBe(true);
    expect(api.previewCalendarImport).toHaveBeenCalledWith("Choisir", "Agendas");
    expect(state.target).toBe(1);
    expect(state.counts).toEqual({ added: 2, updated: 1, ignored: 2 });
    expect(state.canImport).toBe(true);
    // Nouvel agenda : nommé d'après le fichier.
    expect(state.newName).toBe("Personnel");
    state.target = "new";
    expect(state.counts).toEqual({ added: 5, updated: 0, ignored: 0 });
  });

  it("rien à ajouter ni à mettre à jour dans cet agenda : import impossible", async () => {
    const state = new CalendarImportState(fakeApi());
    await state.choose("t", "f", calendars);
    state.target = 2;
    expect(state.nothingToImport).toBe(true);
    expect(state.canImport).toBe(false);
  });

  it("nouvel agenda sans nom : import impossible", async () => {
    const state = new CalendarImportState(fakeApi());
    await state.choose("t", "f", calendars);
    state.target = "new";
    state.newName = "  ";
    expect(state.canImport).toBe(false);
  });

  it("annulation du sélecteur : rien à afficher", async () => {
    const state = new CalendarImportState(fakeApi(null));
    expect(await state.choose("t", "f", calendars)).toBe(false);
    expect(state.preview).toBeNull();
  });

  it("importe dans l'agenda choisi", async () => {
    const api = fakeApi();
    const state = new CalendarImportState(api);
    await state.choose("t", "f", calendars);
    const outcome = await state.confirm();
    expect(api.applyCalendarImport).toHaveBeenCalledWith(7, { kind: "existing", calendar: 1 });
    expect(outcome?.counts.added).toBe(2);
    expect(state.preview).toBeNull();
  });

  it("importe dans un nouvel agenda", async () => {
    const api = fakeApi();
    const state = new CalendarImportState(api);
    await state.choose("t", "f", calendars);
    state.target = "new";
    state.newName = "Agenda Google";
    state.newColor = "#138d90";
    await state.confirm();
    expect(api.applyCalendarImport).toHaveBeenCalledWith(7, {
      kind: "new",
      owner: { kind: "this_computer" },
      name: "Agenda Google",
      color: "#138d90",
    });
  });

  it("échec : erreur affichée, aperçu gardé pour réessayer", async () => {
    const api = fakeApi();
    api.applyCalendarImport.mockRejectedValueOnce(
      new IpcFailure("calendar_exists", "calendar_name"),
    );
    const state = new CalendarImportState(api);
    await state.choose("t", "f", calendars);
    expect(await state.confirm()).toBeNull();
    expect(state.error).not.toBeNull();
    expect(state.preview?.token).toBe(7);
    expect(state.busy).toBe(false);
  });

  it("fermeture : aperçu oublié ici et en Rust", async () => {
    const api = fakeApi();
    const state = new CalendarImportState(api);
    await state.choose("t", "f", calendars);
    state.close();
    expect(api.discardCalendarImport).toHaveBeenCalledWith(7);
    expect(state.preview).toBeNull();
  });

  it("pièce jointe d'un mail : même aperçu, agenda nommé d'après la pièce", async () => {
    const api = fakeApi(
      preview({
        file_name: "billet.ics",
        calendars: [
          { calendar: 1, counts: { added: 1, updated: 0, ignored: 0 }, updated_titles: [] },
          { calendar: 2, counts: { added: 1, updated: 0, ignored: 0 }, updated_titles: [] },
        ],
      }),
    );
    const state = new CalendarImportState(api);
    expect(await state.fromAttachment(12, "2", calendars)).toBe(true);
    expect(api.previewCalendarAttachmentImport).toHaveBeenCalledWith(12, "2");
    expect(api.previewCalendarImport).not.toHaveBeenCalled();
    expect(state.target).toBe(1);
    expect(state.newName).toBe("billet");
    await state.confirm();
    expect(api.applyCalendarImport).toHaveBeenCalledWith(7, { kind: "existing", calendar: 1 });
  });

  it("pièce jointe qui ne propose rien : pas d'aperçu", async () => {
    const state = new CalendarImportState(fakeApi(null));
    expect(await state.fromAttachment(12, "2", calendars)).toBe(false);
    expect(state.preview).toBeNull();
  });
});

describe("pièce jointe qui modifierait des événements", () => {
  it("propose un nouvel agenda et nomme les événements modifiés", async () => {
    const state = new CalendarImportState(fakeApi(preview({ file_name: "billet.ics" })));
    expect(await state.fromAttachment(12, "2", calendars)).toBe(true);
    expect(state.target).toBe("new");
    expect(state.updatedTitles).toEqual([]);
    state.target = 1;
    expect(state.updatedTitles).toEqual(["Revue de projet"]);
  });

  it("un fichier choisi garde le premier agenda proposé", async () => {
    const state = new CalendarImportState(fakeApi());
    await state.choose("t", "f", calendars);
    expect(state.target).toBe(1);
    expect(state.updatedTitles).toEqual(["Revue de projet"]);
  });
});

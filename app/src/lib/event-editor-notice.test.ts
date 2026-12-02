// Réunion organisée par l'utilisateur, modifiée ou supprimée : la question
// « Prévenir les participants ? », puis les textes envoyés avec
// l'enregistrement ou la suppression.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { EventEditorState, type EventEditorApi } from "./event-editor.svelte";
import type { AttendeeNoticeDto, CalendarEventDto, EventDraftDto, MeetingDto } from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const plain: CalendarEventDto = {
  calendar: 2,
  uid: "abc@norelly",
  title: "Revue",
  times: {
    kind: "timed",
    start: "2026-12-07T10:00:00",
    start_zone: "Europe/Paris",
    end: "2026-12-07T11:00:00",
    end_zone: "Europe/Paris",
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

const organized: CalendarEventDto = {
  ...plain,
  organizer: { name: "Alice", address: "alice@example.com" },
  organizer_account: 7,
  attendees: [{ name: "Bob", address: "bob@example.org", response: "accepted" }],
};

const occurrence: CalendarEventDto = {
  ...organized,
  occurrence: { kind: "zoned", local: "2026-12-07T10:00:00", zone: "Europe/Paris" },
  repeat: {
    kind: "simple",
    repeat: { frequency: "weekly", interval: 1, weekdays: [], end: { kind: "never" } },
  },
};

function setup(read: CalendarEventDto) {
  const api = {
    createCalendarEvent: vi.fn(async (calendar: number) => ({ calendar, uid: "new@norelly" })),
    getCalendarEvent: vi.fn(async () => read),
    updateCalendarEvent: vi.fn<
      (
        calendar: number,
        uid: string,
        target: number,
        draft: EventDraftDto,
        meeting?: MeetingDto | null,
        notice?: AttendeeNoticeDto | null,
      ) => Promise<{ calendar: number; uid: string }>
    >(async (_calendar, uid, target) => ({ calendar: target, uid })),
    deleteCalendarEvent: vi.fn<
      (calendar: number, uid: string, notice?: AttendeeNoticeDto | null) => Promise<void>
    >(async () => undefined),
    getCalendarOccurrence: vi.fn(async () => read),
    updateCalendarOccurrence: vi.fn(
      async (_calendar: number, uid: string, _choice: unknown, target: number) => ({
        calendar: target,
        uid,
      }),
    ),
    deleteCalendarOccurrence: vi.fn<
      (
        calendar: number,
        uid: string,
        choice: unknown,
        notice?: AttendeeNoticeDto | null,
      ) => Promise<void>
    >(async () => undefined),
    openExternal: vi.fn(async () => undefined),
  } satisfies EventEditorApi;
  const editor = new EventEditorState(api, {
    zone: () => "Europe/Paris",
    defaultCalendar: () => 2,
    onSaved: async () => undefined,
    meeting: {
      api: {
        parseRecipient: vi.fn(async (raw: string) => ({ name: "", address: raw })),
        suggestContacts: vi.fn(async () => []),
      },
      defaultSender: () => 7,
      locale: () => "fr",
    },
  });
  return { api, editor };
}

/** Attend que la question soit posée. */
async function asked(editor: EventEditorState): Promise<void> {
  await vi.waitFor(() => {
    expect(editor.notice.open).toBe(true);
  });
}

beforeEach(() => {
  setLocale("fr", { reload: false });
});

describe("modification d'une réunion organisée", () => {
  it("prévenir : la mise à jour et l'annulation partent avec l'enregistrement", async () => {
    const { editor, api } = setup(organized);
    await editor.show(2, "abc@norelly");
    editor.edit();
    editor.form.title = "Revue budget";
    const saved = editor.save();
    await asked(editor);
    expect(editor.notice.action).toBe("edit");
    editor.notice.answer("send");
    expect(await saved).toBe(true);
    const call = api.updateCalendarEvent.mock.calls[0] ?? [];
    expect(call[4]).toMatchObject({ account: 7 });
    expect(call[5]).toMatchObject({
      update_subject: "Mise à jour : Revue budget (lundi 7 décembre 2026, 10:00 – 11:00)",
      cancel_subject: "Annulé : Revue budget (lundi 7 décembre 2026, 10:00 – 11:00)",
    });
  });

  it("sans prévenir : enregistrée sans message", async () => {
    const { editor, api } = setup(organized);
    await editor.show(2, "abc@norelly");
    editor.edit();
    const saved = editor.save();
    await asked(editor);
    editor.notice.answer("skip");
    expect(await saved).toBe(true);
    expect(api.updateCalendarEvent.mock.calls[0]?.[5] ?? null).toBeNull();
  });

  it("question annulée : rien n'est enregistré, la saisie reste", async () => {
    const { editor, api } = setup(organized);
    await editor.show(2, "abc@norelly");
    editor.edit();
    const saved = editor.save();
    await asked(editor);
    editor.notice.cancel();
    expect(await saved).toBe(false);
    expect(api.updateCalendarEvent).not.toHaveBeenCalled();
    expect(editor.mode).toBe("edit");
  });

  it("événement ordinaire : pas de question", async () => {
    const { editor, api } = setup(plain);
    await editor.show(2, "abc@norelly");
    editor.edit();
    expect(await editor.save()).toBe(true);
    expect(editor.notice.open).toBe(false);
    expect(api.updateCalendarEvent).toHaveBeenCalledTimes(1);
  });

  it("occurrence : portée, puis la question", async () => {
    const { editor, api } = setup(occurrence);
    await editor.show(2, "abc@norelly", occurrence.occurrence);
    editor.edit();
    const saved = editor.save();
    await vi.waitFor(() => {
      expect(editor.scope.open).toBe(true);
    });
    editor.scope.confirm();
    await asked(editor);
    editor.notice.answer("send");
    expect(await saved).toBe(true);
    const call = api.updateCalendarOccurrence.mock.calls[0] as unknown[];
    expect(call[6]).toMatchObject({ update_subject: expect.stringMatching(/^Mise à jour/) });
  });
});

describe("suppression d'une réunion organisée", () => {
  it("la question tient lieu de confirmation ; prévenir envoie l'annulation", async () => {
    const { editor, api } = setup(organized);
    await editor.show(2, "abc@norelly");
    editor.askDelete();
    expect(editor.confirmingDelete).toBe(false);
    await asked(editor);
    expect(editor.notice.action).toBe("delete");
    editor.notice.answer("send");
    await vi.waitFor(() => {
      expect(api.deleteCalendarEvent).toHaveBeenCalled();
    });
    const call = api.deleteCalendarEvent.mock.calls[0] ?? [];
    expect(call[2]).toMatchObject({
      cancel_subject: "Annulé : Revue (lundi 7 décembre 2026, 10:00 – 11:00)",
      cancel_text: expect.stringMatching(/^Cette réunion est annulée\./),
    });
  });

  it("sans prévenir : supprimée sans message ; annulée : rien", async () => {
    const { editor, api } = setup(organized);
    await editor.show(2, "abc@norelly");
    const kept = editor.remove();
    await asked(editor);
    editor.notice.cancel();
    expect(await kept).toBe(false);
    expect(api.deleteCalendarEvent).not.toHaveBeenCalled();
    await editor.show(2, "abc@norelly");
    const removed = editor.remove();
    await asked(editor);
    editor.notice.answer("skip");
    expect(await removed).toBe(true);
    expect(api.deleteCalendarEvent.mock.calls[0]?.[2] ?? null).toBeNull();
  });

  it("occurrence : portée, puis la question", async () => {
    const { editor, api } = setup(occurrence);
    await editor.show(2, "abc@norelly", occurrence.occurrence);
    const removed = editor.remove();
    await vi.waitFor(() => {
      expect(editor.scope.open).toBe(true);
    });
    editor.scope.confirm();
    await asked(editor);
    editor.notice.answer("send");
    expect(await removed).toBe(true);
    const call = api.deleteCalendarOccurrence.mock.calls[0] ?? [];
    expect(call[3]).toMatchObject({ cancel_subject: expect.stringMatching(/^Annulé/) });
  });
});

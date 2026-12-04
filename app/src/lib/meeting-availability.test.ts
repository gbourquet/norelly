import { afterEach, describe, expect, it, vi } from "vitest";
import {
  AVAILABILITY_DAYS,
  MeetingAvailability,
  availabilityMail,
  busyBlocks,
  meetingMinutes,
  slotLabel,
  sourceNotice,
} from "./meeting-availability.svelte";
import type { AvailabilityDto } from "./ipc/api";
import type { EventForm } from "./event-editor.svelte";
import { emptyRepeat } from "./repeat";
import { setLocale } from "./paraglide/runtime.js";

function form(edit: Partial<EventForm> = {}): EventForm {
  return {
    title: "",
    calendar: 1,
    allDay: false,
    startDate: "2026-06-01",
    startTime: "10:00",
    endDate: "2026-06-01",
    endTime: "11:30",
    zone: "Europe/Paris",
    endZone: "Europe/Paris",
    location: "",
    description: "",
    conference: "",
    transparency: "busy",
    mail: null,
    repeat: emptyRepeat(),
    reminders: [],
    attendees: [{ name: "Ana", address: "ana@exemple.fr" }],
    sender: null,
    ...edit,
  };
}

const slot = (start: string, end: string) => ({ start, end });

function result(edit: Partial<AvailabilityDto> = {}): AvailabilityDto {
  return {
    own: [slot("2026-06-01T09:00:00", "2026-06-01T10:00:00")],
    own_incomplete: false,
    attendees: [
      {
        address: "ana@exemple.fr",
        busy: [slot("2026-06-01T13:00:00", "2026-06-01T14:30:00")],
      },
      { address: "zoe@exemple.fr", busy: null },
    ],
    source: "server",
    free: [],
    suggestions: [slot("2026-06-01T10:00:00", "2026-06-01T11:30:00")],
    ...edit,
  };
}

afterEach(() => setLocale("fr", { reload: false }));

describe("durée de la réunion", () => {
  it("vient du début et de la fin", () => {
    expect(meetingMinutes(form())).toBe(90);
    expect(meetingMinutes(form({ endDate: "2026-06-02", endTime: "10:00" }))).toBe(600);
  });

  it("une heure pour une journée entière ou une saisie incomplète", () => {
    expect(meetingMinutes(form({ allDay: true }))).toBe(60);
    expect(meetingMinutes(form({ endTime: "" }))).toBe(60);
    expect(meetingMinutes(form({ endTime: "09:00" }))).toBe(60);
  });

  it("au moins cinq minutes", () => {
    expect(meetingMinutes(form({ endTime: "10:02" }))).toBe(5);
  });
});

describe("bandeau d'un jour", () => {
  it("place les périodes occupées entre 8 h et 19 h", () => {
    const blocks = busyBlocks(
      [
        slot("2026-06-01T07:00:00", "2026-06-01T09:12:00"),
        slot("2026-06-01T13:30:00", "2026-06-01T14:00:00"),
        slot("2026-06-01T18:30:00", "2026-06-02T09:00:00"),
        slot("2026-06-02T10:00:00", "2026-06-02T11:00:00"),
      ],
      "2026-06-01",
    );
    const round = (n: number) => Math.round(n * 100) / 100;
    expect(blocks.map((b) => [round(b.left), round(b.width)])).toEqual([
      [0, round((72 / 660) * 100)],
      [round((330 / 660) * 100), round((30 / 660) * 100)],
      [round((630 / 660) * 100), round((30 / 660) * 100)],
    ]);
  });

  it("une période qui couvre plusieurs jours remplit le jour", () => {
    const blocks = busyBlocks([slot("2026-05-31T12:00:00", "2026-06-02T00:00:00")], "2026-06-01");
    expect(blocks).toMatchObject([{ left: 0, width: 100 }]);
  });
});

describe("textes", () => {
  it("libellé d'un créneau proposé", () => {
    const label = slotLabel(slot("2026-06-02T10:00:00", "2026-06-02T11:00:00"), "fr");
    expect(label).toContain("2 juin");
    expect(label).toContain("10:00");
    expect(label).toContain("11:00");
  });

  it("explique d'où viennent les disponibilités", () => {
    expect(sourceNotice("server")).toBeNull();
    expect(sourceNotice("no_attendee")).toBeNull();
    for (const source of ["not_linked", "not_supported", "unavailable"] as const) {
      expect(sourceNotice(source)).toMatch(/\S/);
    }
  });

  it("mail des disponibilités : un jour par ligne", () => {
    const mail = availabilityMail(
      [
        slot("2026-06-01T09:00:00", "2026-06-01T12:00:00"),
        slot("2026-06-01T14:00:00", "2026-06-01T18:00:00"),
        slot("2026-06-02T09:00:00", "2026-06-02T18:00:00"),
      ],
      "fr",
      "Europe/Paris",
    );
    expect(mail.subject).toMatch(/\S/);
    expect(mail.text).toContain("Europe/Paris");
    const lines = mail.text.split("\n");
    const monday = lines.find((l) => l.includes("1er juin"));
    expect(monday).toContain("9:00");
    expect(monday).toContain("12:00");
    expect(monday).toContain("14:00");
    expect(lines.filter((l) => l.includes("2 juin"))).toHaveLength(1);
    expect(lines.indexOf(monday ?? "")).toBeLessThan(
      lines.findIndex((l) => l.includes("2 juin")),
    );
  });

  it("mail des disponibilités sans moment libre", () => {
    const mail = availabilityMail([], "fr");
    expect(mail.text).toMatch(/\S/);
    expect(mail.text).not.toContain("juin");
  });
});

describe("disponibilités d'une réunion", () => {
  it("demande la semaine à partir du jour de la réunion", async () => {
    const calendarAvailability = vi.fn().mockResolvedValue(result());
    const state = new MeetingAvailability({ calendarAvailability }, () => "Europe/Paris");
    await state.load(form(), 3);
    expect(calendarAvailability).toHaveBeenCalledWith({
      first: { year: 2026, month: 6, day: 1 },
      days: AVAILABILITY_DAYS,
      zone: "Europe/Paris",
      minutes: 90,
      account: 3,
      attendees: ["ana@exemple.fr"],
      exclude: null,
    });
  });

  it("la réunion modifiée n'occupe pas son propre créneau", async () => {
    const calendarAvailability = vi.fn().mockResolvedValue(result());
    const state = new MeetingAvailability({ calendarAvailability }, () => "Europe/Paris");
    await state.load(form(), 3, "reunion@norelly");
    expect(calendarAvailability.mock.calls[0]?.[0]).toMatchObject({ exclude: "reunion@norelly" });
    expect(state.result?.suggestions).toHaveLength(1);
    expect(state.loading).toBe(false);
  });

  it("rangées : vous, puis chaque participant", async () => {
    const state = new MeetingAvailability(
      { calendarAvailability: vi.fn().mockResolvedValue(result()) },
      () => "Europe/Paris",
    );
    await state.load(form(), 3);
    const rows = state.rows("2026-06-01");
    expect(rows.map((r) => [r.label, r.known, r.blocks.length])).toEqual([
      [expect.stringMatching(/\S/), true, 1],
      ["ana@exemple.fr", true, 1],
      ["zoe@exemple.fr", false, 0],
    ]);
  });

  it("une réponse périmée est ignorée", async () => {
    let first: (value: AvailabilityDto) => void = () => {};
    const calendarAvailability = vi
      .fn()
      .mockImplementationOnce(() => new Promise((resolve) => (first = resolve)))
      .mockResolvedValueOnce(result({ suggestions: [] }));
    const state = new MeetingAvailability({ calendarAvailability }, () => "Europe/Paris");
    const stale = state.load(form(), 3);
    await state.load(form({ startDate: "2026-06-02" }), 3);
    first(result());
    await stale;
    expect(state.result?.suggestions).toEqual([]);
  });

  it("un échec est affiché", async () => {
    const state = new MeetingAvailability(
      { calendarAvailability: vi.fn().mockRejectedValue({ code: "storage", detail: "x" }) },
      () => "Europe/Paris",
    );
    await state.load(form(), 3);
    expect(state.error).toMatch(/\S/);
    expect(state.result).toBeNull();
  });

  it("date illisible : rien n'est demandé", async () => {
    const calendarAvailability = vi.fn();
    const state = new MeetingAvailability({ calendarAvailability }, () => "Europe/Paris");
    await state.load(form({ startDate: "" }), 3);
    expect(calendarAvailability).not.toHaveBeenCalled();
  });
});

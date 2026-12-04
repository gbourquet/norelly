// « Envoyer mes disponibilités » : les moments libres des prochains jours,
// lus par Rust dans l'agenda, écrits dans un nouveau message.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountDto } from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const calls = vi.hoisted(() => ({ availability: [] as unknown[], compose: [] as unknown[] }));

vi.mock("./ipc/api", () => ({
  IpcFailure: class extends Error {},
  api: {
    listCalendars: vi.fn(async () => []),
    calendarAvailability: vi.fn(async (request: unknown) => {
      calls.availability.push(request);
      return {
        own: [],
        own_incomplete: false,
        attendees: [],
        source: "no_attendee",
        free: [{ start: "2026-12-07T09:00:00", end: "2026-12-07T12:00:00" }],
        suggestions: [],
      };
    }),
    prepareCompose: vi.fn(async (account: number) => {
      calls.compose.push(account);
      return {
        id: null,
        account,
        to: [],
        cc: [],
        bcc: [],
        subject: "",
        html: "",
        in_reply_to: null,
        references: [],
        attachments: [],
      };
    }),
  },
}));

const { app, compose, mail, registerAppCommands, registry } = await import("./app.svelte");
const { calendarListActions } = await import("./visible-actions");

const account = { id: 4, address: "moi@exemple.fr" } as AccountDto;

let off: (() => void) | null = null;

beforeEach(() => {
  setLocale("fr", { reload: false });
  off = registerAppCommands();
  calls.availability = [];
  calls.compose = [];
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 7, 8, 0));
});

afterEach(() => {
  off?.();
  off = null;
  app.accounts = [];
  app.selectedAccountId = null;
  app.dialog = null;
  mail.notice = null;
  vi.useRealTimers();
});

describe("envoyer mes disponibilités", () => {
  it("ouvre un nouveau message avec les moments libres de la semaine", async () => {
    app.accounts = [account];
    await registry.execute("calendar.send-availability", app.context());
    expect(calls.availability).toEqual([
      expect.objectContaining({
        first: { year: 2026, month: 12, day: 7 },
        days: 7,
        account: 4,
        attendees: [],
        exclude: null,
      }),
    ]);
    expect(calls.compose).toEqual([4]);
    expect(app.dialog).toBe("compose");
    expect(compose.draft?.subject).toBe("Mes disponibilités");
    expect(compose.draft?.html).toContain("7 décembre");
    expect(compose.draft?.html).toContain("9:00");
  });

  it("sans compte : un message l'explique", async () => {
    await registry.execute("calendar.send-availability", app.context());
    expect(calls.availability).toEqual([]);
    expect(mail.notice?.text).toMatch(/compte/);
  });

  it("proposé à la souris sous la liste des agendas", () => {
    const { primary, more } = calendarListActions();
    expect([...primary, ...more].map((a) => a.command)).toContain("calendar.send-availability");
  });
});

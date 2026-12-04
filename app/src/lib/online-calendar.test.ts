import { describe, expect, it, vi } from "vitest";
import type {
  OnlineCalendarChoiceDto,
  OnlineCalendarSearchDto,
  OnlineCalendarStatus,
} from "./ipc/api";
import { IpcFailure } from "./errors";
import {
  OnlineCalendarState,
  syncAllOnline,
  type OnlineCalendarApi,
} from "./online-calendar.svelte";

const none: OnlineCalendarStatus = { account: 1, link: null, last_sync: null, syncing: false };
const linked: OnlineCalendarStatus = {
  account: 1,
  link: {
    server: "https://dav.example.com/",
    username: "alice@example.com",
    calendars: [10, 11],
    read_only: [11],
    task_lists: [],
    read_only_task_lists: [],
  },
  last_sync: null,
  syncing: false,
};
const synced: OnlineCalendarStatus = {
  ...linked,
  last_sync: { at: 1_700_000_000, report: { pulled: 2, pushed: 1, skipped: 0 }, failure: null },
};
const choices: OnlineCalendarChoiceDto[] = [
  {
    url: "https://dav.example.com/cal/home/",
    name: "Maison",
    color: null,
    writable: true,
    default: true,
  },
  {
    url: "https://dav.example.com/cal/holidays/",
    name: "Fériés",
    color: null,
    writable: false,
    default: false,
  },
];

const lists: OnlineCalendarChoiceDto[] = [
  {
    url: "https://dav.example.com/cal/home/",
    name: "Maison",
    color: null,
    writable: true,
    default: false,
  },
  {
    url: "https://dav.example.com/cal/courses/",
    name: "Courses",
    color: null,
    writable: false,
    default: false,
  },
];

function fakeApi(start: OnlineCalendarStatus = none, oauth = false) {
  let status = start;
  const api = {
    proposeOnlineCalendar: vi.fn(async () => ({
      server: "example.com",
      username: "alice@example.com",
      oauth,
    })),
    onlineCalendarStatus: vi.fn(async () => status),
    findOnlineCalendars: vi.fn(async (): Promise<OnlineCalendarSearchDto> => ({
      confirm_host: null,
      confirm_step: null,
      calendars: choices,
      task_lists: lists,
    })),
    confirmOnlineCalendarHost: vi.fn(async (): Promise<OnlineCalendarSearchDto> => ({
      confirm_host: null,
      confirm_step: null,
      calendars: choices,
      task_lists: lists,
    })),
    skipOnlineCalendarHost: vi.fn(async (): Promise<OnlineCalendarSearchDto> => ({
      confirm_host: null,
      confirm_step: null,
      calendars: choices,
      task_lists: lists,
    })),
    forgetOnlineCalendarSearch: vi.fn(async () => null),
    linkOnlineCalendars: vi.fn(async () => {
      status = linked;
      return linked;
    }),
    syncOnlineCalendar: vi.fn(async () => {
      status = synced;
      return { pulled: 2, pushed: 1, skipped: 0 };
    }),
    unlinkOnlineCalendar: vi.fn(async () => {
      status = none;
      return null;
    }),
  } satisfies OnlineCalendarApi;
  return api;
}

describe("agenda en ligne d'un compte", () => {
  it("s'ouvre sur l'adresse et l'identifiant déduits du compte, même mot de passe coché", async () => {
    const api = fakeApi();
    const state = new OnlineCalendarState(api);
    await state.open(1);
    expect(api.proposeOnlineCalendar).toHaveBeenCalledWith(1);
    expect(state.server).toBe("example.com");
    expect(state.username).toBe("alice@example.com");
    expect(state.sameAsMail).toBe(true);
    expect(state.linked).toBe(false);
    expect(state.canSearch).toBe(true);
  });

  it("un compte sans mot de passe de courrier demande un mot de passe", async () => {
    const state = new OnlineCalendarState(fakeApi(none, true));
    await state.open(1);
    // Compte connecté par son fournisseur : la case n'est pas proposée.
    expect(state.oauth).toBe(true);
    expect(state.sameAsMail).toBe(false);
    expect(state.canSearch).toBe(false);
    state.password = "mot de passe d'application";
    expect(state.canSearch).toBe(true);
  });

  it("cherche les agendas, tous cochés, puis relie ceux choisis", async () => {
    const api = fakeApi();
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    expect(api.findOnlineCalendars).toHaveBeenCalledWith(
      1,
      "example.com",
      "alice@example.com",
      true,
      "",
    );
    expect(state.choices).toEqual(choices);
    expect(state.chosen).toEqual(choices.map((c) => c.url));
    state.toggle(choices[1]?.url ?? "");
    expect(state.chosen).toEqual([choices[0]?.url]);
    expect(await state.link("Agenda en ligne", "Tâches")).toBe(true);
    expect(api.linkOnlineCalendars).toHaveBeenCalledWith(
      1,
      [choices[0]?.url],
      "Agenda en ligne",
      lists.map((l) => l.url),
      "Tâches",
    );
    expect(state.linked).toBe(true);
    expect(state.choices).toBeNull();
    expect(state.password).toBe("");
  });

  it("un hôte qui demande le mot de passe est montré ; confirmé, ses agendas sont proposés", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockResolvedValueOnce({
      confirm_host: "example.com",
      confirm_step: "4",
      calendars: [],
      task_lists: [],
    });
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    expect(state.hostToConfirm).toBe("example.com");
    expect(state.choices).toBeNull();
    expect(state.canSearch).toBe(false);
    await state.confirmHost();
    // L'étape et l'hôte montrés accompagnent la confirmation, seulement
    // pour que Rust les compare à ceux qu'il a gardés.
    expect(api.confirmOnlineCalendarHost).toHaveBeenCalledWith(1, "4", "example.com");
    expect(state.hostToConfirm).toBeNull();
    expect(state.choices).toEqual(choices);
    expect(state.chosen).toEqual(choices.map((c) => c.url));
  });

  it("hôte refusé : la recherche continue avec l'adresse suivante, rien n'est envoyé", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockResolvedValueOnce({
      confirm_host: "example.com",
      confirm_step: "4",
      calendars: [],
      task_lists: [],
    });
    api.skipOnlineCalendarHost.mockResolvedValueOnce({
      confirm_host: "dav.evil.net",
      confirm_step: "5",
      calendars: [],
      task_lists: [],
    });
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    await state.declineHost();
    expect(api.skipOnlineCalendarHost).toHaveBeenCalledWith(1, "4", "example.com");
    expect(api.confirmOnlineCalendarHost).not.toHaveBeenCalled();
    expect(api.forgetOnlineCalendarSearch).not.toHaveBeenCalled();
    // Hôte suivant à confirmer.
    expect(state.hostToConfirm).toBe("dav.evil.net");
    await state.declineHost();
    expect(api.skipOnlineCalendarHost).toHaveBeenLastCalledWith(1, "5", "dav.evil.net");
    // Puis un serveur qui reçoit le mot de passe sans question.
    expect(state.hostToConfirm).toBeNull();
    expect(state.choices).toEqual(choices);
  });

  it("hôte refusé sans autre adresse : l'échec est montré, une nouvelle recherche est possible", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockResolvedValueOnce({
      confirm_host: "dav.evil.net",
      confirm_step: "4",
      calendars: [],
      task_lists: [],
    });
    api.skipOnlineCalendarHost.mockRejectedValueOnce({ code: "online_calendar_not_found" });
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    await state.declineHost();
    expect(state.error).not.toBeNull();
    expect(state.hostToConfirm).toBeNull();
    expect(state.choices).toBeNull();
    expect(state.canSearch).toBe(true);
  });

  it("réponse refusée comme expirée : la recherche gardée par Rust est oubliée", async () => {
    for (const answer of ["confirmHost", "declineHost"] as const) {
      const api = fakeApi();
      api.findOnlineCalendars.mockResolvedValueOnce({
        confirm_host: "example.com",
        confirm_step: "4",
        calendars: [],
        task_lists: [],
      });
      const expired = new IpcFailure("online_calendar_search_expired");
      api.confirmOnlineCalendarHost.mockRejectedValueOnce(expired);
      api.skipOnlineCalendarHost.mockRejectedValueOnce(expired);
      const state = new OnlineCalendarState(api);
      await state.open(1);
      await state.search();
      await state[answer]();
      expect(state.error).not.toBeNull();
      expect(state.hostToConfirm).toBeNull();
      expect(api.forgetOnlineCalendarSearch).toHaveBeenCalledWith(1);
    }
  });

  it("réponse expirée arrivée après l'ouverture d'un autre compte : seul le compte répondu est oublié", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockResolvedValueOnce({
      confirm_host: "example.com",
      confirm_step: "4",
      calendars: [],
      task_lists: [],
    });
    let reject: (e: unknown) => void = () => {};
    api.confirmOnlineCalendarHost.mockImplementationOnce(
      () =>
        new Promise<OnlineCalendarSearchDto>((_, r) => {
          reject = r;
        }),
    );
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    const answering = state.confirmHost();
    // La fenêtre passe au compte 2 pendant l'attente de la réponse.
    await state.open(2);
    reject(new IpcFailure("online_calendar_search_expired"));
    await answering;
    expect(api.forgetOnlineCalendarSearch).toHaveBeenCalledWith(1);
    expect(api.forgetOnlineCalendarSearch).not.toHaveBeenCalledWith(2);
    // La fenêtre du compte 2 ne montre pas l'échec du compte 1.
    expect(state.error).toBeNull();
  });

  it("résultat d'une recherche arrivé après l'ouverture d'un autre compte : ignoré", async () => {
    for (const outcome of ["found", "host", "failed"] as const) {
      const api = fakeApi();
      let settle: (found: OnlineCalendarSearchDto | Error) => void = () => {};
      api.findOnlineCalendars.mockImplementationOnce(
        () =>
          new Promise<OnlineCalendarSearchDto>((resolve, reject) => {
            settle = (v) => (v instanceof Error ? reject(v) : resolve(v));
          }),
      );
      const state = new OnlineCalendarState(api);
      await state.open(1);
      const searching = state.search();
      await state.open(2);
      // Le compte 2 a sa propre recherche en cours, montrant un hôte.
      api.findOnlineCalendars.mockImplementationOnce(() => new Promise(() => {}));
      void state.search();
      expect(state.busy).toBe(true);
      settle(
        outcome === "found"
          ? { confirm_host: null, confirm_step: null, calendars: choices, task_lists: [] }
          : outcome === "host"
            ? { confirm_host: "dav.evil.net", confirm_step: "9", calendars: [], task_lists: [] }
            : new IpcFailure("online_calendar_unauthorized"),
      );
      await searching;
      expect(state.account).toBe(2);
      expect(state.choices).toBeNull();
      expect(state.hostToConfirm).toBeNull();
      expect(state.error).toBeNull();
      expect(state.busy).toBe(true);
    }
  });

  it("réponse à un hôte arrivée après l'ouverture d'un autre compte : ignorée", async () => {
    for (const outcome of ["found", "failed"] as const) {
      const api = fakeApi();
      api.findOnlineCalendars.mockResolvedValue({
        confirm_host: "example.com",
        confirm_step: "4",
        calendars: [],
        task_lists: [],
      });
      let settle: (found: OnlineCalendarSearchDto | Error) => void = () => {};
      api.confirmOnlineCalendarHost.mockImplementationOnce(
        () =>
          new Promise<OnlineCalendarSearchDto>((resolve, reject) => {
            settle = (v) => (v instanceof Error ? reject(v) : resolve(v));
          }),
      );
      const state = new OnlineCalendarState(api);
      await state.open(1);
      await state.search();
      const answering = state.confirmHost();
      await state.open(2);
      // Le compte 2 montre son propre hôte à confirmer.
      await state.search();
      expect(state.hostToConfirm).toBe("example.com");
      settle(
        outcome === "found"
          ? { confirm_host: null, confirm_step: null, calendars: choices, task_lists: [] }
          : new IpcFailure("online_calendar_unauthorized"),
      );
      await answering;
      expect(state.hostToConfirm).toBe("example.com");
      expect(state.choices).toBeNull();
      expect(state.error).toBeNull();
      expect(api.forgetOnlineCalendarSearch).not.toHaveBeenCalled();
    }
  });

  it("résultat d'une recherche arrivé après une réouverture du même compte (A → B → A) : ignoré", async () => {
    for (const outcome of ["found", "failed"] as const) {
      const api = fakeApi();
      let settle: (found: OnlineCalendarSearchDto | Error) => void = () => {};
      api.findOnlineCalendars.mockImplementationOnce(
        () =>
          new Promise<OnlineCalendarSearchDto>((resolve, reject) => {
            settle = (v) => (v instanceof Error ? reject(v) : resolve(v));
          }),
      );
      const state = new OnlineCalendarState(api);
      await state.open(1);
      const searching = state.search();
      await state.open(2);
      await state.open(1);
      // La nouvelle fenêtre du compte 1 a sa propre recherche en cours.
      api.findOnlineCalendars.mockImplementationOnce(() => new Promise(() => {}));
      void state.search();
      expect(state.busy).toBe(true);
      settle(
        outcome === "found"
          ? { confirm_host: null, confirm_step: null, calendars: choices, task_lists: [] }
          : new IpcFailure("online_calendar_unauthorized"),
      );
      await searching;
      expect(state.account).toBe(1);
      expect(state.choices).toBeNull();
      expect(state.error).toBeNull();
      expect(state.busy).toBe(true);
    }
  });

  it("réponse à un hôte arrivée après une réouverture du même compte (A → B → A) : ignorée", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockResolvedValue({
      confirm_host: "example.com",
      confirm_step: "4",
      calendars: [],
      task_lists: [],
    });
    let settle: (found: OnlineCalendarSearchDto) => void = () => {};
    api.confirmOnlineCalendarHost.mockImplementationOnce(
      () =>
        new Promise<OnlineCalendarSearchDto>((resolve) => {
          settle = resolve;
        }),
    );
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    const answering = state.confirmHost();
    await state.open(2);
    await state.open(1);
    await state.search();
    expect(state.hostToConfirm).toBe("example.com");
    settle({ confirm_host: null, confirm_step: null, calendars: choices, task_lists: [] });
    await answering;
    expect(state.hostToConfirm).toBe("example.com");
    expect(state.choices).toBeNull();
  });

  it("liaison, synchronisation ou déliaison achevée après un changement de compte : la fenêtre n'en est pas touchée", async () => {
    for (const action of ["link", "sync", "unlink"] as const) {
      const api = fakeApi(linked);
      let settle: (failure: Error | null) => void = () => {};
      const pending = <T>(value: T) =>
        new Promise<T>((resolve, reject) => {
          settle = (failure) => (failure === null ? resolve(value) : reject(failure));
        });
      api.linkOnlineCalendars.mockImplementationOnce(() => pending(linked));
      api.syncOnlineCalendar.mockImplementationOnce(() =>
        pending({ pulled: 2, pushed: 1, skipped: 0 }),
      );
      api.unlinkOnlineCalendar.mockImplementationOnce(() => pending(null));
      const state = new OnlineCalendarState(api);
      await state.open(1);
      await state.search();
      const running =
        action === "link"
          ? state.link("Agenda", "Tâches")
          : action === "sync"
            ? state.sync()
            : state.unlink();
      // La fenêtre passe au compte 2 (non relié) pendant l'attente.
      api.onlineCalendarStatus.mockResolvedValue({ ...none, account: 2 });
      await state.open(2);
      // Le compte 2 a sa propre opération en cours.
      api.findOnlineCalendars.mockImplementationOnce(() => new Promise(() => {}));
      void state.search();
      expect(state.busy).toBe(true);
      settle(new IpcFailure("online_calendar_unauthorized"));
      const result = await running;
      expect(state.account).toBe(2);
      expect(state.status?.account).toBe(2);
      expect(state.error).toBeNull();
      expect(state.busy).toBe(true);
      if (action === "link") expect(result).toBe(false);
      if (action === "sync") expect(result).toBeNull();
    }
  });

  it("succès d'une liaison achevée après un changement de compte : ni l'état ni la saisie du nouveau compte ne changent", async () => {
    const api = fakeApi();
    let settle: () => void = () => {};
    api.linkOnlineCalendars.mockImplementationOnce(
      () =>
        new Promise<OnlineCalendarStatus>((resolve) => {
          settle = () => resolve(linked);
        }),
    );
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    const linking = state.link("Agenda", "Tâches");
    api.onlineCalendarStatus.mockResolvedValue({ ...none, account: 2 });
    await state.open(2);
    await state.search();
    expect(state.choices).toEqual(choices);
    settle();
    expect(await linking).toBe(false);
    expect(state.status?.account).toBe(2);
    expect(state.linked).toBe(false);
    expect(state.choices).toEqual(choices);
    expect(state.busy).toBe(false);
  });

  it("autre échec d'une réponse : rien à oublier, Rust a déjà fini la recherche", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockResolvedValueOnce({
      confirm_host: "example.com",
      confirm_step: "4",
      calendars: [],
      task_lists: [],
    });
    api.confirmOnlineCalendarHost.mockRejectedValueOnce(
      new IpcFailure("online_calendar_unauthorized"),
    );
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    await state.confirmHost();
    expect(state.error).not.toBeNull();
    expect(api.forgetOnlineCalendarSearch).not.toHaveBeenCalled();
  });

  it("adresse modifiée : l'hôte à confirmer ne vaut plus", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockResolvedValueOnce({
      confirm_host: "example.com",
      confirm_step: "4",
      calendars: [],
      task_lists: [],
    });
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    state.edited();
    expect(state.hostToConfirm).toBeNull();
  });

  it("rien de coché : la liaison n'est pas proposée", async () => {
    const state = new OnlineCalendarState(fakeApi());
    await state.open(1);
    await state.search();
    for (const c of choices) state.toggle(c.url);
    expect(state.canLink).toBe(true);
    for (const l of lists) state.toggleList(l.url);
    expect(state.canLink).toBe(false);
  });

  it("propose les listes de tâches à côté des agendas, toutes cochées ; des listes seules se relient", async () => {
    const api = fakeApi();
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    expect(state.listChoices).toEqual(lists);
    expect(state.chosenLists).toEqual(lists.map((l) => l.url));
    for (const c of choices) state.toggle(c.url);
    state.toggleList(lists[0]?.url ?? "");
    expect(state.chosenLists).toEqual([lists[1]?.url]);
    // Une même adresse cochée comme agenda ne touche pas la liste.
    expect(state.chosen).toEqual([]);
    expect(await state.link("Agenda", "Tâches")).toBe(true);
    expect(api.linkOnlineCalendars).toHaveBeenCalledWith(
      1,
      [],
      "Agenda",
      [lists[1]?.url],
      "Tâches",
    );
    expect(state.listChoices).toBeNull();
    expect(state.chosenLists).toEqual([]);
  });

  it("adresse modifiée : les agendas trouvés ne valent plus", async () => {
    const state = new OnlineCalendarState(fakeApi());
    await state.open(1);
    await state.search();
    state.edited();
    expect(state.choices).toBeNull();
    expect(state.chosen).toEqual([]);
    expect(state.listChoices).toBeNull();
    expect(state.chosenLists).toEqual([]);
  });

  it("montre l'erreur d'une recherche refusée sans perdre la saisie", async () => {
    const api = fakeApi();
    api.findOnlineCalendars.mockRejectedValueOnce(new IpcFailure("online_calendar_unauthorized"));
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    expect(state.error).toBe("Identifiant ou mot de passe refusé par le serveur de l'agenda.");
    expect(state.choices).toBeNull();
    expect(state.server).toBe("example.com");
    expect(state.busy).toBe(false);
  });

  it("synchronise maintenant puis relit l'état", async () => {
    const api = fakeApi(linked);
    const state = new OnlineCalendarState(api);
    await state.open(1);
    expect(await state.sync()).toEqual({ pulled: 2, pushed: 1, skipped: 0 });
    expect(state.status).toEqual(synced);
    api.syncOnlineCalendar.mockRejectedValueOnce(new IpcFailure("online_calendar_unreachable"));
    expect(await state.sync()).toBeNull();
    expect(state.error).not.toBeNull();
  });

  it("synchronisation faite en arrière-plan : l'état est relu, la saisie gardée", async () => {
    const api = fakeApi(linked);
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await api.syncOnlineCalendar();
    await state.refresh();
    expect(state.status).toEqual(synced);
    expect(api.proposeOnlineCalendar).toHaveBeenCalledOnce();
  });

  it("délie l'agenda en ligne", async () => {
    const api = fakeApi(linked);
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.unlink();
    expect(api.unlinkOnlineCalendar).toHaveBeenCalledWith(1);
    expect(state.linked).toBe(false);
  });

  it("« Synchroniser maintenant » de l'agenda : chaque compte relié, bilans cumulés", async () => {
    const api = {
      onlineCalendarStatus: vi.fn(async (account: number) =>
        account === 2 ? { ...none, account: 2 } : { ...linked, account },
      ),
      syncOnlineCalendar: vi.fn(async () => ({ pulled: 2, pushed: 1, skipped: 1 })),
    };
    expect(await syncAllOnline(api, [1, 2, 3])).toEqual({ pulled: 4, pushed: 2, skipped: 2 });
    expect(api.syncOnlineCalendar).toHaveBeenCalledTimes(2);
    expect(api.syncOnlineCalendar).not.toHaveBeenCalledWith(2);
    // Aucun compte relié : rien à synchroniser.
    expect(await syncAllOnline(api, [2])).toBeNull();
    // Un échec n'empêche pas les autres comptes, puis il est signalé.
    api.syncOnlineCalendar.mockRejectedValueOnce(new IpcFailure("online_calendar_unreachable"));
    await expect(syncAllOnline(api, [1, 3])).rejects.toBeInstanceOf(IpcFailure);
    expect(api.syncOnlineCalendar).toHaveBeenCalledTimes(4);
  });

  it("fermée : le mot de passe saisi et la recherche gardée par Rust sont oubliés", async () => {
    const api = fakeApi();
    const state = new OnlineCalendarState(api);
    await state.open(1);
    await state.search();
    state.password = "secret";
    state.close();
    expect(state.password).toBe("");
    expect(api.forgetOnlineCalendarSearch).toHaveBeenCalledWith(1);
  });
});

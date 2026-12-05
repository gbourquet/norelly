import { describe, expect, it, vi } from "vitest";
import type {
  RepeatDto,
  RepeatInputDto,
  SubtaskGroupDto,
  TaskDraftDto,
  TaskDto,
  TaskFilterDto,
  TaskListDto,
  TaskOrderDto,
  TaskPriorityDto,
} from "./ipc/api";
import { IpcFailure } from "./errors";
import {
  TASK_PAGE,
  TaskReminders,
  TasksState,
  dueFields,
  dueOf,
  dueText,
  priorityText,
  type TasksApi,
} from "./tasks.svelte";

/** Élément `i` de `items`, qui doit exister. */
function nth<T>(items: readonly T[], i: number): T {
  const item = items[i];
  if (item === undefined) throw new Error(`élément ${i} absent`);
  return item;
}

/** Liste choisie, qui doit exister. */
function chosen(state: TasksState): TaskListDto {
  const list = state.selected;
  if (list === null) throw new Error("aucune liste choisie");
  return list;
}

/** Répétition d'une tâche d'après la saisie (`keep` : celle de `kept`). */
function repeatOf(input: RepeatInputDto, kept: RepeatDto): RepeatDto {
  if (input.kind === "keep") return kept;
  return input.kind === "simple" ? { kind: "simple", repeat: input.repeat } : { kind: "never" };
}

/** Faux stockage des tâches, en mémoire, qui suit les règles de Rust
 * (liste par défaut unique, nom libre, tâches faites lues à part ; une
 * tâche répétée cochée avance d'un jour, son occurrence faite ajoutée). */
function fakeApi() {
  let lists: TaskListDto[] = [];
  let tasks: TaskDto[] = [];
  /** Tâche du premier niveau de chaque sous-tâche (un seul niveau). */
  const parents = new Map<number, number>();
  let nextId = 1;
  const below = (id: number) => tasks.filter((t) => parents.get(t.id) === id);
  const group = (parent: TaskDto): SubtaskGroupDto[] => {
    const items = below(parent.id);
    if (items.length === 0) return [];
    return [
      {
        parent: parent.id,
        done: items.filter((t) => t.done).length,
        total: items.length,
        items: items.map((task) => ({ task, below: 0 })),
        hidden: 0,
      },
    ];
  };
  const newTask = (list: number, draft: TaskDraftDto): TaskDto => {
    if (draft.title.trim() === "") throw new IpcFailure("invalid_input", "task_title", null);
    const task: TaskDto = {
      id: nextId++,
      list,
      title: draft.title.trim(),
      notes: draft.notes,
      notes_truncated: false,
      due: draft.due ?? null,
      done: false,
      mail: draft.mail ?? null,
      priority: null,
      in_process: false,
      reminders: draft.reminders ?? [],
      repeat: repeatOf(draft.repeat, { kind: "never" }),
    };
    tasks.push(task);
    return task;
  };
  const counts = () =>
    lists.map((l) => ({
      ...l,
      open: tasks.filter((t) => t.list === l.id && !t.done).length,
      done: tasks.filter((t) => t.list === l.id && t.done).length,
    }));
  const find = (id: number) => {
    const task = tasks.find((t) => t.id === id);
    if (task === undefined) throw new IpcFailure("not_found", "task", null);
    return task;
  };
  const taken = (name: string, except: number | null) =>
    lists.some((l) => l.id !== except && l.name.toLowerCase() === name.trim().toLowerCase());
  const api = {
    listTaskLists: vi.fn(async () => counts()),
    ensureDefaultTaskList: vi.fn(async (name: string) => {
      if (lists.some((l) => l.default)) return false;
      lists.push({ id: nextId++, name, default: true, open: 0, done: 0, read_only: false });
      return true;
    }),
    createTaskList: vi.fn(async (name: string) => {
      if (taken(name, null)) throw new IpcFailure("task_list_exists", "task_list_name", null);
      const list = {
        id: nextId++,
        name: name.trim(),
        default: false,
        open: 0,
        done: 0,
        read_only: false,
      };
      lists.push(list);
      return list;
    }),
    renameTaskList: vi.fn(async (id: number, name: string) => {
      if (taken(name, id)) throw new IpcFailure("task_list_exists", "task_list_name", null);
      lists = lists.map((l) => (l.id === id ? { ...l, name: name.trim() } : l));
    }),
    deleteTaskList: vi.fn(async (id: number) => {
      const count = tasks.filter((t) => t.list === id).length;
      lists = lists.filter((l) => l.id !== id);
      tasks = tasks.filter((t) => t.list !== id);
      return count;
    }),
    listTasks: vi.fn(
      async (list: number, done: boolean, after: number | null, limit: number, zone: string) => {
        void zone;
        const all = tasks.filter(
          (t) => t.list === list && t.done === done && t.id > (after ?? 0) && !parents.has(t.id),
        );
        const page = all.slice(0, limit);
        return {
          tasks: page,
          next: all.length > limit ? (page.at(-1)?.id ?? null) : null,
          subtasks: page.flatMap(group),
        };
      },
    ),
    createTask: vi.fn(async (list: number, draft: TaskDraftDto, zone: string) => {
      void zone;
      return newTask(list, draft);
    }),
    createSubtask: vi.fn(async (parent: number, draft: TaskDraftDto, zone: string) => {
      void zone;
      const root = parents.get(parent) ?? find(parent).id;
      const task = newTask(find(root).list, draft);
      parents.set(task.id, root);
      return task;
    }),
    completeTaskWithSubtasks: vi.fn(async (id: number, zone: string) => {
      void zone;
      find(id);
      const open = below(id).filter((t) => !t.done).length;
      tasks = tasks.map((t) =>
        t.id === id || parents.get(t.id) === id ? { ...t, done: true } : t,
      );
      return open;
    }),
    updateTask: vi.fn(async (id: number, draft: TaskDraftDto, zone: string) => {
      void zone;
      if (draft.title.trim() === "") throw new IpcFailure("invalid_input", "task_title", null);
      const task = { ...find(id), title: draft.title.trim(), notes: draft.notes };
      task.due = draft.due ?? null;
      task.reminders = draft.reminders ?? task.reminders;
      task.repeat = repeatOf(draft.repeat, task.repeat);
      tasks = tasks.map((t) => (t.id === id ? task : t));
      return task;
    }),
    setTaskDone: vi.fn(async (id: number, done: boolean, zone: string) => {
      void zone;
      const current = find(id);
      if (done && current.repeat.kind !== "never" && current.due?.kind === "day") {
        const { year, month, day } = current.due.date;
        const next = {
          ...current,
          due: { kind: "day" as const, date: { year, month, day: day + 1 } },
        };
        // Ses sous-tâches sont remises à faire ; l'occurrence faite n'en a
        // pas.
        tasks = tasks.map((t) =>
          t.id === id ? next : parents.get(t.id) === id ? { ...t, done: false } : t,
        );
        tasks.push({ ...current, id: nextId++, done: true, repeat: { kind: "never" } });
        return next;
      }
      const task = { ...current, done, in_process: false };
      tasks = tasks.map((t) => (t.id === id ? task : t));
      return task;
    }),
    setTaskPriority: vi.fn(async (id: number, priority: TaskPriorityDto | null, zone: string) => {
      void zone;
      const task = { ...find(id), priority };
      tasks = tasks.map((t) => (t.id === id ? task : t));
      return task;
    }),
    setTaskInProcess: vi.fn(async (id: number, on: boolean, zone: string) => {
      void zone;
      const task = { ...find(id), in_process: on, done: on ? false : find(id).done };
      tasks = tasks.map((t) => (t.id === id ? task : t));
      return task;
    }),
    // Vue simplifiée : à faire, faites ou toutes ; ordre d'ajout ou de
    // priorité ; curseur opaque : rang de la tâche suivante.
    viewTasks: vi.fn(
      async (
        list: number,
        filter: TaskFilterDto,
        order: TaskOrderDto,
        after: string | null,
        limit: number,
        zone: string,
      ) => {
        void zone;
        const levels = { high: 1, normal: 5, low: 9 };
        const rank = (t: TaskDto) => (t.priority === null ? 10 : levels[t.priority]);
        const kept = tasks.filter(
          (t) =>
            t.list === list &&
            !parents.has(t.id) &&
            (filter === "all" || t.done === (filter === "done")),
        );
        if (order === "priority") kept.sort((a, b) => rank(a) - rank(b) || a.id - b.id);
        const from = after === null ? 0 : Number(after);
        const page = kept.slice(from, from + limit);
        return {
          tasks: page,
          next: kept.length > from + limit ? String(from + limit) : null,
          subtasks: page.flatMap(group),
        };
      },
    ),
    deleteTask: vi.fn(async (id: number) => {
      const before = tasks.length;
      tasks = tasks.filter((t) => t.id !== id && parents.get(t.id) !== id);
      return tasks.length < before;
    }),
  } satisfies TasksApi;
  return api;
}

async function opened(api = fakeApi()) {
  const state = new TasksState(api, { zone: () => "Europe/Paris" });
  await state.show("Mes tâches");
  return { api, state };
}

describe("tâches", () => {
  it("crée « Mes tâches » au premier affichage et la sélectionne", async () => {
    const { api, state } = await opened();
    expect(api.ensureDefaultTaskList).toHaveBeenCalledWith("Mes tâches");
    expect(state.lists.map((l) => l.name)).toEqual(["Mes tâches"]);
    expect(state.selected?.default).toBe(true);
    expect(state.open).toEqual([]);
    // Deuxième affichage : rien n'est recréé, la sélection reste.
    await state.show("Mes tâches");
    expect(state.lists).toHaveLength(1);
  });

  it("ajoute une tâche en tapant son titre ; un titre vide n'ajoute rien", async () => {
    const { api, state } = await opened();
    expect(await state.add("   ")).toBe(false);
    expect(api.createTask).not.toHaveBeenCalled();
    expect(await state.add(" Acheter du pain ")).toBe(true);
    expect(api.createTask).toHaveBeenCalledWith(
      state.selected?.id,
      {
        title: "Acheter du pain",
        notes: "",
        due: null,
        mail: null,
        reminders: null,
        repeat: { kind: "never" },
      },
      "Europe/Paris",
    );
    expect(state.open.map((t) => t.title)).toEqual(["Acheter du pain"]);
    expect(state.selected?.open).toBe(1);
  });

  it("cocher range la tâche dans les tâches faites, décocher la ramène", async () => {
    const { state } = await opened();
    await state.add("Pain");
    await state.add("Lait");
    await state.setDone(nth(state.open, 0), true);
    expect(state.open.map((t) => t.title)).toEqual(["Lait"]);
    expect(state.selected?.done).toBe(1);
    // Les tâches faites se consultent en dépliant leur section.
    expect(state.showDone).toBe(false);
    await state.toggleDone();
    expect(state.done.map((t) => t.title)).toEqual(["Pain"]);
    await state.setDone(nth(state.done, 0), false);
    expect(state.done).toEqual([]);
    // Rangée à sa place, dans l'ordre d'ajout.
    expect(state.open.map((t) => t.title)).toEqual(["Pain", "Lait"]);
  });

  it("plus aucune tâche faite : la section se replie, sans bouton pour la replier", async () => {
    const { state } = await opened();
    await state.add("Pain");
    await state.add("Lait");
    await state.setDone(nth(state.open, 0), true);
    await state.toggleDone();
    expect(state.showDone).toBe(true);
    // La dernière tâche faite décochée : « Masquer les tâches faites »
    // disparaît avec elles, la section est repliée.
    await state.setDone(nth(state.done, 0), false);
    expect(state.selected?.done).toBe(0);
    expect(state.showDone).toBe(false);
    // La prochaine tâche cochée attend dans la section repliée.
    await state.setDone(nth(state.open, 1), true);
    expect(state.done).toEqual([]);
    expect(state.open.map((t) => t.title)).toEqual(["Pain"]);
  });

  it("plus aucune tâche faite après une suppression : la section se replie", async () => {
    const { state } = await opened();
    await state.add("Pain");
    await state.setDone(nth(state.open, 0), true);
    await state.toggleDone();
    await state.remove(nth(state.done, 0));
    expect(state.showDone).toBe(false);
  });

  it("cocher une tâche répétée la garde à faire, à l'échéance suivante", async () => {
    const { state } = await opened();
    await state.add("Poubelles");
    await state.toggleDone();
    const due = { kind: "day" as const, date: { year: 2025, month: 6, day: 10 } };
    const repeat: RepeatInputDto = {
      kind: "simple",
      repeat: { frequency: "daily", interval: 1, weekdays: [], end: { kind: "never" } },
    };
    const task = nth(state.open, 0);
    expect(
      await state.save(task.id, { title: "Poubelles", notes: "", due, mail: null, repeat }),
    ).toBe(null);
    await state.setDone(nth(state.open, 0), true);
    // La tâche reste à faire, au lendemain ; l'occurrence du 10 est faite.
    expect(state.open.map((t) => [t.title, t.due])).toEqual([
      ["Poubelles", { kind: "day", date: { year: 2025, month: 6, day: 11 } }],
    ]);
    expect(state.done.map((t) => [t.title, t.due, t.repeat.kind])).toEqual([
      ["Poubelles", due, "never"],
    ]);
    expect([state.selected?.open, state.selected?.done]).toEqual([1, 1]);
  });

  it("supprime une tâche et modifie ses notes et son échéance", async () => {
    const { api, state } = await opened();
    await state.add("Rapport");
    const task = nth(state.open, 0);
    const due = { kind: "day" as const, date: { year: 2025, month: 6, day: 3 } };
    const reminders = [{ kind: "relative" as const, seconds: -900, from_end: true }];
    const keep = { kind: "keep" } as const;
    expect(
      await state.save(task.id, {
        title: "Rapport annuel",
        notes: "Chiffres",
        due,
        mail: null,
        reminders,
        repeat: keep,
      }),
    ).toBe(null);
    expect(state.open[0]).toMatchObject({
      title: "Rapport annuel",
      notes: "Chiffres",
      due,
      reminders,
    });
    expect(
      await state.save(task.id, {
        title: " ",
        notes: "",
        due: null,
        mail: null,
        reminders: null,
        repeat: keep,
      }),
    ).toBe("Valeur refusée : titre de la tâche.");
    await state.remove(nth(state.open, 0));
    expect(api.deleteTask).toHaveBeenCalledWith(task.id);
    expect(state.open).toEqual([]);
    expect(state.selected?.open).toBe(0);
  });

  it("crée une tâche préremplie (depuis un mail) dans la liste choisie, lien gardé", async () => {
    const { api, state } = await opened();
    const mail = { account: 1, message_id: "dej.1@example.com" };
    const draft = {
      title: "Déjeuner jeudi",
      notes: "Message d'Alice :",
      due: null,
      mail,
      reminders: null,
      repeat: { kind: "never" as const },
    };
    expect(await state.create(draft)).toBe(null);
    expect(api.createTask).toHaveBeenCalledWith(state.selected?.id, draft, "Europe/Paris");
    expect(state.open).toHaveLength(1);
    expect(state.open[0]).toMatchObject({ title: "Déjeuner jeudi", mail });
    expect(state.selected?.open).toBe(1);
    // Refus : le texte de l'erreur, rien d'ajouté.
    expect(await state.create({ ...draft, title: " " })).toBe(
      "Valeur refusée : titre de la tâche.",
    );
    expect(state.open).toHaveLength(1);
  });

  it("crée, renomme et supprime une liste ; la liste par défaut reste", async () => {
    const { state } = await opened();
    expect(await state.createList("Courses")).toBe(null);
    expect(state.selected?.name).toBe("Courses");
    expect(await state.createList("courses")).toBe("Une liste de tâches porte déjà ce nom.");
    expect(await state.renameList(chosen(state).id, "Courses du samedi")).toBe(null);
    expect(state.lists.map((l) => l.name)).toEqual(["Mes tâches", "Courses du samedi"]);
    await state.add("Pain");
    expect(await state.deleteList(chosen(state).id)).toBe(null);
    expect(state.lists.map((l) => l.name)).toEqual(["Mes tâches"]);
    expect(state.selected?.default).toBe(true);
  });

  it("lit les tâches par pages et charge la suite à la demande", async () => {
    const { api, state } = await opened();
    for (let i = 0; i < TASK_PAGE + 2; i++) await state.add(`T${i}`);
    await state.select(chosen(state).id);
    expect(state.open).toHaveLength(TASK_PAGE);
    expect(state.hasMore).toBe(true);
    await state.more();
    expect(state.open).toHaveLength(TASK_PAGE + 2);
    expect(state.hasMore).toBe(false);
    expect(api.listTasks).toHaveBeenLastCalledWith(
      chosen(state).id,
      false,
      nth(state.open, TASK_PAGE - 1).id,
      TASK_PAGE,
      "Europe/Paris",
    );
  });

  it("règle la priorité et « en cours » d'une tâche, mise à jour en place", async () => {
    const { api, state } = await opened();
    await state.add("Rapport");
    await state.add("Pain");
    await state.setPriority(nth(state.open, 1), "high");
    expect(api.setTaskPriority).toHaveBeenCalledWith(nth(state.open, 1).id, "high", "Europe/Paris");
    expect(state.open.map((t) => [t.title, t.priority])).toEqual([
      ["Rapport", null],
      ["Pain", "high"],
    ]);
    await state.setInProcess(nth(state.open, 0), true);
    expect(nth(state.open, 0).in_process).toBe(true);
    await state.setInProcess(nth(state.open, 0), false);
    expect(nth(state.open, 0).in_process).toBe(false);
  });

  it("filtre et tri : la liste est relue selon la vue choisie, page par page", async () => {
    const { api, state } = await opened();
    expect(state.filter).toBe("open");
    expect(state.order).toBe("added");
    for (let i = 0; i < TASK_PAGE + 1; i++) await state.add(`T${i}`);
    await state.setPriority(nth(state.open, 3), "high");
    await state.setDone(nth(state.open, 0), true);
    await state.setView("all", "priority");
    const list = chosen(state).id;
    expect(api.viewTasks).toHaveBeenLastCalledWith(
      list,
      "all",
      "priority",
      null,
      TASK_PAGE,
      "Europe/Paris",
    );
    expect(nth(state.open, 0).title).toBe("T3");
    // Les tâches faites font partie de la vue « Toutes » : pas de
    // section à part.
    expect(state.doneSection).toBe(false);
    expect(state.hasMore).toBe(true);
    await state.more();
    expect(state.open).toHaveLength(TASK_PAGE + 1);
    expect(state.hasMore).toBe(false);
    expect(api.viewTasks).toHaveBeenLastCalledWith(
      list,
      "all",
      "priority",
      String(TASK_PAGE),
      TASK_PAGE,
      "Europe/Paris",
    );

    // Hors vue par défaut, une case cochée relit la vue.
    await state.setView("done", "added");
    expect(state.open.map((t) => t.title)).toEqual(["T0"]);
    await state.setDone(nth(state.open, 0), false);
    expect(state.open).toEqual([]);

    // Retour à « À faire » par ordre d'ajout : lecture d'origine, section
    // des faites.
    await state.setView("open", "added");
    expect(state.doneSection).toBe(true);
    expect(api.listTasks).toHaveBeenLastCalledWith(list, false, null, TASK_PAGE, "Europe/Paris");
  });

  it("hors vue par défaut, une priorité changée relit la vue (l'ordre peut changer)", async () => {
    const { state } = await opened();
    await state.add("A");
    await state.add("B");
    await state.setView("open", "priority");
    await state.setPriority(nth(state.open, 1), "high");
    expect(state.open.map((t) => t.title)).toEqual(["B", "A"]);
  });

  it("hors vue par défaut, une tâche créée depuis la fenêtre relit la vue", async () => {
    const { state } = await opened();
    await state.add("A");
    await state.setPriority(nth(state.open, 0), "low");
    await state.setView("open", "priority");
    const never = { kind: "never" } as const;
    expect(
      await state.create({ title: "B", notes: "", due: null, mail: null, repeat: never }),
    ).toBe(null);
    // Sans priorité : après « A », à sa place dans le tri.
    expect(state.open.map((t) => t.title)).toEqual(["A", "B"]);
    await state.setView("done", "added");
    expect(
      await state.create({ title: "C", notes: "", due: null, mail: null, repeat: never }),
    ).toBe(null);
    // Tâche à faire : hors du filtre « Terminées ».
    expect(state.open).toEqual([]);
  });

  it("une erreur de lecture s'affiche sans rien casser", async () => {
    const api = fakeApi();
    api.listTaskLists.mockRejectedValueOnce(new IpcFailure("storage", null, null));
    const state = new TasksState(api, { zone: () => "Europe/Paris" });
    await state.show("Mes tâches");
    expect(state.error).not.toBe(null);
    expect(state.lists).toEqual([]);
  });
});

describe("sous-tâches", () => {
  async function withSubtasks() {
    const { api, state } = await opened();
    await state.add("Déménager");
    const parent = nth(state.open, 0);
    expect(await state.addSubtask(parent, " Cartons ")).toBe(true);
    expect(await state.addSubtask(parent, "Adresse")).toBe(true);
    return { api, state, parent };
  }

  it("ajoute une sous-tâche sous sa tâche ; un titre vide n'ajoute rien", async () => {
    const { api, state, parent } = await withSubtasks();
    expect(api.createSubtask).toHaveBeenCalledWith(
      parent.id,
      { title: "Cartons", notes: "", due: null, repeat: { kind: "never" } },
      "Europe/Paris",
    );
    expect(await state.addSubtask(parent, "  ")).toBe(false);
    expect(api.createSubtask).toHaveBeenCalledTimes(2);
    expect(state.open.map((t) => t.title)).toEqual(["Déménager"]);
    expect(state.subtasksOf(parent).map((s) => s.task.title)).toEqual(["Cartons", "Adresse"]);
    expect(state.progress(parent)).toEqual({ done: 0, total: 2 });
  });

  it("cocher une sous-tâche fait avancer sa tâche", async () => {
    const { state, parent } = await withSubtasks();
    await state.setDone(nth(state.subtasksOf(parent), 0).task, true);
    expect(state.progress(parent)).toEqual({ done: 1, total: 2 });
    expect(state.subtasksOf(parent).map((s) => s.task.done)).toEqual([true, false]);
    expect(state.open.map((t) => t.title)).toEqual(["Déménager"]);
  });

  it("cocher une tâche aux sous-tâches à faire demande s'il faut les cocher aussi", async () => {
    const { api, state, parent } = await withSubtasks();
    await state.requestDone(parent);
    expect(api.setTaskDone).not.toHaveBeenCalled();
    expect(state.pendingComplete).toEqual({ task: parent, open: 2 });
    await state.confirmComplete(true);
    expect(api.completeTaskWithSubtasks).toHaveBeenCalledWith(parent.id, "Europe/Paris");
    expect(state.pendingComplete).toBeNull();
    expect(state.open).toEqual([]);

    // Sans sous-tâche à faire : cochée tout de suite.
    const other = await withSubtasks();
    await other.state.requestDone(other.parent);
    await other.state.confirmComplete(false);
    expect(other.api.setTaskDone).toHaveBeenCalledWith(other.parent.id, true, "Europe/Paris");
    expect(other.api.completeTaskWithSubtasks).not.toHaveBeenCalled();
    await other.state.add("Seule");
    const alone = nth(other.state.open, 0);
    await other.state.requestDone(alone);
    expect(other.state.pendingComplete).toBeNull();
    expect(other.api.setTaskDone).toHaveBeenCalledWith(alone.id, true, "Europe/Paris");
  });

  it("cocher une tâche répétée la fait avancer sans question, ses sous-tâches remises à faire", async () => {
    const { api, state, parent } = await withSubtasks();
    const due = { kind: "day" as const, date: { year: 2025, month: 6, day: 10 } };
    const repeat: RepeatInputDto = {
      kind: "simple",
      repeat: { frequency: "daily", interval: 1, weekdays: [], end: { kind: "never" } },
    };
    expect(
      await state.save(parent.id, { title: "Déménager", notes: "", due, mail: null, repeat }),
    ).toBe(null);
    // Une sous-tâche cochée seule le reste jusqu'à l'avance.
    await state.setDone(nth(state.subtasksOf(parent), 0).task, true);
    expect(state.progress(parent)).toEqual({ done: 1, total: 2 });

    await state.requestDone(nth(state.open, 0));
    expect(state.pendingComplete).toBeNull();
    expect(api.completeTaskWithSubtasks).not.toHaveBeenCalled();
    expect(api.setTaskDone).toHaveBeenLastCalledWith(parent.id, true, "Europe/Paris");
    expect(state.open.map((t) => [t.title, t.due])).toEqual([
      ["Déménager", { kind: "day", date: { year: 2025, month: 6, day: 11 } }],
    ]);
    expect(state.progress(nth(state.open, 0))).toEqual({ done: 0, total: 2 });
  });

  it("supprimer une tâche dit combien de sous-tâches disparaissent", async () => {
    const { api, state, parent } = await withSubtasks();
    expect(state.removalCount(parent)).toBe(2);
    expect(state.removalCount(nth(state.subtasksOf(parent), 0).task)).toBe(0);
    await state.requestRemove(parent);
    expect(api.deleteTask).not.toHaveBeenCalled();
    expect(state.pendingRemove).toEqual({ task: parent, count: 2 });
    state.cancelRemove();
    expect(state.pendingRemove).toBeNull();
    await state.requestRemove(parent);
    await state.confirmRemove();
    expect(api.deleteTask).toHaveBeenCalledWith(parent.id);
    expect(state.open).toEqual([]);
    expect(state.subtasksOf(parent)).toEqual([]);

    // Sans sous-tâche : supprimée tout de suite.
    await state.add("Seule");
    const alone = nth(state.open, 0);
    await state.requestRemove(alone);
    expect(state.pendingRemove).toBeNull();
    expect(state.open).toEqual([]);
  });

  it("modifier une sous-tâche la met à jour sous sa tâche", async () => {
    const { state, parent } = await withSubtasks();
    const sub = nth(state.subtasksOf(parent), 1).task;
    expect(
      await state.save(sub.id, {
        title: "Nouvelle adresse",
        notes: "",
        due: null,
        repeat: { kind: "keep" },
      }),
    ).toBeNull();
    expect(state.subtasksOf(parent).map((s) => s.task.title)).toEqual([
      "Cartons",
      "Nouvelle adresse",
    ]);
  });
});

describe("échéance affichée", () => {
  it("un jour, ou un jour et une heure", () => {
    expect(dueText({ kind: "day", date: { year: 2025, month: 6, day: 3 } }, "fr-FR")).toBe(
      "3 juin 2025",
    );
    expect(
      dueText(
        { kind: "at", at: { date: { year: 2025, month: 6, day: 3 }, hour: 18, minute: 5 } },
        "fr-FR",
      ),
    ).toBe("3 juin 2025 à 18:05");
  });
});

describe("échéance saisie", () => {
  it("un jour seul, un jour et une heure, ou rien", () => {
    expect(dueOf("", "")).toBe(null);
    expect(dueOf("", "18:30")).toBe(null);
    expect(dueOf("2025-06-03", "")).toEqual({
      kind: "day",
      date: { year: 2025, month: 6, day: 3 },
    });
    expect(dueOf("2025-06-03", "18:30")).toEqual({
      kind: "at",
      at: { date: { year: 2025, month: 6, day: 3 }, hour: 18, minute: 30 },
    });
    // Saisie illisible : laissée à Rust, qui la refuse (année hors bornes).
    expect(dueOf("n'importe", "")).toEqual({
      kind: "day",
      date: { year: 0, month: 0, day: 0 },
    });
  });

  it("champs du dialogue d'après l'échéance", () => {
    expect(dueFields(null)).toEqual({ date: "", time: "" });
    expect(dueFields({ kind: "day", date: { year: 2025, month: 6, day: 3 } })).toEqual({
      date: "2025-06-03",
      time: "",
    });
    expect(
      dueFields({ kind: "at", at: { date: { year: 987, month: 1, day: 9 }, hour: 7, minute: 5 } }),
    ).toEqual({ date: "0987-01-09", time: "07:05" });
  });
});

describe("priorité affichée", () => {
  it("un libellé par niveau", () => {
    expect(["high", "normal", "low"].map((p) => priorityText(p as "high"))).toEqual([
      "Haute",
      "Normale",
      "Basse",
    ]);
  });
});

describe("rappels saisis dans la fiche d'une tâche", () => {
  const onDue = (seconds: number) => ({ kind: "relative" as const, seconds, from_end: true });

  it("ajoute, change et retire des rappels rapportés à l'échéance", () => {
    const editor = new TaskReminders();
    editor.reset([onDue(-900)], false);
    expect(editor.anchor).toBe("due");
    expect(editor.form).toEqual({ allDay: false, reminders: [onDue(-900)] });
    editor.addReminder();
    expect(editor.form.reminders).toEqual([onDue(-900), onDue(0)]);
    editor.setReminder(1, "r:-3600:1");
    expect(editor.form.reminders).toEqual([onDue(-900), onDue(-3600)]);
    editor.setReminder(1, "illisible");
    expect(editor.form.reminders).toEqual([onDue(-900), onDue(-3600)]);
    editor.removeReminder(0);
    expect(editor.form.reminders).toEqual([onDue(-3600)]);
  });

  it("échéance sans heure : choix d'une journée entière", () => {
    const editor = new TaskReminders();
    editor.reset([], true);
    editor.addReminder();
    expect(editor.form.reminders).toEqual([onDue(9 * 3600)]);
    editor.setAllDay(false);
    expect(editor.form.allDay).toBe(false);
  });
});

// Vue Tâches dans l'application : bascule Courrier / Agenda / Tâches,
// « Mes tâches » créée avec un nom dans la langue de l'interface
// (ADR-011), commandes du courrier et de l'agenda inactives.
import { afterEach, describe, expect, it, vi } from "vitest";
import type { TaskDto } from "./ipc/api";
import { setLocale } from "./paraglide/runtime.js";

const ensured = vi.hoisted(() => ({ names: [] as unknown[] }));
const FULL_NOTES = vi.hoisted(() => `Début des notes. ${"suite ".repeat(100)}Fin.`);

vi.mock("./ipc/api", () => ({
  IpcFailure: class extends Error {},
  api: {
    listConversations: vi.fn(async () => ({ items: [], next: null })),
    listContacts: vi.fn(async () => ({ items: [], next: null })),
    ensureDefaultTaskList: vi.fn(async (name: unknown) => {
      ensured.names.push(name);
      return ensured.names.length === 1;
    }),
    listTaskLists: vi.fn(async () => [
      { id: 1, name: ensured.names[0], default: true, open: 0, done: 0, read_only: false },
    ]),
    listTasks: vi.fn(async () => ({ tasks: [], next: null })),
    getTask: vi.fn(async (id: number) => {
      if (id !== 5) throw new Error("tâche inconnue");
      return {
        id,
        list: 1,
        title: "Rapport",
        notes: FULL_NOTES,
        notes_truncated: false,
        due: null,
        done: false,
        mail: null,
        reminders: [],
        priority: null,
        in_process: false,
      };
    }),
  },
}));

const { app, registerAppCommands, registry, tasks } = await import("./app.svelte");

function enabled(id: string): boolean {
  const command = registry.get(id);
  if (command === undefined) throw new Error(`commande ${id} absente`);
  return registry.isEnabled(command, app.context());
}

const run = (id: string) => registry.execute(id, app.context());

describe("vue Tâches", () => {
  let off: (() => void) | null = null;
  afterEach(() => {
    off?.();
    off = null;
    app.view = "mail";
    app.dialog = null;
    setLocale("fr", { reload: false });
  });

  it("« Ouvrir les tâches » (Ctrl+3) affiche « Mes tâches » et masque le courrier", async () => {
    off = registerAppCommands();
    expect(registry.get("tasks.open")?.shortcut).toBe("Ctrl+3");
    expect(await run("tasks.open")).toBe(true);
    expect(app.view).toBe("tasks");
    expect(ensured.names).toEqual(["Mes tâches"]);
    expect(tasks.selected?.name).toBe("Mes tâches");
    for (const id of ["action.archive", "conversation.next", "calendar.today", "calendar.next"])
      expect(enabled(id), id).toBe(false);
    expect(app.context().calendarView).toBe(false);
    // Retour au courrier par la bascule.
    await run("mail.open");
    expect(app.view).toBe("mail");
  });

  it("une tâche de l'agenda ou d'un rappel s'ouvre par son identifiant", async () => {
    await app.openTaskById(5);
    expect(app.dialog).toBe("task-edit");
    expect(app.taskToEdit?.title).toBe("Rapport");
  });

  it("une tâche de la liste s'ouvre avec ses notes complètes relues, pas l'extrait de la page", async () => {
    app.view = "tasks";
    const fromPage: TaskDto = {
      id: 5,
      list: 1,
      title: "Rapport",
      notes: "Début des notes.",
      notes_truncated: true,
      due: null,
      done: false,
      mail: null,
      reminders: [],
      repeat: { kind: "never" },
      priority: null,
      in_process: false,
    };
    await app.openTask(fromPage);
    expect(app.dialog).toBe("task-edit");
    expect(app.taskToEdit?.notes).toBe(FULL_NOTES);
    expect(app.taskToEdit?.notes_truncated).toBe(false);
  });

  it("une tâche de la liste qui ne se relit plus : erreur dans la vue Tâches, fiche fermée", async () => {
    app.view = "tasks";
    tasks.error = null;
    await app.openTask({
      id: 99,
      list: 1,
      title: "Supprimée",
      notes: "Début",
      notes_truncated: true,
      due: null,
      done: false,
      mail: null,
      reminders: [],
      repeat: { kind: "never" },
      priority: null,
      in_process: false,
    });
    expect(app.dialog).toBeNull();
    expect(app.taskToEdit?.id).not.toBe(99);
    expect(tasks.error).not.toBeNull();
  });

  it("« Nouvelle liste de tâches » ouvre les tâches et le dialogue de la liste", async () => {
    off = registerAppCommands();
    expect(await run("tasks.new-list")).toBe(true);
    expect(app.view).toBe("tasks");
    expect(app.dialog).toBe("task-list-new");
  });
});

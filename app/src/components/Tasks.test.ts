// Tâches à la souris : listes du panneau (nombre à faire, menu « ⋯ »
// sans suppression pour la liste par défaut, « Nouvelle liste »), vue de
// la liste (case, Modifier, Supprimer, échéance, tâches faites
// dépliables), fenêtre de la tâche.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import TaskLists from "./TaskLists.svelte";
import TasksView from "./TasksView.svelte";
import TaskDialog from "./TaskDialog.svelte";
import { CommandRegistry } from "../lib/commands/registry";
import { TasksState, type TasksApi } from "../lib/tasks.svelte";
import type { TaskDto, TaskListDto } from "../lib/ipc/api";

const lists: TaskListDto[] = [
  { id: 1, name: "Mes tâches", default: true, open: 2, done: 1 },
  { id: 2, name: "Courses", default: false, open: 0, done: 0 },
];

const task = (id: number, title: string, extra: Partial<TaskDto> = {}): TaskDto => ({
  id,
  list: 1,
  title,
  notes: "",
  due: null,
  done: false,
  ...extra,
});

const open = [
  task(1, "Pain"),
  task(2, "Rapport", {
    notes: "Chiffres",
    due: { kind: "at", at: { date: { year: 2025, month: 6, day: 3 }, hour: 18, minute: 0 } },
  }),
];

function fakeApi() {
  return {
    listTaskLists: vi.fn(async () => lists),
    ensureDefaultTaskList: vi.fn(async () => false),
    createTaskList: vi.fn(async () => lists[1] as TaskListDto),
    renameTaskList: vi.fn(async () => undefined),
    deleteTaskList: vi.fn(async () => 0),
    listTasks: vi.fn(async (_list: number, done: boolean) => ({
      tasks: done ? [task(3, "Lait", { done: true })] : open,
      next: null,
    })),
    createTask: vi.fn(async (list: number, draft: { title: string }) => ({
      ...task(9, draft.title),
      list,
    })),
    updateTask: vi.fn(async (id: number, draft: { title: string; notes: string }) => ({
      ...task(id, draft.title),
      notes: draft.notes,
    })),
    setTaskDone: vi.fn(async (id: number, done: boolean) => ({ ...task(id, "Pain"), done })),
    deleteTask: vi.fn(async () => true),
  } satisfies TasksApi;
}

async function shown() {
  const api = fakeApi();
  const tasks = new TasksState(api, { zone: () => "Europe/Paris" });
  await tasks.show("Mes tâches");
  return { api, tasks };
}

describe("panneau des listes", () => {
  it("montre les listes, leur nombre à faire et « Nouvelle liste »", async () => {
    const { tasks } = await shown();
    const registry = new CommandRegistry<unknown>();
    const created = vi.fn();
    registry.register({
      id: "tasks.new-list",
      title: "Nouvelle liste de tâches",
      group: "Tâches",
      run: created,
    });
    render(TaskLists, {
      props: { tasks, registry, context: {}, onRename: vi.fn(), onDelete: vi.fn() },
    });
    expect(screen.getByRole("button", { name: /^Mes tâches/ })).toHaveAttribute(
      "aria-current",
      "true",
    );
    expect(screen.getByLabelText("2 à faire")).toBeInTheDocument();
    expect(screen.getByLabelText("Actions de la liste Mes tâches")).toBeInTheDocument();
    expect(screen.getByLabelText("Actions de la liste Courses")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Nouvelle liste" }));
    expect(created).toHaveBeenCalled();
  });
});

describe("vue de la liste", () => {
  it("case, Modifier et Supprimer visibles sur chaque tâche ; échéance et notes", async () => {
    const { api, tasks } = await shown();
    const onOpen = vi.fn();
    render(TasksView, { props: { tasks, onOpen } });
    expect(screen.getByRole("heading", { name: "Mes tâches" })).toBeInTheDocument();
    expect(screen.getByLabelText("Marquer « Pain » comme faite")).not.toBeChecked();
    expect(screen.getByText("Échéance : 3 juin 2025 à 18:00")).toBeInTheDocument();
    expect(screen.getByText("Chiffres")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Modifier « Rapport »" }));
    expect(onOpen).toHaveBeenCalledWith(open[1]);
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer « Pain »" }));
    expect(api.deleteTask).toHaveBeenCalledWith(1);
    await fireEvent.click(screen.getByLabelText("Marquer « Rapport » comme faite"));
    expect(api.setTaskDone).toHaveBeenCalledWith(2, true, "Europe/Paris");
  });

  it("ajoute la tâche tapée et déplie les tâches faites", async () => {
    const { api, tasks } = await shown();
    render(TasksView, { props: { tasks, onOpen: vi.fn() } });
    const field = screen.getByPlaceholderText("Ajouter une tâche, puis Entrée");
    await fireEvent.input(field, { target: { value: "Lait" } });
    await fireEvent.click(screen.getByRole("button", { name: "Ajouter" }));
    expect(api.createTask).toHaveBeenCalledWith(
      1,
      { title: "Lait", notes: "", due: null },
      "Europe/Paris",
    );
    await waitFor(() => expect(field).toHaveValue(""));

    const toggle = screen.getByRole("button", { name: "Afficher les tâches faites (1)" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    await fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByLabelText("Remettre « Lait » à faire")).toBeChecked());
  });
});

describe("fenêtre de la tâche", () => {
  it("remplit les champs et enregistre titre, notes et échéance", async () => {
    const { api, tasks } = await shown();
    const onClose = vi.fn();
    render(TaskDialog, { props: { open: true, task: open[1] ?? null, tasks, onClose } });
    const title = await screen.findByLabelText("Titre");
    expect(title).toHaveValue("Rapport");
    expect(screen.getByLabelText("Notes")).toHaveValue("Chiffres");
    expect(screen.getByLabelText("Échéance (facultatif)")).toHaveValue("2025-06-03");
    expect(screen.getByLabelText("Heure (facultatif)")).toHaveValue("18:00");
    await fireEvent.click(screen.getByRole("button", { name: "Retirer l'échéance" }));
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(api.updateTask).toHaveBeenCalledWith(
      2,
      { title: "Rapport", notes: "Chiffres", due: null },
      "Europe/Paris",
    );
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });
});

// Fenêtres d'une liste de tâches (nouvelle liste, renommer, supprimer) et
// tâche dans l'agenda : libellés lisibles, refus affichés sans fermer,
// fermeture une fois l'action faite.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import TaskListDialog from "./TaskListDialog.svelte";
import DeleteTaskListDialog from "./DeleteTaskListDialog.svelte";
import CalendarTask from "./CalendarTask.svelte";
import type { TasksState } from "../lib/tasks.svelte";
import type { CalendarTaskDto, TaskListDto } from "../lib/ipc/api";

const courses: TaskListDto = {
  id: 2,
  name: "Courses",
  default: false,
  open: 2,
  done: 1,
  read_only: false,
};

function fakeTasks(result: string | null = null) {
  return {
    createList: vi.fn<(name: string) => Promise<string | null>>(async () => result),
    renameList: vi.fn<(id: number, name: string) => Promise<string | null>>(async () => result),
    deleteList: vi.fn<(id: number) => Promise<string | null>>(async () => result),
  };
}

const asState = (tasks: ReturnType<typeof fakeTasks>) => tasks as unknown as TasksState;

describe("nom d'une liste de tâches", () => {
  it("crée une nouvelle liste puis ferme la fenêtre", async () => {
    const tasks = fakeTasks();
    const onClose = vi.fn();
    render(TaskListDialog, { open: true, list: null, tasks: asState(tasks), onClose });
    expect(screen.getByText("Nouvelle liste de tâches")).toBeTruthy();
    const create = screen.getByRole("button", { name: "Créer" }) as HTMLButtonElement;
    // Nom vide : rien à créer.
    expect(create.disabled).toBe(true);
    await fireEvent.input(screen.getByLabelText("Nom de la liste"), {
      target: { value: "Vacances" },
    });
    expect(create.disabled).toBe(false);
    await fireEvent.click(create);
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(tasks.createList).toHaveBeenCalledWith("Vacances");
    expect(tasks.renameList).not.toHaveBeenCalled();
  });

  it("renomme une liste à partir de son nom actuel", async () => {
    const tasks = fakeTasks();
    const onClose = vi.fn();
    render(TaskListDialog, { open: true, list: courses, tasks: asState(tasks), onClose });
    expect(screen.getByText("Renommer la liste")).toBeTruthy();
    const input = screen.getByLabelText("Nom de la liste") as HTMLInputElement;
    expect(input.value).toBe("Courses");
    await fireEvent.input(input, { target: { value: "Marché" } });
    await fireEvent.click(screen.getByRole("button", { name: "Renommer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(tasks.renameList).toHaveBeenCalledWith(2, "Marché");
    expect(tasks.createList).not.toHaveBeenCalled();
  });

  it("un refus s'affiche et la fenêtre reste ouverte", async () => {
    const tasks = fakeTasks("Une liste de tâches porte déjà ce nom.");
    const onClose = vi.fn();
    render(TaskListDialog, { open: true, list: null, tasks: asState(tasks), onClose });
    await fireEvent.input(screen.getByLabelText("Nom de la liste"), {
      target: { value: "Courses" },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Créer" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "Une liste de tâches porte déjà ce nom.",
    );
    expect(onClose).not.toHaveBeenCalled();
  });

  it("« Annuler » ferme sans rien créer", async () => {
    const tasks = fakeTasks();
    const onClose = vi.fn();
    render(TaskListDialog, { open: true, list: null, tasks: asState(tasks), onClose });
    await fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    expect(onClose).toHaveBeenCalledOnce();
    expect(tasks.createList).not.toHaveBeenCalled();
  });
});

describe("suppression d'une liste de tâches", () => {
  it("annonce le nombre de tâches supprimées avec la liste, puis la supprime", async () => {
    const tasks = fakeTasks();
    const onClose = vi.fn();
    render(DeleteTaskListDialog, { open: true, list: courses, tasks: asState(tasks), onClose });
    expect(screen.getByText("Supprimer la liste « Courses » ?")).toBeTruthy();
    expect(screen.getByText("Ses tâches (3) seront supprimées aussi.")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer la liste" }));
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
    expect(tasks.deleteList).toHaveBeenCalledWith(2);
  });

  it("liste vide : aucune tâche annoncée", () => {
    const tasks = fakeTasks();
    render(DeleteTaskListDialog, {
      open: true,
      list: { ...courses, open: 0, done: 0 },
      tasks: asState(tasks),
      onClose: vi.fn(),
    });
    expect(screen.queryByText(/seront supprimées aussi/)).toBeNull();
  });

  it("un refus s'affiche et la fenêtre reste ouverte", async () => {
    const tasks = fakeTasks("La liste de tâches par défaut ne peut pas être supprimée.");
    const onClose = vi.fn();
    render(DeleteTaskListDialog, { open: true, list: courses, tasks: asState(tasks), onClose });
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer la liste" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "La liste de tâches par défaut ne peut pas être supprimée.",
    );
    expect(onClose).not.toHaveBeenCalled();
  });

  it("sans liste, rien à supprimer ; « Annuler » ferme", async () => {
    const tasks = fakeTasks();
    const onClose = vi.fn();
    render(DeleteTaskListDialog, { open: true, list: null, tasks: asState(tasks), onClose });
    const confirm = screen.getByRole("button", { name: "Supprimer la liste" }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    await fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    expect(onClose).toHaveBeenCalledOnce();
    expect(tasks.deleteList).not.toHaveBeenCalled();
  });
});

describe("tâche dans l'agenda", () => {
  const due = (extra: Partial<CalendarTaskDto> = {}): CalendarTaskDto => ({
    id: 7,
    list: 1,
    title: "Rapport",
    due: "2025-06-03T18:30:00",
    all_day: false,
    done: false,
    ...extra,
  });

  it("case pour la cocher et bouton qui l'ouvre, avec l'heure de l'échéance", async () => {
    const onToggle = vi.fn();
    const onOpen = vi.fn();
    const task = due();
    render(CalendarTask, { task, locale: "fr-FR", onToggle, onOpen });
    const check = screen.getByRole("checkbox", { name: "Marquer « Rapport » comme faite" });
    expect((check as HTMLInputElement).checked).toBe(false);
    await fireEvent.click(check);
    expect(onToggle).toHaveBeenCalledWith(task);
    const open = screen.getByRole("button", {
      name: "Ouvrir la tâche « Rapport », échéance à 18:30",
    });
    expect(open.textContent).toContain("18:30");
    await fireEvent.click(open);
    expect(onOpen).toHaveBeenCalledWith(task);
  });

  it("échéance sans heure : ni heure affichée ni dans le libellé", () => {
    render(CalendarTask, {
      task: due({ all_day: true, due: "2025-06-03T00:00:00" }),
      locale: "fr-FR",
      onToggle: vi.fn(),
      onOpen: vi.fn(),
    });
    const open = screen.getByRole("button", { name: "Ouvrir la tâche « Rapport »" });
    expect(open.textContent?.trim()).toBe("Rapport");
  });

  it("heure masquée à la demande, gardée dans le libellé", () => {
    render(CalendarTask, {
      task: due(),
      locale: "fr-FR",
      showTime: false,
      onToggle: vi.fn(),
      onOpen: vi.fn(),
    });
    const open = screen.getByRole("button", {
      name: "Ouvrir la tâche « Rapport », échéance à 18:30",
    });
    expect(open.textContent).not.toContain("18:30");
  });

  it("tâche faite et sans titre : cochée, « Remettre à faire », titre par défaut", () => {
    render(CalendarTask, {
      task: due({ title: "  ", done: true }),
      locale: "fr-FR",
      onToggle: vi.fn(),
      onOpen: vi.fn(),
    });
    const check = screen.getByRole("checkbox", {
      name: "Remettre « (Sans titre) » à faire",
    }) as HTMLInputElement;
    expect(check.checked).toBe(true);
    expect(screen.getByText("(Sans titre)")).toBeTruthy();
  });
});

// Tâches à la souris : listes du panneau (nombre à faire, menu « ⋯ »
// sans suppression pour la liste par défaut, « Nouvelle liste »), vue de
// la liste (case, Modifier, Supprimer, échéance, tâches faites
// dépliables, sous-tâches avec leur avancement, « Ajouter une
// sous-tâche », confirmations de la case et de la suppression, étiquettes
// de priorité et « En cours », menus « Afficher » et « Trier par »),
// fenêtre de la tâche (priorité, « En cours »).
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import TaskLists from "./TaskLists.svelte";
import TasksView from "./TasksView.svelte";
import TaskDialog from "./TaskDialog.svelte";
import { CommandRegistry } from "../lib/commands/registry";
import { TasksState, type TasksApi } from "../lib/tasks.svelte";
import type { TaskDto, TaskListDto, TaskPriorityDto } from "../lib/ipc/api";

const lists: TaskListDto[] = [
  { id: 1, name: "Mes tâches", default: true, open: 2, done: 1, read_only: false },
  { id: 2, name: "Courses", default: false, open: 0, done: 0, read_only: false },
  { id: 3, name: "Lectures", default: false, open: 1, done: 0, read_only: true },
];

const task = (id: number, title: string, extra: Partial<TaskDto> = {}): TaskDto => ({
  id,
  list: 1,
  title,
  notes: "",
  notes_truncated: false,
  due: null,
  reminders: [],
  done: false,
  mail: null,
  priority: null,
  in_process: false,
  repeat: { kind: "never" },
  ...extra,
});

const open = [
  task(1, "Pain"),
  task(2, "Rapport", {
    priority: "high",
    in_process: true,
    notes: "Chiffres",
    due: { kind: "at", at: { date: { year: 2025, month: 6, day: 3 }, hour: 18, minute: 0 } },
  }),
  task(4, "Poubelles", {
    due: { kind: "day", date: { year: 2025, month: 6, day: 10 } },
    repeat: {
      kind: "simple",
      repeat: { frequency: "daily", interval: 1, weekdays: [], end: { kind: "after", count: 3 } },
    },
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
      tasks: done ? [task(3, "Lait", { done: true })] : [...open, task(6, "Déménager")],
      next: null,
      subtasks: done
        ? []
        : [
            {
              parent: 6,
              done: 1,
              total: 2,
              items: [
                { task: task(4, "Plan", { done: true }), below: 0 },
                { task: task(5, "Chiffres clés"), below: 1 },
              ],
              hidden: 0,
            },
          ],
    })),
    createSubtask: vi.fn(async (_parent: number, draft: { title: string }) => task(9, draft.title)),
    completeTaskWithSubtasks: vi.fn(async () => 1),
    createTask: vi.fn(async (list: number, draft: { title: string }) => ({
      ...task(9, draft.title),
      list,
    })),
    updateTask: vi.fn(async (id: number, draft: { title: string; notes: string }) => ({
      ...task(id, draft.title),
      notes: draft.notes,
    })),
    setTaskDone: vi.fn(async (id: number, done: boolean) => ({ ...task(id, "Pain"), done })),
    setTaskPriority: vi.fn(async (id: number, priority: TaskPriorityDto | null) => ({
      ...task(id, "Rapport"),
      priority,
    })),
    setTaskInProcess: vi.fn(async (id: number, on: boolean) => ({
      ...task(id, "Rapport"),
      in_process: on,
    })),
    viewTasks: vi.fn(async () => ({ tasks: [open[1] as TaskDto], next: null, subtasks: [] })),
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
      props: {
        tasks,
        registry,
        context: {},
        onRename: vi.fn(),
        onDelete: vi.fn(),
        onExport: vi.fn(),
      },
    });
    expect(screen.getByRole("button", { name: /^Mes tâches/ })).toHaveAttribute(
      "aria-current",
      "true",
    );
    expect(screen.getByLabelText("2 à faire")).toBeInTheDocument();
    expect(screen.getByLabelText("Actions de la liste Mes tâches")).toBeInTheDocument();
    expect(screen.getByLabelText("Actions de la liste Courses")).toBeInTheDocument();
    // Seule la liste en lecture seule porte le cadenas.
    expect(screen.getAllByLabelText("En lecture seule")).toHaveLength(1);
    await fireEvent.click(screen.getByRole("button", { name: "Nouvelle liste" }));
    expect(created).toHaveBeenCalled();
  });

  it("le menu « ⋯ » d'une liste propose « Exporter… »", async () => {
    const { tasks } = await shown();
    const onExport = vi.fn();
    render(TaskLists, {
      props: {
        tasks,
        registry: new CommandRegistry<unknown>(),
        context: {},
        onRename: vi.fn(),
        onDelete: vi.fn(),
        onExport,
      },
    });
    const label = "Actions de la liste Courses";
    await fireEvent.pointerDown(screen.getByRole("button", { name: label }), {
      button: 0,
      pointerType: "mouse",
    });
    const menu = await screen.findByRole("menu", { name: label });
    await fireEvent.click(within(menu).getByRole("menuitem", { name: "Exporter…" }));
    expect(onExport).toHaveBeenCalledWith(expect.objectContaining({ name: "Courses" }));
  });
});

describe("vue de la liste", () => {
  it("liste en lecture seule : consultée sans ajout, case, Modifier ni Supprimer", async () => {
    const { tasks } = await shown();
    await tasks.select(3);
    render(TasksView, { props: { tasks, onOpen: vi.fn() } });
    expect(
      screen.getByText(
        "Liste en lecture seule sur le serveur : ses tâches se consultent ici, elles se modifient sur le serveur.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByPlaceholderText("Ajouter une tâche, puis Entrée")).toBeNull();
    expect(screen.getByLabelText("Marquer « Pain » comme faite")).toBeDisabled();
    expect(screen.queryByRole("button", { name: "Modifier « Pain »" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Supprimer « Pain »" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Ajouter une sous-tâche à « Pain »" })).toBeNull();
    expect(screen.getByText("Pain")).toBeInTheDocument();
  });

  it("case, Modifier et Supprimer visibles sur chaque tâche ; échéance et notes", async () => {
    const { api, tasks } = await shown();
    const onOpen = vi.fn();
    render(TasksView, { props: { tasks, onOpen } });
    expect(screen.getByRole("heading", { name: "Mes tâches" })).toBeInTheDocument();
    expect(screen.getByLabelText("Marquer « Pain » comme faite")).not.toBeChecked();
    expect(screen.getByText("Échéance : 3 juin 2025 à 18:00")).toBeInTheDocument();
    expect(screen.getByText("Chiffres")).toBeInTheDocument();
    expect(screen.getByText("Se répète : Chaque jour, 3 fois")).toBeInTheDocument();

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
      {
        title: "Lait",
        notes: "",
        due: null,
        mail: null,
        reminders: null,
        repeat: { kind: "never" },
      },
      "Europe/Paris",
    );
    await waitFor(() => expect(field).toHaveValue(""));

    const toggle = screen.getByRole("button", { name: "Afficher les tâches faites (1)" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    await fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByLabelText("Remettre « Lait » à faire")).toBeChecked());
  });
});

describe("sous-tâches", () => {
  it("sous sa tâche, avec l'avancement, leur case, Modifier et Supprimer", async () => {
    const { api, tasks } = await shown();
    const onOpen = vi.fn();
    render(TasksView, { props: { tasks, onOpen } });
    const items = screen.getByRole("list", { name: "Sous-tâches de « Déménager »" });
    expect(items).toBeInTheDocument();
    expect(screen.getByText("1 sur 2")).toBeInTheDocument();
    expect(screen.getByText("Sous-tâches faites : 1 sur 2")).toBeInTheDocument();
    expect(screen.getByLabelText("Remettre « Plan » à faire")).toBeChecked();
    await fireEvent.click(screen.getByLabelText("Marquer « Chiffres clés » comme faite"));
    expect(api.setTaskDone).toHaveBeenCalledWith(5, true, "Europe/Paris");
    await fireEvent.click(screen.getByRole("button", { name: "Modifier « Plan »" }));
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ id: 4 }));
  });

  it("« Ajouter une sous-tâche » ouvre un champ, Entrée l'ajoute", async () => {
    const { api, tasks } = await shown();
    render(TasksView, { props: { tasks, onOpen: vi.fn() } });
    // Le bouton est dans la ligne de la tâche, à côté de « Modifier » :
    // une tâche sans sous-tâche n'a pas de seconde ligne.
    const row = screen.getByLabelText("Marquer « Pain » comme faite").closest("li");
    if (row === null) throw new Error("ligne de « Pain » introuvable");
    expect(row.nextElementSibling).toBe(
      screen.getByLabelText("Marquer « Rapport » comme faite").closest("li"),
    );
    await fireEvent.click(
      within(row).getByRole("button", { name: "Ajouter une sous-tâche à « Pain »" }),
    );
    const field = screen.getByLabelText("Nouvelle sous-tâche de « Pain »");
    await fireEvent.input(field, { target: { value: " Farine " } });
    await fireEvent.submit(field);
    expect(api.createSubtask).toHaveBeenCalledWith(
      1,
      { title: "Farine", notes: "", due: null, repeat: { kind: "never" } },
      "Europe/Paris",
    );
    await fireEvent.click(screen.getByRole("button", { name: "Fermer" }));
    expect(screen.queryByLabelText("Nouvelle sous-tâche de « Pain »")).not.toBeInTheDocument();
    // Le focus revient au bouton qui a ouvert le champ.
    expect(
      within(row).getByRole("button", { name: "Ajouter une sous-tâche à « Pain »" }),
    ).toHaveFocus();
  });

  it("cocher une tâche aux sous-tâches à faire demande ; supprimer dit combien", async () => {
    const { api, tasks } = await shown();
    render(TasksView, { props: { tasks, onOpen: vi.fn() } });
    await fireEvent.click(screen.getByLabelText("Marquer « Déménager » comme faite"));
    expect(api.setTaskDone).not.toHaveBeenCalled();
    expect(
      await screen.findByText("Une de ses sous-tâches est encore à faire."),
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Cocher aussi les sous-tâches" }));
    expect(api.completeTaskWithSubtasks).toHaveBeenCalledWith(6, "Europe/Paris");

    await fireEvent.click(screen.getByRole("button", { name: "Supprimer « Déménager »" }));
    expect(api.deleteTask).not.toHaveBeenCalled();
    expect(
      await screen.findByText("Ses 2 sous-tâches seront supprimées elles aussi."),
    ).toBeInTheDocument();
    // Boutons inactifs tant que la coche précédente se termine.
    const confirm = screen.getByRole("button", { name: "Supprimer la tâche" });
    await waitFor(() => expect(confirm).toBeEnabled());
    await fireEvent.click(confirm);
    expect(api.deleteTask).toHaveBeenCalledWith(6);

    // Une sous-tâche qui en emporte une autre (niveau reçu plus profond).
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "Supprimer « Chiffres clés »" }),
      ).toBeInTheDocument(),
    );
    await fireEvent.click(screen.getByRole("button", { name: "Supprimer « Chiffres clés »" }));
    expect(await screen.findByText("Sa sous-tâche sera supprimée elle aussi.")).toBeInTheDocument();
  });

  it("au-delà des sous-tâches reçues, « + n autres » ; la case compte toutes", async () => {
    const api = fakeApi();
    const parent = task(6, "Déménager");
    const many = (hidden: number) => ({
      tasks: [parent],
      next: null,
      subtasks: [
        {
          parent: 6,
          done: 1,
          total: 5 + hidden,
          items: [1, 2, 3, 4].map((n) => ({ task: task(10 + n, `Étape ${n}`), below: 0 })),
          hidden,
        },
      ],
    });
    api.listTasks.mockImplementation(async (_list: number, done: boolean) =>
      done ? { tasks: [], next: null, subtasks: [] } : many(1),
    );
    const tasks = new TasksState(api, { zone: () => "Europe/Paris" });
    await tasks.show("Mes tâches");
    render(TasksView, { props: { tasks, onOpen: vi.fn() } });
    expect(screen.getByText("1 sur 6")).toBeInTheDocument();
    expect(screen.getByText("+ 1 autre sous-tâche")).toBeInTheDocument();
    await fireEvent.click(screen.getByLabelText("Marquer « Déménager » comme faite"));
    expect(
      await screen.findByText("5 de ses sous-tâches sont encore à faire."),
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Annuler" }));

    api.listTasks.mockImplementation(async (_list: number, done: boolean) =>
      done ? { tasks: [], next: null, subtasks: [] } : many(250),
    );
    await tasks.show("Mes tâches");
    expect(await screen.findByText("+ 250 autres sous-tâches")).toBeInTheDocument();

    // Page qui a déjà montré toutes les sous-tâches qu'elle peut : aucune
    // détaillée sous cette tâche, l'avancement et le nombre restent.
    api.listTasks.mockImplementation(async (_list: number, done: boolean) =>
      done
        ? { tasks: [], next: null, subtasks: [] }
        : {
            tasks: [task(6, "Déménager")],
            next: null,
            subtasks: [{ parent: 6, done: 3, total: 200, items: [], hidden: 200 }],
          },
    );
    await tasks.show("Mes tâches");
    expect(await screen.findByText("+ 200 autres sous-tâches")).toBeInTheDocument();
    expect(screen.getByText("3 sur 200")).toBeInTheDocument();
  });
});

describe("priorité, état, filtre et tri", () => {
  it("étiquettes dans la liste ; « Afficher » et « Trier par » relisent la liste", async () => {
    const { api, tasks } = await shown();
    render(TasksView, { props: { tasks, onOpen: vi.fn() } });
    expect(screen.getByTitle("Priorité : Haute")).toHaveTextContent("Haute");
    expect(screen.getByText("En cours")).toBeInTheDocument();

    const show = screen.getByLabelText("Afficher");
    expect(show).toHaveValue("open");
    expect(
      Array.from((show as HTMLSelectElement).options).map((o) => o.textContent?.trim()),
    ).toEqual(["À faire", "Aujourd'hui", "En retard", "Terminées", "Toutes"]);
    await fireEvent.change(show, { target: { value: "overdue" } });
    expect(api.viewTasks).toHaveBeenLastCalledWith(
      1,
      "overdue",
      "added",
      null,
      100,
      "Europe/Paris",
    );
    // Hors « À faire » : pas de section des tâches faites.
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: /tâches faites/ })).not.toBeInTheDocument(),
    );

    const sort = screen.getByLabelText("Trier par");
    await fireEvent.change(sort, { target: { value: "priority" } });
    expect(api.viewTasks).toHaveBeenLastCalledWith(
      1,
      "overdue",
      "priority",
      null,
      100,
      "Europe/Paris",
    );
  });

  it("fenêtre : priorité et « En cours » enregistrés seulement s'ils changent", async () => {
    const { api, tasks } = await shown();
    const onClose = vi.fn();
    render(TaskDialog, { props: { open: true, task: open[0] ?? null, tasks, onClose } });
    const priority = await screen.findByLabelText("Priorité");
    expect(priority).toHaveValue("");
    expect(screen.getByLabelText("En cours")).not.toBeChecked();
    await fireEvent.change(priority, { target: { value: "low" } });
    await fireEvent.click(screen.getByLabelText("En cours"));
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(api.setTaskPriority).toHaveBeenCalledWith(1, "low", "Europe/Paris");
    expect(api.setTaskInProcess).toHaveBeenCalledWith(1, true, "Europe/Paris");
  });

  it("fenêtre : rien n'est réglé quand priorité et état restent", async () => {
    const { api, tasks } = await shown();
    const onClose = vi.fn();
    render(TaskDialog, { props: { open: true, task: open[1] ?? null, tasks, onClose } });
    expect(await screen.findByLabelText("Priorité")).toHaveValue("high");
    expect(screen.getByLabelText("En cours")).toBeChecked();
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(api.setTaskPriority).not.toHaveBeenCalled();
    expect(api.setTaskInProcess).not.toHaveBeenCalled();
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
      {
        title: "Rapport",
        notes: "Chiffres",
        due: null,
        mail: null,
        reminders: [],
        repeat: { kind: "never" },
      },
      "Europe/Paris",
    );
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("n'enregistre jamais l'extrait des notes d'une page à la place des notes complètes", async () => {
    const { api, tasks } = await shown();
    const onClose = vi.fn();
    const fromPage = task(2, "Rapport", { notes: "Début des", notes_truncated: true });
    render(TaskDialog, { props: { open: true, task: fromPage, tasks, onClose } });
    await screen.findByLabelText("Titre");
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(api.updateTask).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("préremplie depuis un mail : « Nouvelle tâche », créée avec son lien", async () => {
    const { api, tasks } = await shown();
    const onClose = vi.fn();
    const mail = { account: 1, message_id: "rap.1@example.com" };
    const prefill = {
      title: "Rapport annuel",
      notes: "Message d'Alice :",
      due: null,
      mail,
      repeat: { kind: "never" as const },
    };
    render(TaskDialog, { props: { open: true, task: null, prefill, tasks, onClose } });
    expect(screen.getByRole("heading", { name: "Nouvelle tâche" })).toBeInTheDocument();
    expect(await screen.findByLabelText("Titre")).toHaveValue("Rapport annuel");
    expect(screen.getByLabelText("Notes")).toHaveValue("Message d'Alice :");
    // Pas encore enregistrée : rien à rouvrir.
    expect(screen.queryByRole("button", { name: "Ouvrir le mail d'origine" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(api.createTask).toHaveBeenCalledWith(
      1,
      {
        title: "Rapport annuel",
        notes: "Message d'Alice :",
        due: null,
        mail,
        reminders: [],
        repeat: { kind: "never" },
      },
      "Europe/Paris",
    );
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("« Enregistrer » n'est pas bloqué par un champ que le navigateur juge invalide", async () => {
    // WebKitGTK peut tenir pour invalide un champ de date vide : sans
    // message ni bulle, l'envoi serait bloqué en silence. Rust valide.
    const { api, tasks } = await shown();
    const onClose = vi.fn();
    const prefill = {
      title: "Rapport annuel",
      notes: "",
      due: null,
      mail: null,
      repeat: { kind: "never" as const },
    };
    render(TaskDialog, { props: { open: true, task: null, prefill, tasks, onClose } });
    const date = (await screen.findByLabelText("Échéance (facultatif)")) as HTMLInputElement;
    date.setCustomValidity("jugé invalide par le navigateur");
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(api.createTask).toHaveBeenCalled());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("tâche créée depuis un mail : « Ouvrir le mail d'origine », ou mail introuvable", async () => {
    const { tasks } = await shown();
    const onOpenMail = vi.fn();
    const linked = task(4, "Relire", { mail: { account: 1, message_id: "r@example.com" } });
    const view = render(TaskDialog, {
      props: { open: true, task: linked, tasks, onClose: vi.fn(), onOpenMail },
    });
    await fireEvent.click(await screen.findByRole("button", { name: "Ouvrir le mail d'origine" }));
    expect(onOpenMail).toHaveBeenCalled();
    await view.rerender({ open: true, task: linked, tasks, onClose: vi.fn(), mailMissing: true });
    expect(screen.queryByRole("button", { name: "Ouvrir le mail d'origine" })).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent("Le mail d'origine n'est plus disponible");
    // Sans lien : ni bouton ni message.
    await view.rerender({ open: true, task: open[0] ?? null, tasks, onClose: vi.fn() });
    expect(screen.queryByRole("button", { name: "Ouvrir le mail d'origine" })).toBeNull();
  });

  it("propose les rappels une fois l'échéance choisie et les enregistre", async () => {
    const { api, tasks } = await shown();
    const onSaved = vi.fn();
    render(TaskDialog, {
      props: { open: true, task: open[0] ?? null, tasks, onClose: vi.fn(), onSaved },
    });
    await screen.findByLabelText("Titre");
    expect(screen.getByText("Choisissez une échéance pour ajouter des rappels.")).toBeVisible();
    expect(screen.queryByRole("button", { name: "Ajouter un rappel" })).toBeNull();
    await fireEvent.input(screen.getByLabelText("Échéance (facultatif)"), {
      target: { value: "2025-06-03" },
    });
    await fireEvent.input(screen.getByLabelText("Heure (facultatif)"), {
      target: { value: "18:00" },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Ajouter un rappel" }));
    expect(screen.getByRole("combobox", { name: "Rappel 1" })).toHaveDisplayValue("À l'échéance");
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(api.updateTask).toHaveBeenCalledWith(
      1,
      expect.objectContaining({
        reminders: [{ kind: "relative", seconds: 0, from_end: true }],
      }),
      "Europe/Paris",
    );
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
  });

  it("répète une tâche datée, chaque jour ou de façon personnalisée", async () => {
    const { api, tasks } = await shown();
    render(TaskDialog, { props: { open: true, task: open[1] ?? null, tasks, onClose: vi.fn() } });
    const repeat = await screen.findByLabelText("Répéter");
    await fireEvent.change(repeat, { target: { value: "daily" } });
    await fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(api.updateTask).toHaveBeenLastCalledWith(
      2,
      expect.objectContaining({
        repeat: {
          kind: "simple",
          repeat: { frequency: "daily", interval: 1, weekdays: [], end: { kind: "never" } },
        },
      }),
      "Europe/Paris",
    );
  });

  it("répétition reçue gardée ; sans échéance, le champ attend une date", async () => {
    const { api, tasks } = await shown();
    render(TaskDialog, { props: { open: true, task: open[2] ?? null, tasks, onClose: vi.fn() } });
    const repeat = await screen.findByLabelText("Répéter");
    expect(repeat).toHaveValue("custom");
    expect(screen.getByLabelText("Après")).toBeChecked();
    await fireEvent.click(screen.getByRole("button", { name: "Retirer l'échéance" }));
    expect(repeat).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent("Choisissez une échéance");
    void api;
  });
});

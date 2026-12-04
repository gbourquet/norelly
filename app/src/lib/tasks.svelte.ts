// Tâches (runes Svelte 5) : listes (« Mes tâches » créée d'office, créer,
// renommer, supprimer), tâches de la liste choisie lues par pages, à
// faire puis faites dans une section dépliable ; ajouter, modifier,
// cocher, décocher, supprimer. Rust revalide tout (titre, notes,
// échéance, nom de liste libre, liste par défaut) ; aucune décision ici.

import type { Api, TaskDraftDto, TaskDto, TaskDueDto, TaskListDto } from "./ipc/api";
import { errorText } from "./errors";
import { systemTimeZone } from "./calendar-format";

export type TasksApi = Pick<
  Api,
  | "listTaskLists"
  | "ensureDefaultTaskList"
  | "createTaskList"
  | "renameTaskList"
  | "deleteTaskList"
  | "listTasks"
  | "createTask"
  | "updateTask"
  | "setTaskDone"
  | "deleteTask"
>;

/** Tâches demandées par page. */
export const TASK_PAGE = 100;

export interface TasksOptions {
  /** Fuseau IANA de l'utilisateur (échéances avec heure). */
  zone?: () => string;
}

/** Échéance lisible : le jour, et l'heure s'il y en a une. */
export function dueText(due: TaskDueDto, locale?: string): string {
  const date = due.kind === "day" ? due.date : due.at.date;
  // Heure murale déjà dans le fuseau de l'utilisateur : lue en UTC.
  const instant = Date.UTC(
    date.year,
    date.month - 1,
    date.day,
    due.kind === "at" ? due.at.hour : 0,
    due.kind === "at" ? due.at.minute : 0,
  );
  const options: Intl.DateTimeFormatOptions = {
    timeZone: "UTC",
    day: "numeric",
    month: "long",
    year: "numeric",
    ...(due.kind === "at" ? { hour: "2-digit", minute: "2-digit" } : {}),
  };
  return new Intl.DateTimeFormat(locale, options).format(instant);
}

/** Nombre entier d'un morceau de saisie ; illisible : 0 (refusé par
 * Rust). */
function part(raw: string | undefined): number {
  const n = Number(raw);
  return Number.isInteger(n) && n >= 0 ? n : 0;
}

/** Échéance d'après les champs du dialogue (`AAAA-MM-JJ`, `HH:MM`) : sans
 * jour, aucune ; sans heure, le jour seul. Rust revalide. */
export function dueOf(date: string, time: string): TaskDueDto | null {
  if (date.trim() === "") return null;
  const [year, month, day] = date.split("-");
  const civil = { year: part(year), month: part(month), day: part(day) };
  if (time.trim() === "") return { kind: "day", date: civil };
  const [hour, minute] = time.split(":");
  return { kind: "at", at: { date: civil, hour: part(hour), minute: part(minute) } };
}

const pad = (n: number, width = 2) => String(n).padStart(width, "0");

/** Champs du dialogue d'après l'échéance. */
export function dueFields(due: TaskDueDto | null): { date: string; time: string } {
  if (due === null) return { date: "", time: "" };
  const d = due.kind === "day" ? due.date : due.at.date;
  const date = `${pad(d.year, 4)}-${pad(d.month)}-${pad(d.day)}`;
  return { date, time: due.kind === "at" ? `${pad(due.at.hour)}:${pad(due.at.minute)}` : "" };
}

/** Tâches triées dans l'ordre d'ajout (identifiants croissants). */
function inOrder(tasks: TaskDto[]): TaskDto[] {
  return [...tasks].sort((a, b) => a.id - b.id);
}

export class TasksState {
  lists = $state<TaskListDto[]>([]);
  selectedId = $state<number | null>(null);
  /** Tâches à faire de la liste choisie (pages lues). */
  open = $state<TaskDto[]>([]);
  /** Tâches faites, lues quand leur section est dépliée. */
  done = $state<TaskDto[]>([]);
  showDone = $state(false);
  error = $state<string | null>(null);
  #openNext = $state<number | null>(null);
  #doneNext = $state<number | null>(null);
  readonly #api: TasksApi;
  readonly #zone: () => string;

  constructor(api: TasksApi, options: TasksOptions = {}) {
    this.#api = api;
    this.#zone = options.zone ?? systemTimeZone;
  }

  get selected(): TaskListDto | null {
    return this.lists.find((l) => l.id === this.selectedId) ?? null;
  }

  /** Une page de tâches à faire (ou faites, section dépliée) reste à lire. */
  get hasMore(): boolean {
    return this.#openNext !== null || (this.showDone && this.#doneNext !== null);
  }

  /** Affichage des tâches : « Mes tâches » (nom traduit `defaultName`)
   * créée si elle manque, listes relues, liste choisie gardée (sinon la
   * liste par défaut). */
  async show(defaultName: string): Promise<void> {
    try {
      await this.#api.ensureDefaultTaskList(defaultName);
      await this.#loadLists();
      const keep = this.selected ?? this.lists.find((l) => l.default) ?? this.lists[0] ?? null;
      if (keep !== null) await this.select(keep.id);
    } catch (e) {
      this.error = errorText(e);
    }
  }

  async #loadLists(): Promise<void> {
    this.lists = await this.#api.listTaskLists();
    this.error = null;
  }

  /** Nombres de tâches relus (après un ajout, une case, une suppression). */
  async #refreshCounts(): Promise<void> {
    try {
      await this.#loadLists();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  async #page(done: boolean, after: number | null) {
    const id = this.selectedId;
    if (id === null) return { tasks: [], next: null };
    return this.#api.listTasks(id, done, after, TASK_PAGE, this.#zone());
  }

  /** Choisit la liste `id` et lit sa première page. */
  async select(id: number): Promise<void> {
    this.selectedId = id;
    try {
      const open = await this.#page(false, null);
      this.open = open.tasks;
      this.#openNext = open.next;
      if (this.showDone) await this.#loadDone();
      else {
        this.done = [];
        this.#doneNext = null;
      }
      this.error = null;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  async #loadDone(): Promise<void> {
    const done = await this.#page(true, null);
    this.done = done.tasks;
    this.#doneNext = done.next;
  }

  /** Page suivante : tâches à faire d'abord, puis faites. */
  async more(): Promise<void> {
    try {
      if (this.#openNext !== null) {
        const page = await this.#page(false, this.#openNext);
        this.open = [...this.open, ...page.tasks];
        this.#openNext = page.next;
      } else if (this.showDone && this.#doneNext !== null) {
        const page = await this.#page(true, this.#doneNext);
        this.done = [...this.done, ...page.tasks];
        this.#doneNext = page.next;
      }
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Déplie (et lit) ou replie la section des tâches faites. */
  async toggleDone(): Promise<void> {
    this.showDone = !this.showDone;
    if (!this.showDone) return;
    try {
      await this.#loadDone();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Ajoute la tâche `title` à la liste choisie ; titre vide : rien. */
  async add(title: string): Promise<boolean> {
    const id = this.selectedId;
    if (id === null || title.trim() === "") return false;
    try {
      const task = await this.#api.createTask(
        id,
        { title: title.trim(), notes: "", due: null, mail: null },
        this.#zone(),
      );
      // Tâche ajoutée en fin de liste : visible seulement si tout est lu.
      if (this.#openNext === null) this.open = [...this.open, task];
      await this.#refreshCounts();
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    }
  }

  /** Crée la tâche `draft` (titre, notes, échéance, mail d'origine) dans
   * la liste choisie ; renvoie le texte du refus, `null` si c'est fait. */
  async create(draft: TaskDraftDto): Promise<string | null> {
    const id = this.selectedId;
    if (id === null) return null;
    try {
      const task = await this.#api.createTask(id, draft, this.#zone());
      if (this.#openNext === null) this.open = [...this.open, task];
      await this.#refreshCounts();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Coche (`done`) ou décoche `task`, rangée dans sa section. */
  async setDone(task: TaskDto, done: boolean): Promise<void> {
    try {
      const updated = await this.#api.setTaskDone(task.id, done, this.#zone());
      this.open = this.open.filter((t) => t.id !== task.id);
      this.done = this.done.filter((t) => t.id !== task.id);
      if (updated.done) {
        if (this.showDone) this.done = inOrder([...this.done, updated]);
      } else {
        this.open = inOrder([...this.open, updated]);
      }
      await this.#refreshCounts();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  async remove(task: TaskDto): Promise<void> {
    try {
      await this.#api.deleteTask(task.id);
      this.open = this.open.filter((t) => t.id !== task.id);
      this.done = this.done.filter((t) => t.id !== task.id);
      await this.#refreshCounts();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Enregistre titre, notes et échéance de la tâche `id` ; renvoie le
   * texte du refus, `null` si c'est fait. */
  async save(id: number, draft: TaskDraftDto): Promise<string | null> {
    try {
      const updated = await this.#api.updateTask(id, draft, this.#zone());
      const replace = (tasks: TaskDto[]) => tasks.map((t) => (t.id === id ? updated : t));
      this.open = replace(this.open);
      this.done = replace(this.done);
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Crée la liste `name` et la choisit ; renvoie le texte du refus. */
  async createList(name: string): Promise<string | null> {
    try {
      const list = await this.#api.createTaskList(name);
      await this.#loadLists();
      await this.select(list.id);
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  async renameList(id: number, name: string): Promise<string | null> {
    try {
      await this.#api.renameTaskList(id, name);
      await this.#loadLists();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Supprime la liste `id` et ses tâches ; la liste par défaut est
   * choisie à sa place. */
  async deleteList(id: number): Promise<string | null> {
    try {
      await this.#api.deleteTaskList(id);
      await this.#loadLists();
      if (this.selectedId === id || this.selected === null) {
        const fallback = this.lists.find((l) => l.default) ?? this.lists[0];
        if (fallback !== undefined) await this.select(fallback.id);
      }
      return null;
    } catch (e) {
      return errorText(e);
    }
  }
}

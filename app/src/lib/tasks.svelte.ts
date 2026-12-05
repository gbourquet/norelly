// Tâches (runes Svelte 5) : listes (« Mes tâches » créée d'office, créer,
// renommer, supprimer), tâches de la liste choisie lues par pages, à
// faire puis faites dans une section dépliable ; ajouter, modifier,
// cocher (une tâche répétée avance à son échéance suivante), décocher,
// supprimer ; priorité et « en cours » ; filtre et tri de la liste
// affichée. Sous-tâches affichées sous leur tâche (un seul niveau, à
// plat), avec l'avancement ; cocher une tâche aux sous-tâches à faire,
// ou supprimer une tâche qui en a, passe par une confirmation. Rust
// revalide tout (titre, notes, échéance, répétition, nom de liste libre,
// liste par défaut, plan des sous-tâches) et décide de ce que retient un
// filtre (aujourd'hui, en retard) ; aucune décision ici.

import type {
  Api,
  ReminderDto,
  SubtaskDto,
  SubtaskGroupDto,
  TaskDraftDto,
  TaskDto,
  TaskDueDto,
  TaskFilterDto,
  TaskListDto,
  TaskOrderDto,
  TaskPriorityDto,
} from "./ipc/api";
import { nextReminder, reminderOfKey, type ReminderEditor } from "./event-reminders";
import { errorText } from "./errors";
import { m } from "./paraglide/messages.js";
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
  | "setTaskPriority"
  | "setTaskInProcess"
  | "viewTasks"
  | "deleteTask"
  | "createSubtask"
  | "completeTaskWithSubtasks"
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

/** Libellé d'un niveau de priorité. */
export function priorityText(priority: TaskPriorityDto): string {
  switch (priority) {
    case "high":
      return m.tasks_priority_high();
    case "normal":
      return m.tasks_priority_normal();
    case "low":
      return m.tasks_priority_low();
  }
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

/** Champ « Rappels » de la fiche d'une tâche : décalages rapportés à son
 * échéance (choix d'une journée entière quand elle n'a pas d'heure), ou
 * instants fixés. Rust revalide chaque rappel. */
export class TaskReminders implements ReminderEditor {
  readonly anchor = "due" as const;
  form = $state<{ allDay: boolean; reminders: ReminderDto[] }>({ allDay: true, reminders: [] });

  /** Rappels de la tâche ouverte. */
  reset(reminders: ReminderDto[], allDay: boolean): void {
    this.form = { allDay, reminders: [...reminders] };
  }

  /** L'échéance gagne ou perd son heure. */
  setAllDay(allDay: boolean): void {
    this.form.allDay = allDay;
  }

  /** Ajoute le premier choix libre ; rien à la borne. */
  addReminder(): void {
    const next = nextReminder(this.form.allDay, this.form.reminders, this.anchor);
    if (next !== null) this.form.reminders = [...this.form.reminders, next];
  }

  /** Remplace le rappel `index` par le choix `key` ; illisible : rien. */
  setReminder(index: number, key: string): void {
    const reminder = reminderOfKey(key);
    if (reminder === null) return;
    this.form.reminders = this.form.reminders.map((r, i) => (i === index ? reminder : r));
  }

  removeReminder(index: number): void {
    this.form.reminders = this.form.reminders.filter((_, i) => i !== index);
  }
}

/** Tâches triées dans l'ordre d'ajout (identifiants croissants). */
function inOrder(tasks: TaskDto[]): TaskDto[] {
  return [...tasks].sort((a, b) => a.id - b.id);
}

export class TasksState {
  lists = $state<TaskListDto[]>([]);
  /** Filtre de la liste affichée (« À faire » par défaut). */
  filter = $state<TaskFilterDto>("open");
  /** Tri de la liste affichée (ordre d'ajout par défaut). */
  order = $state<TaskOrderDto>("added");
  selectedId = $state<number | null>(null);
  /** Tâches à faire de la liste choisie (pages lues). */
  open = $state<TaskDto[]>([]);
  /** Tâches faites, lues quand leur section est dépliée. */
  done = $state<TaskDto[]>([]);
  showDone = $state(false);
  error = $state<string | null>(null);
  /** Sous-tâches des tâches lues, par tâche du premier niveau. */
  groups = $state<Record<number, SubtaskGroupDto>>({});
  /** Tâche à cocher dont des sous-tâches sont encore à faire (dialogue). */
  pendingComplete = $state<{ task: TaskDto; open: number } | null>(null);
  /** Tâche à supprimer avec ses sous-tâches (dialogue). */
  pendingRemove = $state<{ task: TaskDto; count: number } | null>(null);
  #openNext = $state<number | null>(null);
  #doneNext = $state<number | null>(null);
  /** Curseur de la vue filtrée ou triée (hors vue par défaut). */
  #viewNext = $state<string | null>(null);
  readonly #api: TasksApi;
  readonly #zone: () => string;

  constructor(api: TasksApi, options: TasksOptions = {}) {
    this.#api = api;
    this.#zone = options.zone ?? systemTimeZone;
  }

  get selected(): TaskListDto | null {
    return this.lists.find((l) => l.id === this.selectedId) ?? null;
  }

  /** Vue par défaut : à faire, dans l'ordre d'ajout ; les tâches faites
   * s'y consultent dans leur section dépliable. */
  get #isDefault(): boolean {
    return this.filter === "open" && this.order === "added";
  }

  /** Section dépliable des tâches faites, sous la liste : seulement avec
   * le filtre « À faire » (« Terminées » et « Toutes » les montrent dans
   * la liste). */
  get doneSection(): boolean {
    return this.filter === "open";
  }

  /** Une page de tâches à faire (ou faites, section dépliée) reste à lire. */
  get hasMore(): boolean {
    return (
      this.#openNext !== null ||
      this.#viewNext !== null ||
      (this.doneSection && this.showDone && this.#doneNext !== null)
    );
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
    this.#foldWhenNoneDone();
  }

  /** Plus aucune tâche faite dans la liste choisie : leur section, et son
   * bouton « Masquer », disparaissent ; elle est repliée. */
  #foldWhenNoneDone(): void {
    if (this.selected?.done !== 0) return;
    this.showDone = false;
    this.done = [];
    this.#doneNext = null;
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
    if (id === null) return { tasks: [], next: null, subtasks: [] };
    return this.#api.listTasks(id, done, after, TASK_PAGE, this.#zone());
  }

  /** Page de la vue filtrée ou triée, après le curseur `after`. */
  async #viewPage(after: string | null) {
    const id = this.selectedId;
    if (id === null) return { tasks: [], next: null, subtasks: [] };
    return this.#api.viewTasks(id, this.filter, this.order, after, TASK_PAGE, this.#zone());
  }

  /** Choisit le filtre et le tri, puis relit la liste affichée. */
  async setView(filter: TaskFilterDto, order: TaskOrderDto): Promise<void> {
    this.filter = filter;
    this.order = order;
    if (this.selectedId !== null) await this.select(this.selectedId);
  }

  /** Choisit la liste `id` et lit sa première page (filtre et tri
   * gardés). */
  async select(id: number): Promise<void> {
    this.selectedId = id;
    try {
      // Sous-tâches remplacées une fois la page lue : rien ne disparaît
      // de l'écran pendant la lecture.
      if (this.#isDefault) {
        const open = await this.#page(false, null);
        this.open = open.tasks;
        this.#openNext = open.next;
        this.#viewNext = null;
        this.groups = {};
        this.#keep(open.subtasks);
      } else {
        const page = await this.#viewPage(null);
        this.open = page.tasks;
        this.#viewNext = page.next;
        this.#openNext = null;
        this.groups = {};
        this.#keep(page.subtasks);
      }
      if (this.doneSection && this.showDone) await this.#loadDone();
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
    this.#keep(done.subtasks);
  }

  /** Page suivante : tâches à faire d'abord, puis faites. */
  async more(): Promise<void> {
    try {
      if (this.#viewNext !== null) {
        const page = await this.#viewPage(this.#viewNext);
        this.open = [...this.open, ...page.tasks];
        this.#viewNext = page.next;
        this.#keep(page.subtasks);
      } else if (this.#openNext !== null) {
        const page = await this.#page(false, this.#openNext);
        this.open = [...this.open, ...page.tasks];
        this.#openNext = page.next;
        this.#keep(page.subtasks);
      } else if (this.showDone && this.#doneNext !== null) {
        const page = await this.#page(true, this.#doneNext);
        this.done = [...this.done, ...page.tasks];
        this.#doneNext = page.next;
        this.#keep(page.subtasks);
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
        {
          title: title.trim(),
          notes: "",
          due: null,
          mail: null,
          reminders: null,
          repeat: { kind: "never" },
        },
        this.#zone(),
      );
      if (!this.#isDefault) await this.#reload();
      // Tâche ajoutée en fin de liste : visible seulement si tout est lu.
      else if (this.#openNext === null) this.open = [...this.open, task];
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
      // Hors vue par défaut, la vue relue la range (ou l'écarte).
      if (!this.#isDefault) await this.#reload();
      else if (this.#openNext === null) this.open = [...this.open, task];
      await this.#refreshCounts();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Sous-tâches lues de chaque tâche de la page. */
  #keep(groups: SubtaskGroupDto[]): void {
    const next = { ...this.groups };
    for (const group of groups) next[group.parent] = group;
    this.groups = next;
  }

  /** Relit la liste choisie depuis le début, et ses nombres (après une
   * écriture qui touche des sous-tâches, ou hors vue par défaut : filtre,
   * ordre, avancement et plan recalculés par Rust). */
  async #reload(): Promise<void> {
    if (this.selectedId !== null) await this.select(this.selectedId);
    await this.#refreshCounts();
  }

  /** Sous-tâches de `task`, à plat, par ordre d'ajout. */
  subtasksOf(task: TaskDto): SubtaskDto[] {
    return this.groups[task.id]?.items ?? [];
  }

  /** Avancement de `task` : sous-tâches faites sur leur nombre. */
  progress(task: TaskDto): { done: number; total: number } {
    const group = this.groups[task.id];
    return { done: group?.done ?? 0, total: group?.total ?? 0 };
  }

  /** Sous-tâches de `task` au-delà de celles reçues (borne fixée par
   * Rust), comptées mais non affichées. */
  hiddenSubtasks(task: TaskDto): number {
    return this.groups[task.id]?.hidden ?? 0;
  }

  /** La sous-tâche `task`, si c'en est une. */
  #asSubtask(task: TaskDto): SubtaskDto | undefined {
    for (const group of Object.values(this.groups)) {
      const found = group.items.find((item) => item.task.id === task.id);
      if (found !== undefined) return found;
    }
    return undefined;
  }

  /** Sous-tâches qui partent avec `task` si elle est supprimée. */
  removalCount(task: TaskDto): number {
    return this.groups[task.id]?.total ?? this.#asSubtask(task)?.below ?? 0;
  }

  /** Ajoute la sous-tâche `title` à `parent` ; titre vide : rien. */
  async addSubtask(parent: TaskDto, title: string): Promise<boolean> {
    if (title.trim() === "") return false;
    try {
      await this.#api.createSubtask(
        parent.id,
        { title: title.trim(), notes: "", due: null, repeat: { kind: "never" } },
        this.#zone(),
      );
      await this.#reload();
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    }
  }

  /** Case de `task` : la cocher alors que des sous-tâches sont encore à
   * faire ouvre le dialogue ; sinon la coche ou la décoche. Une tâche
   * répétée est cochée sans question : elle avance à son échéance
   * suivante et ses sous-tâches sont remises à faire. */
  async requestDone(task: TaskDto): Promise<void> {
    // Comptées sur toutes, y compris celles au-delà des sous-tâches reçues.
    const { done, total } = this.progress(task);
    const asks = !task.done && task.repeat.kind === "never";
    const open = asks ? total - done : 0;
    if (open > 0) {
      this.pendingComplete = { task, open };
      return;
    }
    await this.setDone(task, !task.done);
  }

  /** Réponse au dialogue : cocher aussi les sous-tâches (`all`), ou
   * seulement la tâche. */
  async confirmComplete(all: boolean): Promise<void> {
    const pending = this.pendingComplete;
    this.pendingComplete = null;
    if (pending === null) return;
    if (!all) {
      await this.setDone(pending.task, true);
      return;
    }
    try {
      await this.#api.completeTaskWithSubtasks(pending.task.id, this.#zone());
      await this.#reload();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  cancelComplete(): void {
    this.pendingComplete = null;
  }

  /** « Supprimer » : une tâche qui emporte des sous-tâches ouvre le
   * dialogue ; sinon elle est supprimée tout de suite. */
  async requestRemove(task: TaskDto): Promise<void> {
    const count = this.removalCount(task);
    if (count > 0) {
      this.pendingRemove = { task, count };
      return;
    }
    await this.remove(task);
  }

  async confirmRemove(): Promise<void> {
    const pending = this.pendingRemove;
    this.pendingRemove = null;
    if (pending !== null) await this.remove(pending.task);
  }

  cancelRemove(): void {
    this.pendingRemove = null;
  }

  /** Coche (`done`) ou décoche `task`, rangée dans sa section. Une tâche
   * répétée cochée reste à faire, à son échéance suivante : son
   * occurrence faite est relue avec les tâches faites. */
  async setDone(task: TaskDto, done: boolean): Promise<void> {
    // Sous-tâche, ou tâche dont les sous-tâches peuvent changer avec elle
    // (une tâche répétée les remet à faire) : avancement relu.
    if (this.#asSubtask(task) !== undefined || (this.groups[task.id]?.total ?? 0) > 0) {
      try {
        await this.#api.setTaskDone(task.id, done, this.#zone());
        await this.#reload();
      } catch (e) {
        this.error = errorText(e);
      }
      return;
    }
    try {
      const updated = await this.#api.setTaskDone(task.id, done, this.#zone());
      if (!this.#isDefault) {
        await this.#reload();
        return;
      }
      this.open = this.open.filter((t) => t.id !== task.id);
      this.done = this.done.filter((t) => t.id !== task.id);
      if (updated.done) {
        if (this.showDone) this.done = inOrder([...this.done, updated]);
      } else {
        this.open = inOrder([...this.open, updated]);
        if (done && this.showDone) await this.#loadDone();
      }
      await this.#refreshCounts();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  async remove(task: TaskDto): Promise<void> {
    if (this.#asSubtask(task) !== undefined || this.groups[task.id] !== undefined) {
      try {
        await this.#api.deleteTask(task.id);
        await this.#reload();
      } catch (e) {
        this.error = errorText(e);
      }
      return;
    }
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
      this.#replace(await this.#api.updateTask(id, draft, this.#zone()));
      // Échéance changée : la tâche peut quitter le filtre ou changer de
      // place.
      if (!this.#isDefault) await this.#reload();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Règle le niveau de priorité de `task` (`null` : aucune). */
  async setPriority(task: TaskDto, priority: TaskPriorityDto | null): Promise<string | null> {
    try {
      this.#replace(await this.#api.setTaskPriority(task.id, priority, this.#zone()));
      if (!this.#isDefault) await this.#reload();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Marque `task` en cours (`on`) ou la remet à faire. */
  async setInProcess(task: TaskDto, on: boolean): Promise<string | null> {
    try {
      const updated = await this.#api.setTaskInProcess(task.id, on, this.#zone());
      if (updated.done === task.done) {
        this.#replace(updated);
        return null;
      }
      // Tâche faite remise en cours : elle change de section ou de vue.
      await this.#reload();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Remplace la tâche lue par sa nouvelle version. */
  #replace(updated: TaskDto): void {
    const replace = (tasks: TaskDto[]) => tasks.map((t) => (t.id === updated.id ? updated : t));
    this.open = replace(this.open);
    this.done = replace(this.done);
    const groups: Record<number, SubtaskGroupDto> = {};
    for (const [key, group] of Object.entries(this.groups)) {
      groups[Number(key)] = {
        ...group,
        items: group.items.map((item) =>
          item.task.id === updated.id ? { ...item, task: updated } : item,
        ),
      };
    }
    this.groups = groups;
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

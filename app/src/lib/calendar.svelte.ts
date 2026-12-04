// Agenda (runes Svelte 5) : vue affichée (jour, semaine, mois, planning),
// retenue d'un lancement à l'autre ; jours de la
// période, navigation, mini-calendrier, heure actuelle, occurrences lues
// dans le fuseau de l'utilisateur (ADR-018). Les heures murales viennent
// de Rust, qui revalide la période et le fuseau ; aucune décision de
// sécurité ici.

import type {
  Api,
  CalendarDto,
  CalendarTaskDto,
  CalendarOccurrence,
  CalendarPeriod,
  PrimaryCalendarNamesDto,
} from "./ipc/api";
import {
  addDays,
  addMonths,
  civilDate,
  firstDayOfWeek,
  monthGrid,
  parseIsoDate,
  startOfMonth,
  startOfWeek,
  type Weekday,
} from "./calendar-dates";
import { errorText } from "./errors";
import { systemClock, systemTimeZone } from "./calendar-format";

export type CalendarApi = Pick<
  Api,
  "listCalendars" | "readCalendarPeriod" | "ensurePrimaryCalendars" | "readCalendarPlanning"
>;

/** Tâches à échéance dans l'agenda : lues avec la période, cochées
 * depuis l'agenda. */
export type CalendarTasksApi = Pick<Api, "readCalendarTasks" | "setTaskDone">;

/** Vues de l'agenda : jour, semaine, mois, planning. */
export type CalendarViewName = "day" | "week" | "month" | "agenda";

/** Clé du stockage local où la vue choisie est retenue. */
export const CALENDAR_VIEW_KEY = "norelly.calendar.view";
/** Clé du stockage local où l'affichage des tâches est retenu
 * (`shown` ou `hidden`). */
export const CALENDAR_TASKS_KEY = "norelly.calendar.tasks";
/** Jours de tâches lus pour le planning, à partir de son premier jour
 * (Rust borne une période à 400 jours). */
export const PLANNING_TASK_DAYS = 365;
/** Occurrences demandées par page du planning. */
export const PLANNING_PAGE = 50;

/** Stockage local de la vue choisie (préférence d'affichage seulement). */
export type ViewStorage = Pick<Storage, "getItem" | "setItem">;

/** Ce qu'une vue affiche autour de la date de référence, et de combien
 * elle avance. */
export interface CalendarViewSpec {
  /** Premier jour affiché et nombre de jours. */
  range: (anchor: string, firstDay: Weekday) => { first: string; days: number };
  /** Date de référence de la période suivante (`1`) ou précédente (`-1`). */
  step: (anchor: string, direction: 1 | -1) => string;
}

export const CALENDAR_VIEWS: Record<CalendarViewName, CalendarViewSpec> = {
  day: {
    range: (anchor) => ({ first: anchor, days: 1 }),
    step: (anchor, direction) => addDays(anchor, direction),
  },
  week: {
    range: (anchor, firstDay) => ({ first: startOfWeek(anchor, firstDay), days: 7 }),
    step: (anchor, direction) => addDays(anchor, 7 * direction),
  },
  month: {
    range: (anchor, firstDay) => ({ first: startOfWeek(startOfMonth(anchor), firstDay), days: 42 }),
    step: (anchor, direction) => addMonths(anchor, direction),
  },
  // Le planning commence au jour de référence et se lit par pages ;
  // précédent et suivant le déplacent d'une semaine.
  agenda: {
    range: (anchor) => ({ first: anchor, days: 1 }),
    step: (anchor, direction) => addDays(anchor, 7 * direction),
  },
};

const isView = (value: unknown): value is CalendarViewName =>
  typeof value === "string" && Object.hasOwn(CALENDAR_VIEWS, value);

/** Stockage local de la webview, s'il est accessible. */
function localStore(): ViewStorage | undefined {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
}

export interface CalendarOptions {
  /** Horloge (l'heure du système). */
  clock?: () => Date;
  /** Fuseau IANA de l'utilisateur. */
  zone?: () => string;
  /** Langue active (premier jour de la semaine, format des heures). */
  locale?: () => string;
  /** Où retenir la vue choisie (le stockage local de la webview). */
  storage?: ViewStorage;
  /** Tâches à échéance ; sans elles, l'agenda n'en montre aucune. */
  tasks?: CalendarTasksApi;
}

export class CalendarState {
  readonly #api: CalendarApi;
  readonly #clock: () => Date;
  readonly #zone: () => string;
  readonly #locale: () => string;
  readonly #storage: ViewStorage | undefined;
  readonly #tasks: CalendarTasksApi | undefined;
  /** Lecture la plus récente : une réponse plus ancienne est ignorée. */
  #request = 0;
  /** Curseur de la page suivante du planning. */
  #planningNext: string | null = null;

  view = $state<CalendarViewName>("week");
  /** Date de référence de la période affichée. */
  anchor = $state("");
  /** Mois affiché par le mini-calendrier (premier du mois). */
  month = $state("");
  /** Aujourd'hui, dans le fuseau du système, relu par `tick`. */
  today = $state("");
  /** Minutes depuis minuit de l'heure actuelle, relues par `tick`. */
  nowMinutes = $state(0);
  calendars = $state<CalendarDto[]>([]);
  occurrences = $state<CalendarOccurrence[]>([]);
  failed = $state<CalendarPeriod["failed"]>([]);
  error = $state<string | null>(null);
  loading = $state(false);
  /** Occurrences du planning déjà lues, dans l'ordre. */
  planning = $state<CalendarOccurrence[]>([]);
  /** Premier jour du planning affiché. */
  planningFrom = $state("");
  /** Plus de page à lire. */
  planningEnded = $state(false);
  /** Tâches à échéance de la période affichée (du planning : sur un an). */
  tasks = $state<CalendarTaskDto[]>([]);
  /** Les tâches sont affichées dans l'agenda (réglage retenu). */
  showTasks = $state(true);

  /** Tâches du jour `day`, dans l'ordre reçu. */
  tasksOn(day: string): CalendarTaskDto[] {
    return this.tasks.filter((t) => t.due.slice(0, 10) === day);
  }

  /** Tâches du planning jusqu'au dernier jour lu ; toutes à la fin. */
  get planningTasks(): CalendarTaskDto[] {
    if (this.planningEnded) return this.tasks;
    const last = this.planning.at(-1)?.start.slice(0, 10);
    if (last === undefined) return [];
    return this.tasks.filter((t) => t.due.slice(0, 10) <= last);
  }

  /** Affiche ou masque les tâches ; le choix est retenu. */
  async setShowTasks(show: boolean): Promise<void> {
    this.showTasks = show;
    try {
      this.#storage?.setItem(CALENDAR_TASKS_KEY, show ? "shown" : "hidden");
    } catch {
      // Préférence d'affichage : sans conséquence si elle est perdue.
    }
    if (!show) {
      this.tasks = [];
      return;
    }
    await this.load();
  }

  /** Coche ou décoche `task` depuis l'agenda. */
  async toggleTask(task: CalendarTaskDto): Promise<void> {
    if (this.#tasks === undefined) return;
    try {
      const updated = await this.#tasks.setTaskDone(task.id, !task.done, this.#zone());
      this.tasks = this.tasks.map((t) => (t.id === task.id ? { ...t, done: updated.done } : t));
      this.error = null;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Affichage des tâches retenu ; affichées sinon. */
  #savedShowTasks(): boolean {
    try {
      return this.#storage?.getItem(CALENDAR_TASKS_KEY) !== "hidden";
    } catch {
      return true;
    }
  }

  /** Tâches du jour `first` (compris) au jour `end` (exclu) ; aucune
   * quand elles sont masquées. */
  async #readTasks(first: string, end: string): Promise<CalendarTaskDto[]> {
    if (this.#tasks === undefined || !this.showTasks) return [];
    return this.#tasks.readCalendarTasks(parseIsoDate(first), parseIsoDate(end), this.#zone());
  }

  constructor(api: CalendarApi, options: CalendarOptions = {}) {
    this.#api = api;
    this.#clock = options.clock ?? systemClock;
    this.#zone = options.zone ?? systemTimeZone;
    this.#locale = options.locale ?? (() => "fr");
    this.#storage = options.storage ?? localStore();
    this.#tasks = options.tasks;
    this.view = this.#savedView();
    this.showTasks = this.#savedShowTasks();
    this.tick();
    this.anchor = this.today;
    this.month = startOfMonth(this.anchor);
  }

  /** Vue retenue au lancement précédent ; la semaine sinon. */
  #savedView(): CalendarViewName {
    try {
      const saved = this.#storage?.getItem(CALENDAR_VIEW_KEY);
      return isView(saved) ? saved : "week";
    } catch {
      return "week";
    }
  }

  #saveView(view: CalendarViewName): void {
    try {
      this.#storage?.setItem(CALENDAR_VIEW_KEY, view);
    } catch {
      // Préférence d'affichage : sans conséquence si elle est perdue.
    }
  }

  /** Langue active. */
  get locale(): string {
    return this.#locale();
  }

  get firstDay(): Weekday {
    return firstDayOfWeek(this.#locale());
  }

  /** Jours affichés. */
  get days(): string[] {
    const { first, days } = CALENDAR_VIEWS[this.view].range(this.anchor, this.firstDay);
    return Array.from({ length: days }, (_, i) => addDays(first, i));
  }

  /** Aujourd'hui fait partie des jours affichés. */
  get showsToday(): boolean {
    return this.inPeriod(this.today);
  }

  /** Une série a des occurrences écartées par la borne de Rust. */
  get truncated(): boolean {
    const shown = this.view === "agenda" ? this.planning : this.occurrences;
    return shown.some((o) => o.truncated);
  }

  /** Semaines de la vue mois (six semaines complètes). */
  get gridWeeks(): string[][] {
    return monthGrid(this.anchor, this.firstDay);
  }

  /** Ouvre le jour `day` dans la vue jour (depuis le mois). */
  async openDay(day: string): Promise<void> {
    this.view = "day";
    this.#saveView("day");
    await this.goTo(day);
  }

  /** Lit la page suivante du planning (au défilement) ; sans effet hors
   * du planning, pendant une lecture ou quand il est fini. */
  async loadMore(): Promise<void> {
    const after = this.#planningNext;
    if (this.view !== "agenda" || this.loading || after === null) return;
    await this.#readPlanning(after);
  }

  /** Semaines du mini-calendrier. */
  get monthWeeks(): string[][] {
    return monthGrid(this.month, this.firstDay);
  }

  inPeriod(day: string): boolean {
    const days = this.days;
    const first = days[0];
    return first !== undefined && day >= first && day <= (days.at(-1) ?? first);
  }

  calendarOf(id: number): CalendarDto | null {
    return this.calendars.find((c) => c.id === id) ?? null;
  }

  /** Relit l'heure (ligne de l'heure actuelle, changement de jour). */
  tick(): void {
    const now = this.#clock();
    this.today = civilDate(now);
    this.nowMinutes = now.getHours() * 60 + now.getMinutes();
  }

  /** Ouvre l'agenda sur la période qui contient aujourd'hui. */
  async open(): Promise<void> {
    this.tick();
    await Promise.all([this.loadCalendars(), this.goTo(this.today)]);
  }

  async loadCalendars(): Promise<void> {
    try {
      this.calendars = await this.#api.listCalendars();
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Crée les agendas principaux qui manquent, avec les noms de
   * l'interface ; relit la liste si un agenda a été créé. */
  async ensurePrimary(names: PrimaryCalendarNamesDto): Promise<void> {
    const created = await this.#api.ensurePrimaryCalendars(names);
    if (created > 0) await this.loadCalendars();
  }

  /** Change de vue ; la vue choisie est retenue pour le prochain
   * lancement. */
  async setView(view: CalendarViewName): Promise<void> {
    this.view = view;
    this.#saveView(view);
    await this.load();
  }

  async next(): Promise<void> {
    await this.goTo(CALENDAR_VIEWS[this.view].step(this.anchor, 1));
  }

  async previous(): Promise<void> {
    await this.goTo(CALENDAR_VIEWS[this.view].step(this.anchor, -1));
  }

  async goToday(): Promise<void> {
    this.tick();
    await this.goTo(this.today);
  }

  /** Affiche la période qui contient `day` ; le mini-calendrier montre
   * son mois. */
  async goTo(day: string): Promise<void> {
    this.anchor = day;
    this.month = startOfMonth(day);
    await this.load();
  }

  /** Mois suivant (`1`) ou précédent (`-1`) du mini-calendrier, sans
   * changer la période affichée. */
  showMonth(offset: number): void {
    this.month = addMonths(this.month, offset);
  }

  /** Relit les occurrences de la période affichée ; le planning repart de
   * sa première page. */
  async load(): Promise<void> {
    if (this.view === "agenda") {
      this.planningFrom = this.anchor;
      this.planning = [];
      this.planningEnded = false;
      this.#planningNext = null;
      await this.#readPlanning(null);
      return;
    }
    const request = ++this.#request;
    const days = this.days;
    const first = days[0];
    const last = days.at(-1);
    if (first === undefined || last === undefined) return;
    const end = addDays(last, 1);
    this.loading = true;
    try {
      const [period, tasks] = await Promise.all([
        this.#api.readCalendarPeriod(parseIsoDate(first), parseIsoDate(end), this.#zone()),
        this.#readTasks(first, end),
      ]);
      if (request !== this.#request) return;
      this.occurrences = period.occurrences;
      this.tasks = tasks;
      this.failed = period.failed;
      this.error = null;
    } catch (e) {
      if (request !== this.#request) return;
      this.error = errorText(e);
    } finally {
      if (request === this.#request) this.loading = false;
    }
  }

  /** Lit une page du planning, la première (`after` nul) ou la suivante,
   * et l'ajoute à la liste. */
  async #readPlanning(after: string | null): Promise<void> {
    const request = ++this.#request;
    this.loading = true;
    try {
      const from = this.planningFrom;
      const [page, tasks] = await Promise.all([
        this.#api.readCalendarPlanning(parseIsoDate(from), after, this.#zone(), PLANNING_PAGE),
        // Tâches lues une fois, avec la première page.
        after === null
          ? this.#readTasks(from, addDays(from, PLANNING_TASK_DAYS))
          : Promise.resolve(this.tasks),
      ]);
      if (request !== this.#request) return;
      this.planning = [...this.planning, ...page.occurrences];
      this.tasks = tasks;
      this.failed = after === null ? page.failed : mergeFailed(this.failed, page.failed);
      this.#planningNext = page.next;
      this.planningEnded = page.next === null;
      this.error = null;
    } catch (e) {
      if (request !== this.#request) return;
      this.error = errorText(e);
    } finally {
      if (request === this.#request) this.loading = false;
    }
  }
}

/** Objets en échec de deux pages, chacun une fois. */
function mergeFailed(
  seen: CalendarPeriod["failed"],
  more: CalendarPeriod["failed"],
): CalendarPeriod["failed"] {
  const known = new Set(seen.map((f) => `${f.calendar}\u0000${f.uid}`));
  return [...seen, ...more.filter((f) => !known.has(`${f.calendar}\u0000${f.uid}`))];
}

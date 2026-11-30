// Agenda (runes Svelte 5) : vue affichée (jour, semaine), jours de la
// période, navigation, mini-calendrier, heure actuelle, occurrences lues
// dans le fuseau de l'utilisateur (ADR-018). Les heures murales viennent
// de Rust, qui revalide la période et le fuseau ; aucune décision de
// sécurité ici.

import type {
  Api,
  CalendarDto,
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
  "listCalendars" | "readCalendarPeriod" | "ensurePrimaryCalendars"
>;

/** Vues de l'agenda. Le mois et le planning s'ajouteront ici. */
export type CalendarViewName = "day" | "week";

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
};

export interface CalendarOptions {
  /** Horloge (l'heure du système). */
  clock?: () => Date;
  /** Fuseau IANA de l'utilisateur. */
  zone?: () => string;
  /** Langue active (premier jour de la semaine, format des heures). */
  locale?: () => string;
}

export class CalendarState {
  readonly #api: CalendarApi;
  readonly #clock: () => Date;
  readonly #zone: () => string;
  readonly #locale: () => string;
  /** Lecture la plus récente : une réponse plus ancienne est ignorée. */
  #request = 0;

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

  constructor(api: CalendarApi, options: CalendarOptions = {}) {
    this.#api = api;
    this.#clock = options.clock ?? systemClock;
    this.#zone = options.zone ?? systemTimeZone;
    this.#locale = options.locale ?? (() => "fr");
    this.tick();
    this.anchor = this.today;
    this.month = startOfMonth(this.anchor);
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
    return this.occurrences.some((o) => o.truncated);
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

  async setView(view: CalendarViewName): Promise<void> {
    this.view = view;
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

  /** Relit les occurrences de la période affichée. */
  async load(): Promise<void> {
    const request = ++this.#request;
    const days = this.days;
    const first = days[0];
    const last = days.at(-1);
    if (first === undefined || last === undefined) return;
    const end = addDays(last, 1);
    this.loading = true;
    try {
      const period = await this.#api.readCalendarPeriod(
        parseIsoDate(first),
        parseIsoDate(end),
        this.#zone(),
      );
      if (request !== this.#request) return;
      this.occurrences = period.occurrences;
      this.failed = period.failed;
      this.error = null;
    } catch (e) {
      if (request !== this.#request) return;
      this.error = errorText(e);
    } finally {
      if (request === this.#request) this.loading = false;
    }
  }
}

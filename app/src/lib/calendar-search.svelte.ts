// Recherche dans l'agenda (runes Svelte 5) : requête, résultats lus par
// pages (curseur), ouverture du jour d'un résultat. La requête est
// analysée, exécutée et rangée en Rust (index local, ADR-018) ; aucune
// décision ici.

import type { Api, CalendarOccurrence } from "./ipc/api";
import { errorText } from "./errors";
import { systemTimeZone } from "./calendar-format";

/** Résultats demandés par page. */
export const CALENDAR_SEARCH_PAGE = 30;
/** Attente après la dernière frappe avant de chercher. */
export const CALENDAR_SEARCH_DELAY_MS = 150;

export type CalendarSearchApi = Pick<Api, "searchCalendarEvents">;

export class CalendarSearchState {
  readonly #api: CalendarSearchApi;
  readonly #zone: () => string;
  /** Recherche la plus récente : une réponse plus ancienne est ignorée. */
  #generation = 0;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #next: string | null = null;
  #loading: Promise<void> | null = null;

  /** Résultats affichés à la place de la vue. */
  active = $state(false);
  query = $state("");
  results = $state<CalendarOccurrence[]>([]);
  hasMore = $state(false);
  error = $state<string | null>(null);
  /** La requête affichée a été exécutée (résultats à jour). */
  searched = $state(false);
  /** Incrémenté pour demander le focus du champ. */
  focusRequest = $state(0);

  constructor(api: CalendarSearchApi, zone: () => string = systemTimeZone) {
    this.#api = api;
    this.#zone = zone;
  }

  /** Donne le focus au champ de recherche. */
  open(): void {
    this.focusRequest += 1;
  }

  /** Referme la recherche : requête et résultats effacés, la vue revient. */
  close(): void {
    this.#cancelTimer();
    this.#generation += 1;
    this.active = false;
    this.query = "";
    this.results = [];
    this.hasMore = false;
    this.error = null;
    this.searched = false;
    this.#next = null;
  }

  /** Nouvelle saisie : recherche après une courte pause de frappe ; un
   * champ vidé referme les résultats. */
  setQuery(text: string): void {
    this.query = text;
    this.searched = false;
    this.#cancelTimer();
    if (text.trim() === "") {
      const query = text;
      this.close();
      this.query = query;
      return;
    }
    this.#timer = setTimeout(() => {
      this.#timer = null;
      void this.submit();
    }, CALENDAR_SEARCH_DELAY_MS);
  }

  /** Cherche tout de suite (Entrée) : première page. */
  async submit(): Promise<void> {
    this.#cancelTimer();
    if (this.query.trim() === "") return;
    const generation = ++this.#generation;
    this.active = true;
    try {
      const page = await this.#api.searchCalendarEvents(
        this.query,
        this.#zone(),
        null,
        CALENDAR_SEARCH_PAGE,
      );
      if (generation !== this.#generation) return;
      this.results = page.occurrences;
      this.#next = page.next;
      this.hasMore = page.next !== null;
      this.error = null;
      this.searched = true;
    } catch (e) {
      if (generation !== this.#generation) return;
      this.results = [];
      this.#next = null;
      this.hasMore = false;
      this.error = errorText(e);
      this.searched = true;
    }
  }

  /** Page suivante (au défilement, ou « Afficher la suite »). */
  loadMore(): Promise<void> {
    const after = this.#next;
    if (after === null) return Promise.resolve();
    this.#loading ??= (async () => {
      const generation = this.#generation;
      try {
        const page = await this.#api.searchCalendarEvents(
          this.query,
          this.#zone(),
          after,
          CALENDAR_SEARCH_PAGE,
        );
        if (generation !== this.#generation) return;
        this.results = [...this.results, ...page.occurrences];
        this.#next = page.next;
        this.hasMore = page.next !== null;
      } catch (e) {
        if (generation === this.#generation) this.error = errorText(e);
      } finally {
        this.#loading = null;
      }
    })();
    return this.#loading;
  }

  /** Jour où ouvrir un résultat : celui de son début, dans le fuseau de
   * l'utilisateur. */
  static dayOf(result: CalendarOccurrence): string {
    return result.start.slice(0, 10);
  }

  #cancelTimer(): void {
    if (this.#timer !== null) {
      clearTimeout(this.#timer);
      this.#timer = null;
    }
  }
}

/** Résultats à venir (ou en cours), ou passés, dans l'ordre reçu. */
export interface SearchSection {
  past: boolean;
  items: CalendarOccurrence[];
}

/** Sections des résultats (Rust rend les résultats à venir d'abord) :
 * un résultat est passé s'il finit au plus tard à `now` (heure murale
 * `AAAA-MM-JJTHH:MM:SS` dans le fuseau de l'utilisateur). */
export function searchSections(results: CalendarOccurrence[], now: string): SearchSection[] {
  const sections: SearchSection[] = [];
  for (const result of results) {
    const past = result.end <= now && result.start < now;
    const last = sections.at(-1);
    if (last !== undefined && last.past === past) last.items.push(result);
    else sections.push({ past, items: [result] });
  }
  return sections;
}

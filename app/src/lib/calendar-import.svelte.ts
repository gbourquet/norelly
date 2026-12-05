// Import d'un agenda (runes Svelte 5, ADR-018) : aperçu d'un fichier
// choisi dans le sélecteur du système, choix de l'agenda de destination
// (existant, ou nouveau) pour ses événements et de la liste (« Mes
// tâches » d'office) pour ses tâches, confirmation. Fichier lu, objets
// validés et doublons décidés par Rust : l'interface n'affiche que les
// chiffres de l'aperçu, pour l'agenda et la liste choisis.

import type {
  Api,
  CalendarDto,
  CalendarImportCountsDto,
  CalendarImportDestinationDto,
  CalendarImportOutcomeDto,
  CalendarImportPreviewDto,
  CalendarOwnerDto,
  TaskImportTargetDto,
} from "./ipc/api";
import { errorText } from "./errors";
import { CALENDAR_COLORS } from "./calendar-manage.svelte";

export type CalendarImportApi = Pick<
  Api,
  | "previewCalendarImport"
  | "previewCalendarAttachmentImport"
  | "applyCalendarImport"
  | "discardCalendarImport"
  | "ensureDefaultTaskList"
>;

export interface CalendarImportOptions {
  /** Nom de « Mes tâches » dans la langue de l'interface : la liste est
   * créée si elle manque, pour recevoir les tâches d'un fichier. */
  defaultTaskList?: () => string;
}

/** Agenda de destination : un agenda existant, ou un nouvel agenda. */
export type ImportTarget = number | "new";

/** Nom proposé pour un nouvel agenda : celui du fichier, sans extension. */
function nameOf(fileName: string): string {
  const dot = fileName.lastIndexOf(".");
  return (dot > 0 ? fileName.slice(0, dot) : fileName).trim();
}

export class CalendarImportState {
  readonly #api: CalendarImportApi;
  /** Aperçu en attente de confirmation. */
  preview = $state<CalendarImportPreviewDto | null>(null);
  target = $state<ImportTarget>("new");
  /** Nouvel agenda : nom, couleur, propriétaire. */
  newName = $state("");
  newColor = $state(CALENDAR_COLORS[0]?.hex ?? "#3366cc");
  newOwner = $state<CalendarOwnerDto>({ kind: "this_computer" });
  /** Liste où mettre les tâches du fichier. */
  taskList = $state<number | null>(null);
  busy = $state(false);
  error = $state<string | null>(null);

  /** Le fichier porte des événements. */
  readonly hasEvents = $derived((this.preview?.events ?? 0) > 0);
  /** Listes où mettre les tâches du fichier, s'il en porte. */
  readonly taskLists = $derived<TaskImportTargetDto[]>(this.preview?.tasks?.lists ?? []);
  /** Bilan des tâches dans la liste choisie. */
  readonly taskCounts = $derived.by<CalendarImportCountsDto | null>(() => {
    const list = this.taskList;
    return this.taskLists.find((l) => l.list === list)?.counts ?? null;
  });

  /** Bilan dans l'agenda choisi (aucun pour un fichier sans événement). */
  readonly counts = $derived.by<CalendarImportCountsDto | null>(() => {
    const preview = this.preview;
    if (preview === null || preview.events === 0) return null;
    if (this.target === "new") return preview.new_calendar;
    const target = this.target;
    return preview.calendars.find((c) => c.calendar === target)?.counts ?? null;
  });
  /** Titres des événements de l'agenda choisi que l'import modifierait. */
  readonly updatedTitles = $derived.by<string[]>(() => {
    const preview = this.preview;
    const target = this.target;
    if (preview === null || target === "new") return [];
    return preview.calendars.find((c) => c.calendar === target)?.updated_titles ?? [];
  });
  /** Rien à ajouter ni à mettre à jour, ni dans l'agenda ni dans la
   * liste choisis. */
  readonly nothingToImport = $derived.by(() => {
    if (this.preview === null) return false;
    const writes = (c: CalendarImportCountsDto | null) => (c === null ? 0 : c.added + c.updated);
    return writes(this.counts) + writes(this.taskCounts) === 0;
  });
  readonly canImport = $derived(
    this.preview !== null &&
      !this.busy &&
      !this.nothingToImport &&
      (!this.hasEvents ||
        (this.counts !== null && (this.target !== "new" || this.newName.trim() !== ""))) &&
      (this.taskLists.length === 0 || this.taskCounts !== null),
  );

  readonly #defaultTaskList: (() => string) | undefined;

  constructor(api: CalendarImportApi, options: CalendarImportOptions = {}) {
    this.#api = api;
    this.#defaultTaskList = options.defaultTaskList;
  }

  /** « Mes tâches » créée si elle manque, avant l'aperçu ; un échec est
   * sans conséquence (l'aperçu propose alors les listes existantes). */
  async #ensureTaskList(): Promise<void> {
    if (this.#defaultTaskList === undefined) return;
    await this.#api.ensureDefaultTaskList(this.#defaultTaskList()).catch(() => false);
  }

  /** Ouvre le sélecteur ; vrai si un aperçu est à afficher, faux si
   * l'utilisateur annule. L'agenda proposé est le premier de `calendars`
   * (un nouvel agenda s'il n'y en a pas). Un fichier refusé lève l'erreur
   * (code traduit par l'appelant). */
  async choose(title: string, filter: string, calendars: CalendarDto[]): Promise<boolean> {
    await this.#ensureTaskList();
    return this.#show(await this.#api.previewCalendarImport(title, filter), calendars, false);
  }

  /** Affiche l'aperçu `preview` (aucun si `null`) ; l'agenda proposé est
   * le premier de `calendars`, sauf pour une pièce jointe (`fromMail`)
   * qui modifierait des événements d'un agenda : un nouvel agenda est
   * alors proposé, l'utilisateur choisit lui-même d'écraser les siens. */
  #show(
    preview: CalendarImportPreviewDto | null,
    calendars: CalendarDto[],
    fromMail: boolean,
  ): boolean {
    this.error = null;
    this.busy = false;
    this.preview = preview;
    if (preview === null) return false;
    const first = calendars.find((c) => preview.calendars.some((t) => t.calendar === c.id));
    const wouldUpdate = preview.calendars.some((t) => t.counts.updated > 0);
    this.target = fromMail && wouldUpdate ? "new" : (first?.id ?? "new");
    this.newName = nameOf(preview.file_name);
    this.newColor = CALENDAR_COLORS[0]?.hex ?? "#3366cc";
    this.newOwner = { kind: "this_computer" };
    const lists = preview.tasks?.lists ?? [];
    this.taskList = (lists.find((l) => l.is_default) ?? lists[0])?.list ?? null;
    return true;
  }

  /** Chiffre l'import du fichier d'agenda joint `part` du message
   * `message` ; vrai si un aperçu est à afficher, faux s'il ne propose
   * rien. */
  async fromAttachment(message: number, part: string, calendars: CalendarDto[]): Promise<boolean> {
    await this.#ensureTaskList();
    return this.#show(
      await this.#api.previewCalendarAttachmentImport(message, part),
      calendars,
      true,
    );
  }

  /** Importe l'aperçu dans l'agenda choisi ; renvoie le bilan, sinon
   * `null` (erreur affichée, aperçu gardé pour réessayer). */
  async confirm(): Promise<CalendarImportOutcomeDto | null> {
    const preview = this.preview;
    if (preview === null) return null;
    const destination: CalendarImportDestinationDto | null = !this.hasEvents
      ? null
      : this.target === "new"
        ? { kind: "new", owner: this.newOwner, name: this.newName, color: this.newColor }
        : { kind: "existing", calendar: this.target };
    const taskList = this.taskLists.length > 0 ? this.taskList : null;
    this.busy = true;
    this.error = null;
    try {
      const outcome = await this.#api.applyCalendarImport(preview.token, destination, taskList);
      this.preview = null;
      return outcome;
    } catch (e) {
      this.error = errorText(e);
      return null;
    } finally {
      this.busy = false;
    }
  }

  /** Oublie l'aperçu (dialogue fermé), ici et en Rust qui en libère les
   * objets ; la fermeture n'attend pas Rust, dont l'échec est sans effet
   * visible (les objets seront remplacés par le prochain aperçu). */
  close(): void {
    const preview = this.preview;
    if (preview !== null) {
      this.#api.discardCalendarImport(preview.token).catch(() => undefined);
    }
    this.preview = null;
    this.error = null;
    this.busy = false;
  }
}

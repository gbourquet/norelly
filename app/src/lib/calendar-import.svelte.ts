// Import d'un agenda (runes Svelte 5, ADR-018) : aperçu d'un fichier
// choisi dans le sélecteur du système, choix de l'agenda de destination
// (existant, ou nouveau), confirmation. Fichier lu, événements validés et
// doublons décidés par Rust : l'interface n'affiche que les chiffres de
// l'aperçu, pour l'agenda choisi.

import type {
  Api,
  CalendarDto,
  CalendarImportCountsDto,
  CalendarImportDestinationDto,
  CalendarImportOutcomeDto,
  CalendarImportPreviewDto,
  CalendarOwnerDto,
} from "./ipc/api";
import { errorText } from "./errors";
import { CALENDAR_COLORS } from "./calendar-manage.svelte";

export type CalendarImportApi = Pick<
  Api,
  | "previewCalendarImport"
  | "previewCalendarAttachmentImport"
  | "applyCalendarImport"
  | "discardCalendarImport"
>;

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
  busy = $state(false);
  error = $state<string | null>(null);

  /** Bilan dans l'agenda choisi. */
  readonly counts = $derived.by<CalendarImportCountsDto | null>(() => {
    const preview = this.preview;
    if (preview === null) return null;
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
  /** Rien à ajouter ni à mettre à jour dans l'agenda choisi. */
  readonly nothingToImport = $derived(
    this.counts !== null && this.counts.added + this.counts.updated === 0,
  );
  readonly canImport = $derived(
    this.counts !== null &&
      !this.busy &&
      !this.nothingToImport &&
      (this.target !== "new" || this.newName.trim() !== ""),
  );

  constructor(api: CalendarImportApi) {
    this.#api = api;
  }

  /** Ouvre le sélecteur ; vrai si un aperçu est à afficher, faux si
   * l'utilisateur annule. L'agenda proposé est le premier de `calendars`
   * (un nouvel agenda s'il n'y en a pas). Un fichier refusé lève l'erreur
   * (code traduit par l'appelant). */
  async choose(title: string, filter: string, calendars: CalendarDto[]): Promise<boolean> {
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
    return true;
  }

  /** Chiffre l'import du fichier d'agenda joint `part` du message
   * `message` ; vrai si un aperçu est à afficher, faux s'il ne propose
   * rien. */
  async fromAttachment(message: number, part: string, calendars: CalendarDto[]): Promise<boolean> {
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
    const destination: CalendarImportDestinationDto =
      this.target === "new"
        ? { kind: "new", owner: this.newOwner, name: this.newName, color: this.newColor }
        : { kind: "existing", calendar: this.target };
    this.busy = true;
    this.error = null;
    try {
      const outcome = await this.#api.applyCalendarImport(preview.token, destination);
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

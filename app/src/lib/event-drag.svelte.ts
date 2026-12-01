// Glisser un événement dans les vues jour et semaine (runes Svelte 5) :
// le déplacer, ou tirer son bord bas pour changer sa fin, au quart d'heure
// près ; une journée entière se déplace par jour dans le bandeau. Un
// raccourci de la souris : tout se fait aussi depuis le dialogue de
// l'événement. Au relâcher, l'événement lu est modifié par le même
// chemin que le dialogue (`formOf`, `draftOf`, puis `updateCalendarEvent`
// ou, pour une occurrence d'une série, la question de portée et
// `updateCalendarOccurrence`) ; Rust revalide tout (ADR-018).

import type { Api, CalendarEventDto, CalendarOccurrence } from "./ipc/api";
import {
  movedBandSpan,
  movedSpan,
  resizedSpan,
  shiftedForm,
  spanDelta,
  type GridPoint,
  type Span,
} from "./calendar-drag";
import { DRAG_THRESHOLD, type PointerGrab } from "./drag-move.svelte";
import { draftOf, formOf } from "./event-editor.svelte";
import { errorText } from "./errors";
import type { EditScope, ScopeQuestion } from "./recurring-scope.svelte";

export type EventDragApi = Pick<
  Api,
  "getCalendarEvent" | "getCalendarOccurrence" | "updateCalendarEvent" | "updateCalendarOccurrence"
>;

/** Ce que fait le glisser : déplacer dans la grille des heures, tirer le
 * bord bas, déplacer une barre du bandeau (par jour). */
export type EventDragMode = "move" | "resize" | "band";

export interface EventDragOptions {
  /** Fuseau IANA de l'utilisateur. */
  zone: () => string;
  /** Question « cet événement / les suivants / tous » (celle du dialogue). */
  scope: ScopeQuestion;
  /** Après un enregistrement : relire la grille. */
  onSaved: () => Promise<void> | void;
}

/** Appui en cours, jusqu'au relâcher. */
interface Pressed {
  occurrence: CalendarOccurrence;
  mode: EventDragMode;
  x: number;
  y: number;
  grab: GridPoint;
  /** Lecture de l'événement, lancée quand le glisser commence. */
  event: Promise<CalendarEventDto> | null;
  /** Glisser annulé (Échap, lecture seule) : le relâcher n'écrit rien. */
  cancelled: boolean;
}

const sameSpan = (a: Span, b: Span): boolean => a.start === b.start && a.end === b.end;

export class EventDrag {
  readonly #api: EventDragApi;
  readonly #options: EventDragOptions;
  #pressed: Pressed | null = null;
  #suppress = false;
  #suppressTimer: ReturnType<typeof setTimeout> | null = null;

  /** Événement glissé (ou en cours d'enregistrement) ; `null` sinon. */
  occurrence = $state.raw<CalendarOccurrence | null>(null);
  mode = $state<EventDragMode>("move");
  /** Position proposée, affichée en fantôme. */
  preview = $state.raw<Span | null>(null);
  /** Enregistrement en cours. */
  saving = $state(false);
  /** Refus de l'enregistrement (texte de l'erreur). */
  error = $state<string | null>(null);
  /** L'événement glissé est en lecture seule : rien n'a changé. */
  readOnly = $state(false);

  constructor(api: EventDragApi, options: EventDragOptions) {
    this.#api = api;
    this.#options = options;
  }

  /** Un glisser est engagé (au-delà du seuil), pas encore relâché. */
  get dragging(): boolean {
    return this.preview !== null && !this.saving;
  }

  /** Bouton enfoncé sur un événement (`mode` : ce que fait le glisser), au
   * point `point` de la grille. À la souris ou au stylet seulement : au
   * doigt, la grille défile. Ignoré pendant un enregistrement. */
  press(
    occurrence: CalendarOccurrence,
    mode: EventDragMode,
    pointer: PointerGrab,
    point: GridPoint,
  ): void {
    if (this.saving) return;
    if (pointer.pointerType !== "mouse" && pointer.pointerType !== "pen") return;
    this.#reset();
    this.error = null;
    this.readOnly = false;
    this.#setSuppress(false);
    this.#pressed = {
      occurrence,
      mode,
      x: pointer.clientX,
      y: pointer.clientY,
      grab: point,
      event: null,
      cancelled: false,
    };
  }

  /** Pointeur déplacé en (`x`, `y`), au point `point` de la grille (`null`
   * hors de la grille : l'aperçu reste où il est). */
  move(x: number, y: number, point: GridPoint | null): void {
    const pressed = this.#pressed;
    if (pressed === null || pressed.cancelled || this.saving) return;
    if (pressed.event === null) {
      if (Math.hypot(x - pressed.x, y - pressed.y) < DRAG_THRESHOLD) return;
      this.#begin(pressed);
    }
    if (point === null) return;
    const o = pressed.occurrence;
    this.preview =
      pressed.mode === "resize"
        ? resizedSpan(o, point)
        : pressed.mode === "band"
          ? movedBandSpan(o, pressed.grab.day, point.day)
          : movedSpan(o, pressed.grab, point);
  }

  /** Le glisser commence : l'événement est lu tout de suite ; en lecture
   * seule, le glisser s'arrête. */
  #begin(pressed: Pressed): void {
    const o = pressed.occurrence;
    const zone = this.#options.zone();
    const key = o.recurrence_id ?? null;
    const event =
      key === null
        ? this.#api.getCalendarEvent(o.calendar, o.uid, zone)
        : this.#api.getCalendarOccurrence(o.calendar, o.uid, key, zone);
    pressed.event = event;
    this.occurrence = o;
    this.mode = pressed.mode;
    this.preview = { start: o.start, end: o.end };
    event.then(
      (read) => {
        if (!read.editable && this.#pressed === pressed) {
          pressed.cancelled = true;
          this.readOnly = true;
          this.occurrence = null;
          this.preview = null;
        }
      },
      () => undefined,
    );
  }

  /** Bouton relâché : enregistre la position proposée (après la question
   * de portée pour une occurrence d'une série) ; vrai si elle est
   * enregistrée. Refus, lecture seule ou question annulée : la grille
   * revient en place. */
  async release(): Promise<boolean> {
    const pressed = this.#pressed;
    const preview = this.preview;
    this.#pressed = null;
    this.#setSuppress(pressed !== null && pressed.event !== null);
    if (pressed === null || pressed.event === null || pressed.cancelled || preview === null) {
      this.#reset();
      return false;
    }
    const o = pressed.occurrence;
    if (sameSpan(o, preview)) {
      this.#reset();
      return false;
    }
    this.saving = true;
    try {
      const event = await pressed.event;
      if (!event.editable) {
        this.readOnly = true;
        return false;
      }
      const zone = this.#options.zone();
      const delta = spanDelta(o, preview);
      const draft = draftOf(shiftedForm(formOf(event), delta.start, delta.end), zone);
      const key = o.recurrence_id ?? null;
      if (key === null) {
        await this.#api.updateCalendarEvent(o.calendar, o.uid, o.calendar, draft);
      } else {
        const scope: EditScope | null = await this.#options.scope.ask("edit");
        if (scope === null) return false;
        await this.#api.updateCalendarOccurrence(
          o.calendar,
          o.uid,
          { occurrence: event.occurrence ?? key, scope },
          o.calendar,
          zone,
          draft,
        );
      }
      await this.#options.onSaved();
      return true;
    } catch (e) {
      this.error = errorText(e);
      return false;
    } finally {
      this.saving = false;
      this.#reset();
    }
  }

  /** Glisser abandonné (Échap) : la grille revient en place ; le relâcher
   * qui suit n'écrit rien et son clic n'ouvre pas la fiche. */
  cancel(): void {
    const pressed = this.#pressed;
    if (pressed === null || this.saving) return;
    if (pressed.event === null) this.#pressed = null;
    else pressed.cancelled = true;
    this.occurrence = null;
    this.preview = null;
  }

  /** Vrai une fois juste après un glisser : le clic qui suit le relâcher
   * n'ouvre pas la fiche. */
  suppressClick(): boolean {
    const suppress = this.#suppress;
    this.#setSuppress(false);
    return suppress;
  }

  /** Le clic qui suit le relâcher arrive dans la même suite d'événements :
   * passé ce moment, plus rien n'est avalé. */
  #setSuppress(value: boolean): void {
    if (this.#suppressTimer !== null) clearTimeout(this.#suppressTimer);
    this.#suppressTimer = null;
    this.#suppress = value;
    if (value) {
      this.#suppressTimer = setTimeout(() => {
        this.#suppressTimer = null;
        this.#suppress = false;
      }, 0);
    }
  }

  #reset(): void {
    this.#pressed = null;
    this.occurrence = null;
    this.preview = null;
  }
}

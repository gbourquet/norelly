// Prévenir les participants d'une réunion que l'utilisateur organise,
// quand il la modifie ou la supprime (runes Svelte 5) : la question
// « Prévenir les participants ? » (`NoticeQuestion`, affichée par
// `AttendeeNoticeDialog`), les réunions concernées et le décompte des
// réponses montré sur la fiche. Rust décide des messages envoyés (mise à
// jour à tous, annulation aux participants retirés) et ignore la demande
// sur un événement que l'utilisateur n'organise pas.
import type { CalendarEventDto } from "./ipc/api";

/** Ce que l'on fait de la réunion. */
export type NoticeAction = "edit" | "delete";
/** Prévenir les participants, ou non. */
export type NoticeChoice = "send" | "skip";

export class NoticeQuestion {
  open = $state(false);
  action = $state<NoticeAction>("edit");
  #resolve: ((choice: NoticeChoice | null) => void) | null = null;

  /** Pose la question ; rend le choix, ou `null` (annulée). Une question
   * encore ouverte est annulée. */
  ask(action: NoticeAction): Promise<NoticeChoice | null> {
    this.#settle(null);
    this.action = action;
    this.open = true;
    return new Promise((resolve) => {
      this.#resolve = resolve;
    });
  }

  answer(choice: NoticeChoice): void {
    this.#settle(choice);
  }

  cancel(): void {
    this.#settle(null);
  }

  #settle(choice: NoticeChoice | null): void {
    const resolve = this.#resolve;
    this.#resolve = null;
    this.open = false;
    resolve?.(choice);
  }
}

type Meeting = Pick<CalendarEventDto, "organizer" | "organizer_account" | "attendees">;

/** Participants hors l'organisateur. */
export function guests(event: Meeting): Meeting["attendees"] {
  const organizer = event.organizer?.address.toLowerCase() ?? null;
  return event.attendees.filter((a) => a.address.toLowerCase() !== organizer);
}

/** Réunion organisée par un compte de l'utilisateur, avec au moins un
 * autre participant. */
export function notifiable(event: Meeting | null): boolean {
  return event !== null && event.organizer_account !== null && guests(event).length > 0;
}

/** Réponses des participants (hors l'organisateur) : oui, peut-être,
 * non, et sans réponse (délégation comprise). */
export function responseCounts(event: Meeting): {
  accepted: number;
  tentative: number;
  declined: number;
  waiting: number;
} {
  const counts = { accepted: 0, tentative: 0, declined: 0, waiting: 0 };
  for (const guest of guests(event)) {
    switch (guest.response) {
      case "accepted":
      case "tentative":
      case "declined":
        counts[guest.response] += 1;
        break;
      default:
        counts.waiting += 1;
    }
  }
  return counts;
}

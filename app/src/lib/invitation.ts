// Carte d'une invitation reçue (en tête du message qui la porte). Les
// décisions (organisateur vérifié, réponse de l'utilisateur, conflits)
// sont prises en Rust ; ce module ne fait que les présenter. Les textes de
// l'invitation sont affichés échappés par Svelte.

import { m } from "./paraglide/messages.js";
import { addDays } from "./calendar-dates";
import { eventWhen } from "./event-editor.svelte";
import type { Invitation, InvitationParticipant } from "./ipc/api";

/** Participants montrés sur la carte avant « et N autres ». */
export const SHOWN_ATTENDEES = 8;

/** Quand a lieu l'invitation (première occurrence), heures déjà dans le
 * fuseau de l'utilisateur ; `null` si Rust n'a pu le calculer. */
export function invitationWhen(card: Invitation, locale: string): string | null {
  if (card.start === null || card.end === null) return null;
  if (card.all_day) {
    const first = card.start.slice(0, 10);
    const after = card.end.slice(0, 10);
    // La fin d'une journée entière est exclue (lendemain à minuit).
    const last = after > first ? addDays(after, -1) : first;
    return eventWhen({ kind: "all_day", first, last }, locale);
  }
  return eventWhen(
    { kind: "timed", start: card.start, start_zone: "", end: card.end, end_zone: "" },
    locale,
  );
}

/** Quand a lieu un événement en conflit (heures murales du fuseau de
 * l'utilisateur). */
export function conflictWhen(conflict: Invitation["conflicts"][number], locale: string): string {
  return eventWhen(
    { kind: "timed", start: conflict.start, start_zone: "", end: conflict.end, end_zone: "" },
    locale,
  );
}

/** Avertissement sur l'organisateur, décidé en Rust ; `null` sinon. */
export function organizerWarning(card: Invitation): string | null {
  switch (card.organizer_check) {
    case "mismatch":
      return m.invitation_warning_mismatch({ organizer: card.organizer?.address ?? "?" });
    case "forged":
      return m.invitation_warning_forged();
    case "authenticated":
    case "unverified":
      return null;
  }
}

/** Nom d'un participant, sinon son adresse. */
export function participantLabel(p: InvitationParticipant): string {
  return p.name.trim() === "" ? p.address : p.name;
}

/** Libellé d'une réponse. */
export function responseLabel(partstat: InvitationParticipant["partstat"]): string {
  switch (partstat) {
    case "needs_action":
      return m.invitation_response_needs_action();
    case "accepted":
      return m.invitation_response_accepted();
    case "declined":
      return m.invitation_response_declined();
    case "tentative":
      return m.invitation_response_tentative();
    case "delegated":
      return m.invitation_response_delegated();
  }
}

/** Titre de la carte selon la méthode. */
export function invitationHeading(card: Invitation): string {
  switch (card.method) {
    case "request":
      return m.invitation_heading_request();
    case "reply":
      return m.invitation_heading_reply();
    case "cancel":
      return m.invitation_heading_cancel();
    case "counter":
      return m.invitation_heading_counter();
    case "decline_counter":
      return m.invitation_heading_declinecounter();
    case "publish":
    case "add":
    case "refresh":
      return m.invitation_heading_other();
  }
}

/** Premiers participants (l'utilisateur d'abord) et nombre des autres. */
export function shownAttendees(card: Invitation): { list: InvitationParticipant[]; more: number } {
  const ordered = [
    ...card.attendees.filter((a) => a.is_self),
    ...card.attendees.filter((a) => !a.is_self),
  ];
  return {
    list: ordered.slice(0, SHOWN_ATTENDEES),
    more: Math.max(0, ordered.length - SHOWN_ATTENDEES),
  };
}

// Carte d'une invitation reçue (en tête du message qui la porte). Les
// décisions (organisateur vérifié, réponse de l'utilisateur, conflits)
// sont prises en Rust ; ce module ne fait que les présenter. Les textes de
// l'invitation sont affichés échappés par Svelte.

import { m } from "./paraglide/messages.js";
import { addDays } from "./calendar-dates";
import { eventWhen } from "./event-editor.svelte";
import { formatDay, formatTime } from "./calendar-format";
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
  // Une proposition d'horaire vient d'un participant, pas de
  // l'organisateur : Rust a vérifié l'expéditeur parmi les participants.
  if (card.method === "counter") return card.counter ? null : m.proposal_warning_unknown();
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

const LONG_DAY: Intl.DateTimeFormatOptions = {
  weekday: "long",
  day: "numeric",
  month: "long",
  year: "numeric",
};

type InvitationChange = Invitation["review"]["changes"][number];

/** Marque d'une mise à jour d'une invitation déjà connue ; `null` sinon. */
export function invitationBadge(card: Invitation): string | null {
  return card.review.is_update ? m.invitation_badge_update() : null;
}

/** Horaire précédent (heures murales du fuseau de l'utilisateur) ; `null`
 * s'il est illisible. */
function previousWhen(change: Extract<InvitationChange, { kind: "time" }>, locale: string) {
  const start = change.previous_start;
  if (start === null) return null;
  const end = change.previous_end;
  if (change.all_day) {
    const first = start.slice(0, 10);
    const after = end?.slice(0, 10) ?? first;
    const last = after > first ? addDays(after, -1) : first;
    return eventWhen({ kind: "all_day", first, last }, locale);
  }
  if (end === null) {
    return m.invitation_change_moment({
      day: formatDay(start.slice(0, 10), locale, LONG_DAY),
      time: formatTime(start, locale),
    });
  }
  return eventWhen({ kind: "timed", start, start_zone: "", end, end_zone: "" }, locale);
}

/** Une ligne par changement depuis la version précédente, avec la valeur
 * précédente quand elle se montre. */
export function changeLines(card: Invitation, locale: string): string[] {
  return card.review.changes.map((change) => {
    switch (change.kind) {
      case "time": {
        const before = previousWhen(change, locale);
        return before === null
          ? m.invitation_change_time()
          : m.invitation_change_time_before({ before });
      }
      case "title":
        return change.previous.trim() === ""
          ? m.invitation_change_title_added()
          : m.invitation_change_title_before({ before: change.previous });
      case "location":
        return change.previous.trim() === ""
          ? m.invitation_change_location_added()
          : m.invitation_change_location_before({ before: change.previous });
      case "repeat":
        return m.invitation_change_repeat();
      case "description":
        return m.invitation_change_description();
      case "conference":
        return m.invitation_change_conference();
    }
  });
}

/** Où en est l'agenda par rapport à cette invitation (décidé en Rust) ;
 * `null` quand la carte suffit (invitation nouvelle, à jour). */
export function reviewNote(card: Invitation): string | null {
  switch (card.review.standing) {
    case "outdated":
      return m.invitation_outdated();
    case "not_applied":
      return m.invitation_not_applied();
    case "absent":
      // Refusée : l'état de la carte le dit déjà.
      return card.own === "declined" ? null : m.invitation_absent();
    case "current":
      if (card.method === "cancel") return m.invitation_marked_cancelled();
      return card.review.is_update ? m.invitation_up_to_date() : null;
  }
}
/** Réponse à une invitation : Accepter, Peut-être, Refuser. */
export type InvitationResponse = "accept" | "tentative" | "decline";

/** Message de réponse à l'organisateur, revalidé par Rust. */
export interface InvitationReply {
  subject: string;
  text: string;
  comment: string;
}

/** Sujet et texte de la réponse, dans la langue de l'utilisateur, et le
 * commentaire saisi. */
export function replyTexts(
  card: Invitation,
  response: InvitationResponse,
  comment: string,
): InvitationReply {
  const title = card.title.trim() === "" ? m.invitation_untitled() : card.title;
  const texts = {
    accept: [m.invitation_reply_subject_accepted, m.invitation_reply_text_accepted],
    tentative: [m.invitation_reply_subject_tentative, m.invitation_reply_text_tentative],
    decline: [m.invitation_reply_subject_declined, m.invitation_reply_text_declined],
  } as const;
  const [subject, text] = texts[response];
  return { subject: subject({ title }), text: text({ title }), comment: comment.trim() };
}

/** Réponse déjà choisie par l'utilisateur, d'après Rust ; `null` s'il n'a
 * pas répondu. */
export function chosenResponse(card: Invitation): InvitationResponse | null {
  switch (card.own) {
    case "accepted":
      return "accept";
    case "tentative":
      return "tentative";
    case "declined":
      return "decline";
    default:
      return null;
  }
}

/** État de l'invitation dans l'agenda ; `null` si elle n'y est pas. */
export function calendarState(card: Invitation): string | null {
  // Refusée : l'événement a quitté l'agenda, la réponse reste montrée.
  if (card.own === "declined") return m.invitation_declined_state();
  if (card.in_calendar === null) return null;
  if (card.pending) return m.invitation_pending();
  return m.invitation_in_calendar();
}

/** À qui partira la réponse (l'organisateur, d'après Rust) ; `null` si
 * Rust ne le donne pas. */
export function replyRecipientNote(card: Invitation): string | null {
  return card.reply_to === null ? null : m.invitation_reply_to({ address: card.reply_to });
}

/** Pourquoi les réponses sont indisponibles (décidé en Rust) ; `null`
 * sinon. */
export function withheldNote(card: Invitation): string | null {
  return card.responses_withheld ? m.invitation_responses_withheld() : null;
}

/** Commentaire envoyé avec la dernière réponse ; `null` sans
 * commentaire. */
export function sentCommentNote(card: Invitation): string | null {
  return card.response_comment === ""
    ? null
    : m.invitation_sent_comment({ comment: card.response_comment });
}

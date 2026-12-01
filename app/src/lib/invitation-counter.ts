// Proposition d'un autre horaire reçue par l'organisateur d'une réunion.
// Rust décide (participant connu, réunion organisée par le compte, état de
// la proposition) ; ce module présente l'état, l'horaire actuel, et écrit
// le sujet et le texte lisible des messages envoyés (ADR-011 : Rust
// n'écrit aucun texte destiné à l'utilisateur). Le texte lisible sert aux
// participants dont l'agenda ignore les propositions.

import { m } from "./paraglide/messages.js";
import { invitationWhen } from "./invitation";
import type { Invitation } from "./ipc/api";

export type CounterState = NonNullable<Invitation["counter"]>["state"];

/** Où en est la proposition ; `null` tant qu'elle est à traiter. */
export function counterStateText(state: CounterState): string | null {
  switch (state) {
    case "pending":
      return null;
    case "accepted":
      return m.proposal_state_accepted();
    case "declined":
      return m.proposal_state_declined();
    case "outdated":
      return m.proposal_state_outdated();
    case "unsupported":
      return m.proposal_state_unsupported();
  }
}

/** Horaire actuel de la réunion (heures murales du fuseau de
 * l'utilisateur) ; `null` s'il est inconnu. */
export function currentWhen(card: Invitation, locale: string): string | null {
  const counter = card.counter;
  if (counter === null || counter.current_start === null || counter.current_end === null) {
    return null;
  }
  return invitationWhen(
    { ...card, start: counter.current_start, end: counter.current_end },
    locale,
  );
}

/** Sujet et texte lisible du message envoyé à l'acceptation (`accept` :
 * le nouvel horaire, à tous les participants) ou au refus (l'horaire
 * maintenu, au participant) de la proposition. */
export function counterMail(
  card: Invitation,
  locale: string,
  accept: boolean,
): { subject: string; text: string } {
  const title = oneLine(card.title) || m.invitation_untitled();
  if (accept) {
    const when = invitationWhen(card, locale) ?? m.invitation_when_unknown();
    return {
      subject: m.proposal_mail_accept_subject({ title }),
      text: m.proposal_mail_accept_text({ title, when }),
    };
  }
  const when = currentWhen(card, locale) ?? m.invitation_when_unknown();
  return {
    subject: m.proposal_mail_decline_subject({ title }),
    text: m.proposal_mail_decline_text({ title, when }),
  };
}

/** Texte sur une ligne, blancs autour retirés (un sujet n'a qu'une
 * ligne). */
function oneLine(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

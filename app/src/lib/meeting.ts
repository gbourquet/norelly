// Réunion organisée depuis le dialogue d'un événement : compte qui envoie
// les invitations (proposé d'après l'agenda), sujet et texte de
// l'invitation, écrits dans la langue de l'utilisateur (ADR-011) et
// lisibles par les clients qui ne comprennent pas les invitations. Rust
// revalide le sujet (une ligne) et borne le texte.
import type { AccountDto, AttendeeNoticeDto, CalendarDto } from "./ipc/api";
import { formWhen, type EventForm } from "./event-editor.svelte";
import { m } from "./paraglide/messages.js";

/** Compte proposé pour envoyer les invitations d'un événement de l'agenda
 * `calendar` : celui de l'agenda, sinon (« Sur cet ordinateur ») le
 * premier compte ; `null` sans compte. */
export function defaultSender(
  calendar: number | null,
  calendars: CalendarDto[],
  accounts: AccountDto[],
): number | null {
  const owner = calendars.find((c) => c.id === calendar)?.owner;
  if (owner?.kind === "account" && accounts.some((a) => a.id === owner.account)) {
    return owner.account;
  }
  return accounts[0]?.id ?? null;
}

/** Titre de l'invitation : celui de l'événement, sinon « Réunion ». Sur
 * une ligne (Rust refuse un sujet à plusieurs lignes). */
function title(form: EventForm): string {
  const text = form.title.replace(/\s+/g, " ").trim();
  return text === "" ? m.imip_untitled() : text;
}

/** Sujet de l'invitation : titre et date. */
export function invitationSubject(form: EventForm, locale: string): string {
  return m.imip_subject({ title: title(form), when: formWhen(form, locale) });
}

/** Texte lisible de l'invitation : titre, date (et fuseau), lieu, lien de
 * visio, description. */
export function invitationText(form: EventForm, locale: string): string {
  const when = formWhen(form, locale);
  const lines = [
    title(form),
    form.allDay || form.zone === "" ? when : m.imip_when_zone({ when, zone: form.zone }),
  ];
  const location = form.location.trim();
  if (location !== "") lines.push(m.imip_location({ location }));
  const url = form.conference.trim();
  if (url !== "") lines.push(m.imip_conference({ url }));
  const description = form.description.replace(/\r\n?/g, "\n").trim();
  if (description !== "") lines.push("", description);
  return lines.join("\n");
}

/** Messages qui préviennent les participants d'une réunion modifiée ou
 * supprimée : sujets et textes de la mise à jour et de l'annulation. */
export function noticeOf(form: EventForm, locale: string): AttendeeNoticeDto {
  const when = formWhen(form, locale);
  const text = invitationText(form, locale);
  return {
    update_subject: m.imip_update_subject({ title: title(form), when }),
    update_text: text,
    cancel_subject: m.imip_cancel_subject({ title: title(form), when }),
    cancel_text: [m.imip_cancelled(), "", text].join("\n"),
  };
}

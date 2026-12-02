// Proposer un autre horaire pour une invitation reçue (runes Svelte 5) :
// le bouton de la carte ouvre un dialogue prérempli avec l'horaire prévu ;
// l'utilisateur choisit un autre jour ou d'autres heures et peut ajouter
// un commentaire. Présentation seulement : Rust revalide l'horaire par le
// domaine, décide si la proposition est permise et envoie le message à
// l'organisateur. Le texte lisible du message (pour les clients qui
// ignorent les contre-propositions) est écrit ici, dans la langue de
// l'utilisateur (ADR-011).

import type { Api, EventTimesInputDto, Invitation } from "./ipc/api";
import { addDays, parseIsoDate } from "./calendar-dates";
import { errorText } from "./errors";
import { eventWhen } from "./event-editor.svelte";
import { invitationWhen } from "./invitation";
import { m } from "./paraglide/messages.js";

export type CounterApi = Pick<Api, "proposeNewTime">;

/** Horaire proposé saisi : jours compris d'une journée entière, ou jour et
 * heures murales dans le fuseau de l'utilisateur ; commentaire facultatif. */
export interface CounterForm {
  allDay: boolean;
  startDate: string;
  startTime: string;
  endDate: string;
  endTime: string;
  comment: string;
}

/** La carte permet de proposer un autre horaire : invitation de l'agenda,
 * où l'utilisateur est participant, d'un autre organisateur, ni annulée
 * ni sans date lisible. Rust revérifie tout à l'envoi. */
export function canProposeTime(card: Invitation): boolean {
  return (
    card.method === "request" &&
    card.own !== null &&
    card.in_calendar !== null &&
    card.status !== "cancelled" &&
    card.organizer !== null &&
    !card.organizer.is_self &&
    card.start !== null &&
    card.end !== null
  );
}

/** Saisie préremplie avec l'horaire prévu de l'invitation. */
export function counterFormOf(card: Invitation): CounterForm {
  const start = card.start ?? "";
  const end = card.end ?? start;
  if (card.all_day) {
    const first = start.slice(0, 10);
    const after = end.slice(0, 10);
    // La fin d'une journée entière est exclue (lendemain à minuit).
    const last = after > first ? addDays(after, -1) : first;
    return {
      allDay: true,
      startDate: first,
      startTime: "09:00",
      endDate: last,
      endTime: "10:00",
      comment: "",
    };
  }
  return {
    allDay: false,
    startDate: start.slice(0, 10),
    startTime: start.slice(11, 16),
    endDate: end.slice(0, 10),
    endTime: end.slice(11, 16),
    comment: "",
  };
}

/** Heure murale `HH:MM` lue pour Rust (qui la revalide). */
function wall(
  date: string,
  time: string,
): { date: ReturnType<typeof parseIsoDate>; hour: number; minute: number } {
  const [h, mi] = time.split(":").map(Number);
  return { date: parseIsoDate(date), hour: h ?? 0, minute: mi ?? 0 };
}

/** Horaire envoyé à Rust ; lève `RangeError` sur une date illisible. */
export function counterTimes(form: CounterForm, userZone: string): EventTimesInputDto {
  if (form.allDay) {
    return {
      kind: "all_day",
      first: parseIsoDate(form.startDate),
      last: parseIsoDate(form.endDate),
    };
  }
  return {
    kind: "timed",
    start: wall(form.startDate, form.startTime),
    start_zone: userZone,
    end: wall(form.endDate, form.endTime),
    end_zone: userZone,
  };
}

/** L'horaire saisi, en toutes lettres. */
export function counterWhen(form: CounterForm, locale: string): string {
  return form.allDay
    ? eventWhen({ kind: "all_day", first: form.startDate, last: form.endDate }, locale)
    : eventWhen(
        {
          kind: "timed",
          start: `${form.startDate}T${form.startTime}:00`,
          start_zone: "",
          end: `${form.endDate}T${form.endTime}:00`,
          end_zone: "",
        },
        locale,
      );
}

/** Sujet et texte lisible du message, pour l'organisateur dont le client
 * ignore les contre-propositions. */
export function counterMail(
  card: Invitation,
  form: CounterForm,
  locale: string,
): { subject: string; text: string } {
  const title = card.title.trim() === "" ? m.invitation_untitled() : card.title.trim();
  const paragraphs: string[] = [
    m.counter_mail_proposed({ title, when: counterWhen(form, locale) }),
    m.counter_mail_current({ when: invitationWhen(card, locale) ?? m.invitation_when_unknown() }),
  ];
  const comment = form.comment.trim();
  if (comment !== "") paragraphs.push(comment);
  return { subject: m.counter_mail_subject({ title }), text: paragraphs.join("\n\n") };
}

/** Rappel sur la carte de la dernière proposition envoyée, et de son
 * refus par l'organisateur ; `null` sans proposition. */
export function sentCounterNote(card: Invitation, locale: string): string | null {
  if (card.sent_counter === null) return null;
  const when = eventWhen(card.sent_counter.times, locale);
  return card.sent_counter.declined
    ? m.invitation_counter_declined({ when })
    : m.invitation_counter_sent({ when });
}

export interface CounterProposalOptions {
  /** Fuseau de l'utilisateur. */
  zone: () => string;
  /** Proposition envoyée : la carte se relit. */
  onSent: () => void;
}

/** Dialogue de proposition d'un autre horaire. */
export class CounterProposalState {
  open = $state(false);
  busy = $state(false);
  error = $state<string | null>(null);
  form = $state<CounterForm>({
    allDay: false,
    startDate: "",
    startTime: "",
    endDate: "",
    endTime: "",
    comment: "",
  });
  /** Message qui porte l'invitation, et sa carte. */
  private message = 0;
  card = $state<Invitation | null>(null);

  constructor(
    private readonly api: CounterApi,
    private readonly options: CounterProposalOptions,
  ) {}

  /** L'horaire saisi est celui de l'invitation. */
  get unchanged(): boolean {
    if (this.card === null) return true;
    const original = counterFormOf(this.card);
    const f = this.form;
    return (
      f.allDay === original.allDay &&
      f.startDate === original.startDate &&
      f.endDate === original.endDate &&
      (f.allDay || (f.startTime === original.startTime && f.endTime === original.endTime))
    );
  }

  start(message: number, card: Invitation): void {
    this.message = message;
    this.card = card;
    this.form = counterFormOf(card);
    this.error = null;
    this.busy = false;
    this.open = true;
  }

  close(): void {
    if (this.busy) return;
    this.open = false;
  }

  /** Envoie la proposition ; `true` si elle est partie (dialogue fermé). */
  async send(locale: string): Promise<boolean> {
    const card = this.card;
    if (card === null || this.busy) return false;
    if (this.unchanged) {
      this.error = m.counter_same_time();
      return false;
    }
    this.busy = true;
    this.error = null;
    try {
      const mail = counterMail(card, this.form, locale);
      await this.api.proposeNewTime(this.message, {
        times: counterTimes(this.form, this.options.zone()),
        comment: this.form.comment,
        subject: mail.subject,
        text: mail.text,
      });
      this.busy = false;
      this.open = false;
      this.options.onSent();
      return true;
    } catch (e) {
      this.error = e instanceof RangeError ? m.counter_invalid_date() : errorText(e);
      this.busy = false;
      return false;
    }
  }
}

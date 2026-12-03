// Fichier d'agenda joint à un mail (billet, réservation, programme) :
// aperçu court de ce qu'il propose d'ajouter à l'agenda. Ce qui s'ajoute
// ou non est décidé en Rust (`calendar_attachment`) ; les textes du
// fichier sont affichés échappés par Svelte.

import { m } from "./paraglide/messages.js";
import { formatDay, formatTime } from "./calendar-format";

/** Ce que propose un fichier d'agenda joint (`CalendarAttachmentDto`). */
export interface CalendarAttachmentOffer {
  events: number;
  event: {
    title: string;
    location: string;
    start: string | null;
    all_day: boolean;
    recurring: boolean;
  } | null;
}

const LONG_DAY: Intl.DateTimeFormatOptions = {
  weekday: "long",
  day: "numeric",
  month: "long",
  year: "numeric",
};

/** Aperçu court : l'événement (titre, date) ou le nombre d'événements. */
export function attachmentOfferText(offer: CalendarAttachmentOffer, locale: string): string {
  const event = offer.event;
  if (event === null) return m.calendar_attachment_events({ count: offer.events });
  const title = event.title.trim() === "" ? m.invitation_untitled() : event.title;
  return m.calendar_attachment_one({ title, when: startText(event, locale) });
}

/** Début d'un événement (heure murale du fuseau de l'utilisateur). */
function startText(event: NonNullable<CalendarAttachmentOffer["event"]>, locale: string): string {
  if (event.start === null) return m.invitation_when_unknown();
  const day = formatDay(event.start.slice(0, 10), locale, LONG_DAY);
  if (event.all_day) return m.event_all_day_on({ day });
  return m.calendar_attachment_at({ day, time: formatTime(event.start, locale) });
}

// Répétition d'un événement dans le dialogue et sur la fiche : choix
// simple (ne se répète pas, chaque jour, chaque semaine le <jour>, chaque
// mois, chaque année), personnalisée (intervalle, jours de la semaine,
// fin jamais, à une date, après N fois), ou règle reçue d'ailleurs que le
// choix simple ne sait pas dire, gardée telle quelle et résumée en
// lecture seule. Présentation seulement : Rust revalide la répétition et
// décide de la règle écrite (ADR-018).

import type {
  RepeatDto,
  RepeatEndDto,
  RepeatFrequencyDto,
  RepeatInputDto,
  SimpleRepeatDto,
  WeekdayDto,
} from "./ipc/api";
import { addDays, isoDate, parseIsoDate, weekdayOf } from "./calendar-dates";
import { formatDay } from "./calendar-format";
import { m } from "./paraglide/messages.js";

/** Choix de la liste « Répéter ». `kept` : la répétition reçue, gardée. */
export type RepeatPreset = "never" | "daily" | "weekly" | "monthly" | "yearly" | "custom" | "kept";

/** Saisie de la répétition. Les champs de la répétition personnalisée
 * servent quand `preset` vaut `custom`. */
export interface RepeatForm {
  preset: RepeatPreset;
  frequency: RepeatFrequencyDto;
  /** Toutes les `interval` périodes (au moins 1). */
  interval: number;
  /** Jours d'une répétition hebdomadaire, du lundi au dimanche. */
  weekdays: WeekdayDto[];
  end: RepeatEndDto["kind"];
  /** Dernier jour `AAAA-MM-JJ` (fin à une date). */
  until: string;
  /** Nombre de fois (fin après N fois). */
  count: number;
  /** Répétition reçue que le choix simple ne sait pas dire. */
  kept: RepeatDto | null;
}

/** Les jours, du lundi au dimanche (rang ISO 8601 - 1). */
export const WEEKDAYS: readonly WeekdayDto[] = [
  "monday",
  "tuesday",
  "wednesday",
  "thursday",
  "friday",
  "saturday",
  "sunday",
];

/** Jour de la semaine d'une date `AAAA-MM-JJ` (lundi si illisible). */
export function weekdayDto(day: string): WeekdayDto {
  try {
    return WEEKDAYS[weekdayOf(day) - 1] ?? "monday";
  } catch {
    return "monday";
  }
}

/** Ne se répète pas. */
export function emptyRepeat(): RepeatForm {
  return {
    preset: "never",
    frequency: "weekly",
    interval: 1,
    weekdays: [],
    end: "never",
    until: "",
    count: 10,
    kept: null,
  };
}

const PRESET_OF: Record<RepeatFrequencyDto, RepeatPreset> = {
  daily: "daily",
  weekly: "weekly",
  monthly: "monthly",
  yearly: "yearly",
};

/** Saisie d'une répétition lue, pour un événement qui commence le jour
 * `start` : un choix de la liste s'il y en a un, personnalisée sinon. */
export function repeatFormOf(repeat: RepeatDto, start: string): RepeatForm {
  const form = emptyRepeat();
  if (repeat.kind === "never") return form;
  if (repeat.kind === "custom") return { ...form, preset: "kept", kept: repeat };
  const simple = repeat.repeat;
  const plain =
    simple.interval === 1 && simple.end.kind === "never" && simple.weekdays.length === 0;
  return {
    ...form,
    preset: plain ? PRESET_OF[simple.frequency] : "custom",
    frequency: simple.frequency,
    interval: simple.interval,
    weekdays:
      simple.frequency === "weekly" && simple.weekdays.length === 0
        ? [weekdayDto(start)]
        : [...simple.weekdays],
    end: simple.end.kind,
    until: simple.end.kind === "on_date" ? isoDate(simple.end.date) : "",
    count: simple.end.kind === "after" ? simple.end.count : form.count,
  };
}

/** Choix `preset` dans la liste, pour un événement qui commence le jour
 * `start` : la répétition personnalisée part du choix précédent. */
export function withPreset(form: RepeatForm, preset: RepeatPreset, start: string): RepeatForm {
  if (preset === "kept" && form.kept === null) return form;
  if (preset !== "custom") return { ...form, preset };
  const frequency =
    form.preset === "daily" ||
    form.preset === "weekly" ||
    form.preset === "monthly" ||
    form.preset === "yearly"
      ? form.preset
      : form.frequency;
  const weekdays = form.weekdays.length > 0 ? form.weekdays : [weekdayDto(start)];
  return { ...form, preset, frequency, weekdays };
}

/** Répétition envoyée à Rust (qui la revalide) ; lève `RangeError` sur une
 * date de fin illisible. */
export function repeatInputOf(form: RepeatForm): RepeatInputDto {
  const simple = (repeat: SimpleRepeatDto): RepeatInputDto => ({ kind: "simple", repeat });
  switch (form.preset) {
    case "never":
      return { kind: "never" };
    case "kept":
      return { kind: "keep" };
    case "daily":
    case "weekly":
    case "monthly":
    case "yearly":
      return simple({
        frequency: form.preset,
        interval: 1,
        weekdays: [],
        end: { kind: "never" },
      });
    case "custom": {
      const end: RepeatEndDto =
        form.end === "on_date"
          ? { kind: "on_date", date: parseIsoDate(form.until) }
          : form.end === "after"
            ? { kind: "after", count: Math.trunc(form.count) }
            : { kind: "never" };
      const weekdays =
        form.frequency === "weekly" ? WEEKDAYS.filter((d) => form.weekdays.includes(d)) : [];
      return simple({
        frequency: form.frequency,
        interval: Math.trunc(form.interval),
        weekdays,
        end,
      });
    }
  }
}

/** Nom du jour `day` dans la langue (`long` : « mardi », `short` :
 * « mar. »). */
export function weekdayName(day: WeekdayDto, locale: string, width: "long" | "short"): string {
  // Le 4 janvier 2021 était un lundi.
  const iso = addDays("2021-01-04", WEEKDAYS.indexOf(day));
  return formatDay(iso, locale, { weekday: width });
}

function joined(items: string[], locale: string): string {
  try {
    return new Intl.ListFormat(locale, { type: "conjunction" }).format(items);
  } catch {
    return items.join(", ");
  }
}

/** Libellé d'une répétition simple, pour un événement qui commence le
 * jour `start` : « Chaque semaine le mardi », « Tous les 2 mois le 3 ». */
function simpleLabel(repeat: SimpleRepeatDto, start: string, locale: string): string {
  const n = repeat.interval;
  switch (repeat.frequency) {
    case "daily":
      return n === 1 ? m.repeat_daily() : m.repeat_daily_n({ n });
    case "weekly": {
      const days = (repeat.weekdays.length > 0 ? repeat.weekdays : [weekdayDto(start)]).map((d) =>
        weekdayName(d, locale, "long"),
      );
      const list = joined(days, locale);
      return n === 1 ? m.repeat_weekly({ days: list }) : m.repeat_weekly_n({ n, days: list });
    }
    case "monthly": {
      const day = String(Number(start.slice(8, 10)) || 1);
      return n === 1 ? m.repeat_monthly({ day }) : m.repeat_monthly_n({ n, day });
    }
    case "yearly": {
      const date = formatDay(start, locale, { day: "numeric", month: "long" });
      return n === 1 ? m.repeat_yearly({ date }) : m.repeat_yearly_n({ n, date });
    }
  }
}

/** Libellé d'un choix simple de la liste, pour un événement qui commence
 * le jour `start` (« Chaque semaine le mardi »). */
export function presetLabel(
  preset: Exclude<RepeatPreset, "never" | "custom" | "kept">,
  start: string,
  locale: string,
): string {
  return simpleLabel(
    { frequency: preset, interval: 1, weekdays: [], end: { kind: "never" } },
    start,
    locale,
  );
}

/** Résumé lisible d'une répétition (« Chaque semaine le mardi, 10
 * fois ») ; vide si l'événement ne se répète pas. */
export function repeatSummary(repeat: RepeatDto, start: string, locale: string): string {
  if (repeat.kind === "never") return "";
  const summary =
    repeat.kind === "simple"
      ? simpleLabel(repeat.repeat, start, locale)
      : m.repeat_custom_summary();
  const end = repeat.kind === "simple" ? repeat.repeat.end : repeat.end;
  switch (end.kind) {
    case "never":
      return summary;
    case "after":
      return m.repeat_count_summary({ summary, count: end.count });
    case "on_date":
      return m.repeat_until_summary({
        summary,
        date: formatDay(isoDate(end.date), locale, {
          day: "numeric",
          month: "long",
          year: "numeric",
        }),
      });
  }
}

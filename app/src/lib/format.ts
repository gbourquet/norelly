// Mise en forme des dates et tailles (affichage seulement), dans la locale
// active de l'interface (ADR-011) : jamais de locale écrite en dur.

import { activeLocale } from "./i18n";
import { m } from "./paraglide/messages.js";

/** Formateurs mis en cache par locale. */
const cache = new Map<string, Record<"time" | "dayMonth" | "full" | "long", Intl.DateTimeFormat>>();

function formats(locale = activeLocale()) {
  let f = cache.get(locale);
  if (f === undefined) {
    f = {
      time: new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }),
      dayMonth: new Intl.DateTimeFormat(locale, { day: "numeric", month: "short" }),
      full: new Intl.DateTimeFormat(locale, { day: "2-digit", month: "2-digit", year: "numeric" }),
      long: new Intl.DateTimeFormat(locale, { dateStyle: "full", timeStyle: "short" }),
    };
    cache.set(locale, f);
  }
  return f;
}

/** Date courte d'une ligne de liste (secondes Unix). */
export function shortDate(seconds: number, now = new Date()): string {
  const d = new Date(seconds * 1000);
  const f = formats();
  if (d.toDateString() === now.toDateString()) return f.time.format(d);
  if (d.getFullYear() === now.getFullYear()) return f.dayMonth.format(d);
  return f.full.format(d);
}

/** Date complète (en-tête d'un message). */
export function longDate(seconds: number): string {
  return formats().long.format(new Date(seconds * 1000));
}

/** Taille lisible : « 12 Ko », « 3,4 Mo » (« 12 KB », « 3.4 MB » en anglais). */
export function fileSize(bytes: number): string {
  if (bytes < 1024) return m.size_bytes({ size: bytes.toLocaleString(activeLocale()) });
  const units = [m.size_kb, m.size_mb, m.size_gb] as const;
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = value < 10 ? 1 : 0;
  const size = value.toLocaleString(activeLocale(), { maximumFractionDigits: digits });
  return (units[unit] ?? m.size_gb)({ size });
}

/** Nom affichable d'une pièce jointe ; libellé traduit si elle n'en a pas. */
export function attachmentName(a: { name?: string | null }): string {
  return a.name ?? m.message_attachment_unnamed();
}

/** Nom affichable d'un correspondant. */
export function personName(p: { name: string; address: string } | null | undefined): string {
  if (p === null || p === undefined) return m.common_unknown_sender();
  return p.name !== "" ? p.name : p.address;
}

/** Longueur au-delà de laquelle la partie locale d'une adresse est abrégée. */
const MAX_LOCAL_PART = 8;

/** Longueur au-delà de laquelle le domaine d'une adresse est abrégé par le
 * début (sa fin désigne l'expéditeur réel). */
const MAX_DOMAIN = 24;

/** Adresse abrégée (« … ») pour tenir au début d'une ligne étroite : début
 * de la partie locale, fin du domaine. */
function shortAddress(address: string): string {
  const at = address.lastIndexOf("@");
  if (at < 0) return address;
  const local = [...address.slice(0, at)];
  const domain = [...address.slice(at + 1)];
  const shownLocal =
    local.length > MAX_LOCAL_PART ? `${local.slice(0, MAX_LOCAL_PART).join("")}…` : local.join("");
  const shownDomain =
    domain.length > MAX_DOMAIN ? `…${domain.slice(-MAX_DOMAIN).join("")}` : domain.join("");
  return `${shownLocal}@${shownDomain}`;
}

/** Isole un texte du sens d'écriture qui l'entoure (FSI … PDI). */
const isolated = (text: string): string => `⁨${text}⁩`;

/** Nom d'un correspondant dans une liste ou une notification : l'adresse
 * l'accompagne quand Rust le demande (`show_address`, nom en forme de
 * domaine), sans quoi seul le nom s'afficherait. L'adresse vient d'abord,
 * pour qu'un nom long ne la repousse pas hors de vue ; `isolate` isole
 * chaque partie du sens d'écriture de l'autre (sans effet pour une
 * notification, dont le texte est débarrassé de ces caractères) ;
 * `abbreviate` abrège l'adresse (sauf pour une infobulle). */
export function listedName(
  p: { name: string; address: string; show_address?: boolean } | null | undefined,
  { isolate = true, abbreviate = true }: { isolate?: boolean; abbreviate?: boolean } = {},
): string {
  if (p?.show_address === true && p.name !== "") {
    const part = isolate ? isolated : (text: string) => text;
    return m.common_person_with_address({
      name: part(p.name),
      address: part(abbreviate ? shortAddress(p.address) : p.address),
    });
  }
  return personName(p);
}

/** Décalage du fuseau local par rapport à UTC, en minutes (pour
 * `before:` et `after:` dans une recherche). */
export function localUtcOffset(now = new Date()): number {
  return -now.getTimezoneOffset();
}

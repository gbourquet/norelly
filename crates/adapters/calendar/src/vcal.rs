//! vCalendar 1.0 (`.vcs`, vieux Outlook, téléphones) traduit en texte
//! iCalendar 2.0, relu ensuite comme tout fichier iCalendar : mêmes
//! validations, mêmes bornes, même modèle.
//!
//! Traduction :
//! - lignes dépliées (espace en tête, saut souple quoted-printable),
//!   valeurs en quoted-printable et jeu de caractères (`CHARSET`) décodés ;
//! - heures UTC (`Z`) gardées ; heures sans `Z` rapportées au décalage du
//!   fichier (`TZ`, et `DAYLIGHT` pendant ses périodes d'heure d'été) en
//!   UTC, flottantes si le fichier n'en déclare pas ;
//! - journée entière : valeur date, ou de minuit à minuit (ou à 23 h 59)
//!   en heure locale, ou anniversaire et événement d'un jour d'un téléphone
//!   Nokia (`X-EPOCAGENDAENTRYTYPE`) commençant à minuit ;
//! - règle `RRULE` 1.0 (`D`, `W`, `MP`, `MD`, `YM`, `YD`, nombre
//!   d'occurrences `#n`, `#0` sans fin, date de fin ; sans l'un ni l'autre,
//!   deux occurrences, comme le veut vCalendar 1.0) ; une règle illisible
//!   ou que le modèle ne reprend pas (liste d'heures) fait écarter
//!   l'événement plutôt que de lui donner d'autres occurrences ;
//! - premier rappel affiché (`DALARM`), sinon sonore (`AALARM`), en rappel
//!   relatif au début ;
//! - `UID` absent : dérivé du contenu ([`derived_uid`]) ;
//! - catégories, classe, priorité, statut, disponibilité, dates de
//!   création et de modification, lien et propriétés `X-` repris ; les
//!   autres (participants, pièces jointes, `EXRULE`…) ignorés ; les tâches
//!   (`VTODO`) ne sont pas des événements.

use std::fmt::Write as _;

use norelly_domain::calendar::codec::{CalendarCodecError, MAX_ICALENDAR_EVENTS, derived_uid};
use norelly_domain::calendar::time::{Date, DateTime, Time};

use crate::text;

/// Périodes d'heure d'été (`DAYLIGHT`) gardées au plus par VCALENDAR.
const MAX_DAYLIGHT_PERIODS: usize = 64;
/// Morceaux d'une règle `RRULE` 1.0 lus au plus.
const MAX_RULE_TOKENS: usize = 64;
/// Décalage horaire maximal admis (`TZ`, `DAYLIGHT`), en heures.
const MAX_OFFSET_HOURS: i64 = 14;

/// Texte iCalendar traduit et nombre d'événements écartés à la
/// traduction (règle illisible).
pub(crate) struct Translated {
    pub text: String,
    pub skipped: usize,
}

/// Les octets `bytes` (UTF-8, BOM compris, ou Windows-1252 : les noms
/// cherchés sont en ASCII, codés de même dans les deux) sont-ils un
/// fichier vCalendar 1.0 : `BEGIN:VCALENDAR` en tête et `VERSION:1.0`
/// avant le premier composant ? Lus sans copie : un fichier iCalendar 2.0
/// n'est pas recopié en texte pour être reconnu. Un fichier UTF-16 est
/// d'abord converti en texte par l'appelant.
pub(crate) fn is_vcalendar_1(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut lines = bytes
        .split(|&b| b == b'\n')
        .map(<[u8]>::trim_ascii)
        .filter(|line| !line.is_empty());
    if !lines
        .next()
        .is_some_and(|line| line.eq_ignore_ascii_case(b"BEGIN:VCALENDAR"))
    {
        return false;
    }
    for line in lines {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let (head, value) = (&line[..colon], &line[colon + 1..]);
        let name = head
            .split(|&b| b == b';')
            .next()
            .unwrap_or_default()
            .trim_ascii();
        if name.eq_ignore_ascii_case(b"BEGIN") || name.eq_ignore_ascii_case(b"END") {
            return false;
        }
        if name.eq_ignore_ascii_case(b"VERSION") {
            return value.trim_ascii() == b"1.0";
        }
    }
    false
}

// ---------------------------------------------------------------------
// Lignes et propriétés
// ---------------------------------------------------------------------

/// Partie d'une ligne avant le premier `:` hors guillemets (nom et
/// paramètres), et sa valeur.
fn split_line(line: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some((line.get(..i)?, line.get(i + 1..)?)),
            _ => {}
        }
    }
    None
}

/// Ligne logique encodée en quoted-printable (saut souple possible).
fn is_quoted_printable(line: &str) -> bool {
    split_line(line).is_some_and(|(head, _)| head.to_ascii_uppercase().contains("QUOTED-PRINTABLE"))
}

/// Lignes logiques : une ligne qui commence par une espace ou une
/// tabulation continue la précédente ; une valeur quoted-printable
/// terminée par `=` continue sur la ligne suivante, saut gardé pour le
/// décodage. L'encodage d'une ligne logique est lu une fois, sur sa
/// première ligne : le dépliage reste linéaire.
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut quoted_printable = false;
    for physical in text.split('\n') {
        let physical = physical.strip_suffix('\r').unwrap_or(physical);
        if let Some(last) = lines.last_mut() {
            if quoted_printable && last.ends_with('=') {
                last.push('\n');
                last.push_str(physical);
                continue;
            }
            if let Some(rest) = physical
                .strip_prefix(' ')
                .or_else(|| physical.strip_prefix('\t'))
            {
                last.push_str(rest);
                continue;
            }
        }
        quoted_printable = is_quoted_printable(physical);
        lines.push(physical.to_owned());
    }
    lines
}

/// Propriété d'une ligne : nom en majuscules, paramètres (nom en
/// majuscules, valeur), valeur brute.
struct Property<'a> {
    name: String,
    params: Vec<(String, String)>,
    value: &'a str,
}

fn property(line: &str) -> Option<Property<'_>> {
    let (head, value) = split_line(line)?;
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .map(|part| match part.split_once('=') {
            Some((key, value)) => (
                key.trim().to_ascii_uppercase(),
                value.trim().trim_matches('"').to_owned(),
            ),
            // Paramètre sans nom (`;QUOTED-PRINTABLE`) : un encodage.
            None => ("ENCODING".to_owned(), part.trim().to_ascii_uppercase()),
        })
        .collect();
    Some(Property {
        name,
        params,
        value,
    })
}

impl Property<'_> {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Valeur décodée (quoted-printable, jeu de caractères déclaré),
    /// échappements encore en place ; `None` si elle est illisible.
    fn decoded(&self) -> Option<String> {
        let encoding = self.param("ENCODING").map(str::to_ascii_uppercase);
        match encoding.as_deref() {
            Some("QUOTED-PRINTABLE") => {
                text::charset_text(&text::quoted_printable(self.value)?, self.param("CHARSET"))
            }
            Some("BASE64" | "B") => None,
            _ => Some(self.value.to_owned()),
        }
    }

    /// Texte de la valeur, échappements vCalendar résolus.
    fn text(&self) -> Option<String> {
        Some(unescape(&self.decoded()?))
    }
}

/// Échappements d'un texte vCalendar résolus (`\;`, `\,`, `\\`, `\n`) ;
/// fins de ligne ramenées à `\n`.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {}
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(escaped @ (';' | ',' | '\\' | ':')) => out.push(escaped),
                Some('\r') => {}
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            _ => out.push(c),
        }
    }
    out
}

/// Texte échappé pour iCalendar (RFC 5545 § 3.3.11).
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Morceaux d'une liste vCalendar séparés par `;` (ou `,`) non échappés,
/// échappements résolus.
fn list(value: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            ';' | ',' => parts.push(String::new()),
            '\\' => {
                if let (Some(next), Some(current)) = (chars.next(), parts.last_mut()) {
                    current.push(next);
                }
            }
            '\r' | '\n' => {}
            _ => {
                if let Some(current) = parts.last_mut() {
                    current.push(c);
                }
            }
        }
    }
    parts
        .into_iter()
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect()
}

// ---------------------------------------------------------------------
// Heures
// ---------------------------------------------------------------------

/// Heure lue : date seule, heure locale (sans `Z`) ou UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    Date(Date),
    Local(DateTime),
    Utc(DateTime),
}

impl Moment {
    /// Heure (minuit pour une date), sans distinction de repère.
    fn civil(self) -> DateTime {
        match self {
            Self::Date(date) => DateTime::new(date, Time::MIDNIGHT),
            Self::Local(at) | Self::Utc(at) => at,
        }
    }
}

fn number<T: TryFrom<u32>>(digits: &str) -> Option<T> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    T::try_from(digits.parse::<u32>().ok()?).ok()
}

/// `AAAAMMJJ`, `AAAAMMJJTHHMM[SS][Z]` (tirets et deux-points tolérés).
fn parse_moment(raw: &str) -> Option<Moment> {
    let compact: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, '-' | ':'))
        .collect();
    let (body, utc) = match compact.strip_suffix(['Z', 'z']) {
        Some(body) => (body, true),
        None => (compact.as_str(), false),
    };
    let (day, time) = match body.split_once(['T', 't']) {
        Some((day, time)) => (day, Some(time)),
        None => (body, None),
    };
    if day.len() != 8 {
        return None;
    }
    let date = Date::new(
        number(day.get(..4)?)?,
        number(day.get(4..6)?)?,
        number(day.get(6..8)?)?,
    )
    .ok()?;
    let Some(time) = time else {
        return (!utc).then_some(Moment::Date(date));
    };
    let second = match time.len() {
        4 => 0,
        6 => number(time.get(4..6)?)?,
        _ => return None,
    };
    let time = Time::new(number(time.get(..2)?)?, number(time.get(2..4)?)?, second).ok()?;
    let at = DateTime::new(date, time);
    Some(if utc {
        Moment::Utc(at)
    } else {
        Moment::Local(at)
    })
}

/// Décalage `+01`, `-05:00`, `+0530`, `2`, en secondes.
fn parse_offset(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    let (sign, digits) = match raw.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, raw.strip_prefix('+').unwrap_or(raw)),
    };
    let digits: String = digits.chars().filter(|&c| c != ':').collect();
    let (hours, minutes): (i64, i64) = match digits.len() {
        1 | 2 => (number(&digits)?, 0),
        3 | 4 => {
            let split = digits.len() - 2;
            (number(digits.get(..split)?)?, number(digits.get(split..)?)?)
        }
        _ => return None,
    };
    (hours <= MAX_OFFSET_HOURS && minutes < 60).then_some(sign * (hours * 3600 + minutes * 60))
}

/// Décalage horaire d'un VCALENDAR : `TZ` (heure normale) et périodes
/// d'heure d'été (`DAYLIGHT:TRUE;décalage;début;fin;…`, en heure locale).
#[derive(Default)]
struct Zone {
    standard: Option<i64>,
    daylight: Vec<(i64, DateTime, DateTime)>,
}

impl Zone {
    fn read_daylight(&mut self, value: &str) {
        let mut parts = value.split(';');
        if !parts
            .next()
            .is_some_and(|flag| flag.trim().eq_ignore_ascii_case("TRUE"))
            || self.daylight.len() >= MAX_DAYLIGHT_PERIODS
        {
            return;
        }
        let (Some(offset), Some(start), Some(end)) = (
            parts.next().and_then(parse_offset),
            parts.next().and_then(parse_moment),
            parts.next().and_then(parse_moment),
        ) else {
            return;
        };
        self.daylight.push((offset, start.civil(), end.civil()));
    }

    /// Décalage de l'heure locale `local`.
    fn offset_at(&self, local: DateTime) -> Option<i64> {
        let standard = self.standard?;
        Some(
            self.daylight
                .iter()
                .find(|(_, start, end)| *start <= local && local < *end)
                .map_or(standard, |(offset, _, _)| *offset),
        )
    }

    /// Heure locale rapportée en UTC si le fichier déclare son décalage.
    fn resolve(&self, moment: Moment) -> Option<Moment> {
        match moment {
            Moment::Local(local) => match self.offset_at(local) {
                Some(offset) => local.add_seconds(-offset).map(Moment::Utc),
                None => Some(moment),
            },
            _ => Some(moment),
        }
    }

    /// Heure locale d'un moment (l'heure UTC ramenée au décalage du
    /// fichier, s'il en déclare un).
    fn local(&self, moment: Moment) -> Moment {
        match (moment, self.standard) {
            (Moment::Utc(utc), Some(standard)) => {
                let guess = utc.add_seconds(standard).unwrap_or(utc);
                let offset = self.offset_at(guess).unwrap_or(standard);
                utc.add_seconds(offset).map_or(moment, Moment::Local)
            }
            _ => moment,
        }
    }
}

fn write_date(out: &mut String, date: Date) -> Option<()> {
    if !(0..=9999).contains(&date.year()) {
        return None;
    }
    write!(
        out,
        "{:04}{:02}{:02}",
        date.year(),
        date.month(),
        date.day()
    )
    .ok()
}

/// Valeur iCalendar d'un moment, avec son paramètre `VALUE=DATE`.
fn moment_value(moment: Moment) -> Option<(&'static str, String)> {
    let mut out = String::new();
    let (param, at, utc) = match moment {
        Moment::Date(date) => {
            write_date(&mut out, date)?;
            return Some((";VALUE=DATE", out));
        }
        Moment::Local(at) => ("", at, false),
        Moment::Utc(at) => ("", at, true),
    };
    write_date(&mut out, at.date())?;
    let time = at.time();
    write!(
        out,
        "T{:02}{:02}{:02}{}",
        time.hour(),
        time.minute(),
        time.second(),
        if utc { "Z" } else { "" }
    )
    .ok()?;
    Some((param, out))
}

// ---------------------------------------------------------------------
// Règles de récurrence
// ---------------------------------------------------------------------

const WEEKDAYS: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

fn weekday(token: &str) -> Option<&'static str> {
    WEEKDAYS
        .iter()
        .find(|day| day.eq_ignore_ascii_case(token))
        .copied()
}

/// Rang `1+`, `2-`, `3` : nombre signé (`-` en suffixe : depuis la fin).
fn ranked(token: &str, max: u32) -> Option<i64> {
    let (digits, sign) = match token.strip_suffix('-') {
        Some(digits) => (digits, -1),
        None => (token.strip_suffix('+').unwrap_or(token), 1),
    };
    let value: u32 = number(digits)?;
    (1..=max)
        .contains(&value)
        .then_some(sign * i64::from(value))
}

/// Fin d'une règle : nombre d'occurrences ou date de fin.
enum RuleEnd {
    Count(u32),
    Forever,
    Until(Moment),
}

/// Règle `RRULE` 1.0 traduite en `RRULE` iCalendar (sans la fin) et sa
/// fin ; `None` si elle est illisible ou hors du modèle.
fn translate_rule(raw: &str) -> Option<(String, RuleEnd)> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() > MAX_RULE_TOKENS {
        return None;
    }
    let (head, rest) = tokens.split_first()?;
    let head = head.to_ascii_uppercase();
    let (kind, interval) = ["MP", "MD", "YM", "YD", "D", "W"]
        .iter()
        .find_map(|kind| Some((*kind, head.strip_prefix(kind)?)))?;
    let interval: u32 = number(interval)?;
    if interval == 0 {
        return None;
    }
    let frequency = match kind {
        "D" => "DAILY",
        "W" => "WEEKLY",
        "MP" | "MD" => "MONTHLY",
        _ => "YEARLY",
    };

    // Fin : dernier morceau `#n` ou date ; deux occurrences sinon.
    let (end, values) = match rest.split_last() {
        Some((last, values)) if last.starts_with('#') => {
            let count: u32 = number(last.get(1..)?)?;
            let end = if count == 0 {
                RuleEnd::Forever
            } else {
                RuleEnd::Count(count)
            };
            (end, values)
        }
        Some((last, values)) if last.len() >= 8 => (RuleEnd::Until(parse_moment(last)?), values),
        _ => (RuleEnd::Count(2), rest),
    };

    let mut parts = Vec::new();
    match kind {
        "D" => {
            if !values.is_empty() {
                return None;
            }
        }
        "W" => {
            let days: Option<Vec<_>> = values
                .iter()
                .map(|v| weekday(v.trim_end_matches('$')))
                .collect();
            parts.push(("BYDAY", days?));
        }
        "MP" => {
            let mut days = Vec::new();
            let mut ranks: Vec<i64> = Vec::new();
            let mut after_day = false;
            for value in values {
                let value = value.trim_end_matches('$');
                if let Some(day) = weekday(value) {
                    if ranks.is_empty() {
                        days.push(day.to_owned());
                    }
                    days.extend(ranks.iter().map(|rank| format!("{rank}{day}")));
                    after_day = true;
                } else {
                    if after_day {
                        ranks.clear();
                        after_day = false;
                    }
                    ranks.push(ranked(value, 5)?);
                }
            }
            if !ranks.is_empty() && !after_day {
                return None;
            }
            parts.push(("BYDAY", days.iter().map(String::as_str).collect()));
            return Some((join(frequency, interval, &parts), end));
        }
        "MD" => {
            let days: Option<Vec<_>> = values
                .iter()
                .map(|v| {
                    let v = v.trim_end_matches('$');
                    if v.eq_ignore_ascii_case("LD") {
                        Some(-1)
                    } else {
                        ranked(v, 31)
                    }
                })
                .collect();
            let days: Vec<String> = days?.iter().map(i64::to_string).collect();
            parts.push(("BYMONTHDAY", days.iter().map(String::as_str).collect()));
            return Some((join(frequency, interval, &parts), end));
        }
        "YM" => {
            let months: Option<Vec<u32>> = values
                .iter()
                .map(|v| number::<u32>(v.trim_end_matches('$')).filter(|m| (1..=12).contains(m)))
                .collect();
            let months: Vec<String> = months?.iter().map(u32::to_string).collect();
            parts.push(("BYMONTH", months.iter().map(String::as_str).collect()));
            return Some((join(frequency, interval, &parts), end));
        }
        _ => {
            let days: Option<Vec<_>> = values
                .iter()
                .map(|v| ranked(v.trim_end_matches('$'), 366))
                .collect();
            let days: Vec<String> = days?.iter().map(i64::to_string).collect();
            parts.push(("BYYEARDAY", days.iter().map(String::as_str).collect()));
            return Some((join(frequency, interval, &parts), end));
        }
    }
    Some((join(frequency, interval, &parts), end))
}

/// `FREQ=…;INTERVAL=…` suivi des parties non vides.
fn join(frequency: &str, interval: u32, parts: &[(&str, Vec<&str>)]) -> String {
    let mut out = format!("FREQ={frequency};INTERVAL={interval}");
    for (name, values) in parts {
        if !values.is_empty() {
            let _ = write!(out, ";{name}={}", values.join(","));
        }
    }
    out
}

// ---------------------------------------------------------------------
// Événements
// ---------------------------------------------------------------------

/// Événement en cours de lecture.
#[derive(Default)]
struct VEvent {
    uid: Option<String>,
    start: Option<Moment>,
    end: Option<Moment>,
    title: String,
    rule: Option<(String, RuleEnd)>,
    rule_unreadable: bool,
    epoc_all_day: bool,
    exdates: Vec<Moment>,
    rdates: Vec<Moment>,
    display_alarm: Option<Moment>,
    audio_alarm: Option<Moment>,
    created: Option<Moment>,
    modified: Option<Moment>,
    /// Lignes iCalendar déjà traduites (texte, catégories, `X-`…).
    lines: Vec<String>,
}

/// Propriété `X-` dont le nom est sûr à réécrire.
fn is_extension_name(name: &str) -> bool {
    name.len() > 2
        && name.starts_with("X-")
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
}

/// Moments d'une liste (`EXDATE`, `RDATE`) ; un moment illisible est
/// ignoré.
fn moments(value: &str) -> impl Iterator<Item = Moment> + '_ {
    value.split([';', ',']).filter_map(parse_moment)
}

impl VEvent {
    fn read(&mut self, p: &Property<'_>) {
        let text = |name: &str| p.text().map(|t| format!("{name}:{}", escape(&t)));
        match p.name.as_str() {
            "UID" => self.uid = p.text().map(|t| t.trim().to_owned()),
            "DTSTART" => self.start = parse_moment(p.value),
            "DTEND" => self.end = parse_moment(p.value),
            "SUMMARY" => self.title = p.text().unwrap_or_default(),
            "DESCRIPTION" | "LOCATION" => self.lines.extend(text(&p.name)),
            "CATEGORIES" | "RESOURCES" => {
                let values: Vec<String> = p
                    .decoded()
                    .map(|v| list(&v).iter().map(|v| escape(v)).collect())
                    .unwrap_or_default();
                if !values.is_empty() {
                    self.lines.push(format!("{}:{}", p.name, values.join(",")));
                }
            }
            "CLASS" => {
                if let Some(class) = p.text().map(|t| t.trim().to_ascii_uppercase())
                    && matches!(class.as_str(), "PUBLIC" | "PRIVATE" | "CONFIDENTIAL")
                {
                    self.lines.push(format!("CLASS:{class}"));
                }
            }
            "PRIORITY" | "SEQUENCE" => {
                if let Some(n) = number::<u32>(p.value.trim()) {
                    self.lines.push(format!("{}:{n}", p.name));
                }
            }
            "STATUS" => {
                let status = p.value.trim().to_ascii_uppercase();
                if matches!(status.as_str(), "CONFIRMED" | "TENTATIVE") {
                    self.lines.push(format!("STATUS:{status}"));
                }
            }
            // 0 : occupé ; au-delà : libre.
            "TRANSP" => {
                let free = number::<u32>(p.value.trim()).is_some_and(|n| n > 0);
                self.lines.push(format!(
                    "TRANSP:{}",
                    if free { "TRANSPARENT" } else { "OPAQUE" }
                ));
            }
            // Une seconde règle n'est pas reprise (le modèle n'en garde
            // qu'une) : l'événement est écarté plutôt que lu à moitié.
            "RRULE" => match p.decoded().as_deref().and_then(translate_rule) {
                Some(rule) if self.rule.is_none() => self.rule = Some(rule),
                _ => self.rule_unreadable = true,
            },
            "DCREATED" => self.created = parse_moment(p.value),
            "LAST-MODIFIED" => self.modified = parse_moment(p.value),
            "EXDATE" => self.exdates.extend(moments(p.value)),
            "RDATE" => self.rdates.extend(moments(p.value)),
            "DALARM" if self.display_alarm.is_none() => {
                self.display_alarm = p.value.split(';').next().and_then(parse_moment);
            }
            "AALARM" if self.audio_alarm.is_none() => {
                self.audio_alarm = p.value.split(';').next().and_then(parse_moment);
            }
            "URL" => {
                if let Some(url) = p.text().map(|t| t.trim().to_owned())
                    && !url.is_empty()
                    && !url.chars().any(char::is_control)
                {
                    self.lines.push(format!("URL:{url}"));
                }
            }
            "X-EPOCAGENDAENTRYTYPE" => {
                let kind = p.value.trim().to_ascii_uppercase();
                self.epoc_all_day = matches!(kind.as_str(), "ANNIVERSARY" | "EVENT");
                self.lines.push(format!("{}:{}", p.name, escape(&kind)));
            }
            name if is_extension_name(name) => self.lines.extend(text(name)),
            _ => {}
        }
    }

    /// Journée entière : date seule ; ou, en heure locale, de minuit à
    /// minuit un jour suivant, de minuit à 23 h 59, ou anniversaire et
    /// événement d'un jour Nokia commençant à minuit. Rend la fin
    /// (exclue) en date, s'il y en a une.
    fn all_day(&self, zone: &Zone, start: Moment) -> Option<Option<Date>> {
        let local_start = zone.local(start);
        let local_end = self.end.map(|end| zone.local(end));
        let start_day = match local_start {
            Moment::Date(day) => day,
            Moment::Local(at) if at.time() == Time::MIDNIGHT => at.date(),
            _ => return None,
        };
        let next = |day: Date| day.add_days(1);
        match local_end {
            None => (matches!(local_start, Moment::Date(_)) || self.epoc_all_day).then_some(None),
            // Date de fin vCalendar : dernier jour compris.
            Some(Moment::Date(day)) => Some((day >= start_day).then(|| next(day)).flatten()),
            Some(Moment::Local(end)) => {
                let time = end.time();
                if time == Time::MIDNIGHT && end.date() > start_day {
                    Some(Some(end.date()))
                } else if time.hour() == 23 && time.minute() == 59 && end.date() >= start_day {
                    Some(next(end.date()))
                } else if matches!(local_start, Moment::Date(_))
                    || (self.epoc_all_day && end.date() <= start_day)
                {
                    Some(None)
                } else {
                    None
                }
            }
            Some(Moment::Utc(_)) => matches!(local_start, Moment::Date(_)).then_some(None),
        }
    }

    /// Écrit l'événement en iCalendar ; `false` s'il est écarté (début
    /// absent ou illisible, règle illisible).
    fn write(self, zone: &Zone, out: &mut String) -> bool {
        if self.rule_unreadable {
            return false;
        }
        let Some(start) = self.start else {
            return false;
        };
        let all_day = self.all_day(zone, start);
        // Moment d'une liste (fin de règle, exceptions) dans le repère du
        // début.
        let place = |moment: Moment| match all_day {
            Some(_) => match zone.local(moment) {
                Moment::Local(at) | Moment::Utc(at) => Some(Moment::Date(at.date())),
                date @ Moment::Date(_) => Some(date),
            },
            None => zone.resolve(moment),
        };
        let (start_value, end_value) = match all_day {
            Some(end) => (
                Moment::Date(zone.local(start).civil().date()),
                end.map(Moment::Date),
            ),
            None => (
                match zone.resolve(start) {
                    Some(start) => start,
                    None => return false,
                },
                self.end.and_then(|end| zone.resolve(end)),
            ),
        };
        let Some((start_param, start_text)) = moment_value(start_value) else {
            return false;
        };
        let end = end_value.and_then(moment_value);
        let rule = match &self.rule {
            Some((rule, end)) => {
                let end = match end {
                    RuleEnd::Count(count) => format!(";COUNT={count}"),
                    RuleEnd::Forever => String::new(),
                    RuleEnd::Until(until) => match place(*until).and_then(moment_value) {
                        Some((_, value)) => format!(";UNTIL={value}"),
                        None => return false,
                    },
                };
                Some(format!("{rule}{end}"))
            }
            None => None,
        };
        let uid = match self.uid.as_deref().filter(|uid| !uid.is_empty()) {
            Some(uid) => uid.to_owned(),
            None => derived_uid(&[
                &start_text,
                end.as_ref().map_or("", |(_, value)| value),
                &self.title,
                rule.as_deref().unwrap_or_default(),
            ]),
        };

        let mut event = format!(
            "BEGIN:VEVENT\r\nUID:{}\r\nDTSTART{start_param}:{start_text}\r\n",
            escape(&uid)
        );
        let mut line = |text: &str| {
            event.push_str(text);
            event.push_str("\r\n");
        };
        if let Some((param, value)) = &end {
            line(&format!("DTEND{param}:{value}"));
        }
        if !self.title.is_empty() {
            line(&format!("SUMMARY:{}", escape(&self.title)));
        }
        if let Some(rule) = &rule {
            line(&format!("RRULE:{rule}"));
        }
        for (name, list) in [("EXDATE", &self.exdates), ("RDATE", &self.rdates)] {
            for (param, value) in list.iter().filter_map(|m| place(*m).and_then(moment_value)) {
                line(&format!("{name}{param}:{value}"));
            }
        }
        for (name, moment) in [("CREATED", self.created), ("LAST-MODIFIED", self.modified)] {
            if let Some(Moment::Utc(at)) = moment.and_then(|m| zone.resolve(m))
                && let Some((_, value)) = moment_value(Moment::Utc(at))
            {
                line(&format!("{name}:{value}"));
            }
        }
        for text in &self.lines {
            line(text);
        }
        if let Some(offset) = self
            .display_alarm
            .or(self.audio_alarm)
            .and_then(|alarm| alarm_offset(zone, start, alarm))
        {
            line("BEGIN:VALARM");
            line("ACTION:DISPLAY");
            line(&format!("TRIGGER:{}", duration(offset)));
            line(&format!("DESCRIPTION:{}", escape(&self.title)));
            line("END:VALARM");
        }
        line("END:VEVENT");
        out.push_str(&event);
        true
    }
}

/// Décalage du rappel `alarm` par rapport au début `start`, en secondes,
/// si les deux heures sont dans le même repère (UTC, ou heure locale).
fn alarm_offset(zone: &Zone, start: Moment, alarm: Moment) -> Option<i64> {
    let local = |moment: Moment| match zone.resolve(moment)? {
        Moment::Date(day) => Some(Moment::Local(DateTime::new(day, Time::MIDNIGHT))),
        other => Some(other),
    };
    match (local(start)?, local(alarm)?) {
        (Moment::Utc(start), Moment::Utc(alarm)) | (Moment::Local(start), Moment::Local(alarm)) => {
            Some(alarm.seconds_since_epoch() - start.seconds_since_epoch())
        }
        _ => None,
    }
}

/// Durée iCalendar signée (`-PT15M`, `P1DT2H`).
fn duration(seconds: i64) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let total = seconds.unsigned_abs();
    let (days, rest) = (total / 86_400, total % 86_400);
    let (hours, minutes, secs) = (rest / 3600, rest % 3600 / 60, rest % 60);
    let mut out = format!("{sign}P");
    if days > 0 {
        let _ = write!(out, "{days}D");
    }
    if rest > 0 || days == 0 {
        out.push('T');
        if hours > 0 {
            let _ = write!(out, "{hours}H");
        }
        if minutes > 0 {
            let _ = write!(out, "{minutes}M");
        }
        if secs > 0 || rest == 0 {
            let _ = write!(out, "{secs}S");
        }
    }
    out
}

/// Fichier vCalendar 1.0 `text` traduit en iCalendar ; refusé s'il porte
/// plus de [`MAX_ICALENDAR_EVENTS`] événements.
pub(crate) fn translate(text: &str) -> Result<Translated, CalendarCodecError> {
    let mut out =
        String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Norelly//vCalendar 1.0//FR\r\n");
    let mut zone = Zone::default();
    let mut in_calendar = false;
    let mut event: Option<VEvent> = None;
    // Composants ouverts ignorés (tâche, composant imbriqué) : leur
    // contenu est sauté.
    let mut ignored_depth = 0_usize;
    let mut events = 0_usize;
    let mut skipped = 0_usize;
    for line in logical_lines(text) {
        let Some(p) = property(&line) else {
            continue;
        };
        match p.name.as_str() {
            "BEGIN" => {
                let kind = p.value.trim();
                if ignored_depth > 0 || event.is_some() {
                    ignored_depth += 1;
                } else if kind.eq_ignore_ascii_case("VCALENDAR") {
                    zone = Zone::default();
                    in_calendar = true;
                } else if in_calendar && kind.eq_ignore_ascii_case("VEVENT") {
                    events += 1;
                    if events > MAX_ICALENDAR_EVENTS {
                        return Err(CalendarCodecError::TooManyEvents);
                    }
                    event = Some(VEvent::default());
                } else {
                    ignored_depth += 1;
                }
            }
            "END" => {
                if ignored_depth > 0 {
                    ignored_depth -= 1;
                } else if let Some(done) = event.take() {
                    if !done.write(&zone, &mut out) {
                        skipped += 1;
                    }
                } else {
                    in_calendar = false;
                }
            }
            _ if ignored_depth > 0 => {}
            _ => match event.as_mut() {
                Some(event) => event.read(&p),
                None if in_calendar && p.name == "TZ" => zone.standard = parse_offset(p.value),
                None if in_calendar && p.name == "DAYLIGHT" => zone.read_daylight(p.value),
                None => {}
            },
        }
    }
    // Événement non fermé en fin de fichier : écarté.
    if event.is_some() {
        skipped += 1;
    }
    out.push_str("END:VCALENDAR\r\n");
    Ok(Translated { text: out, skipped })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn only_version_1_0_is_vcalendar_1() {
        assert!(is_vcalendar_1(b"BEGIN:VCALENDAR\r\nVERSION:1.0\r\n"));
        assert!(is_vcalendar_1(
            b"\n  begin:vcalendar\nPRODID:x\nversion: 1.0 \nBEGIN:VEVENT\n"
        ));
        // BOM UTF-8, valeur Windows-1252 avant la version.
        assert!(is_vcalendar_1(
            b"\xEF\xBB\xBFBEGIN:VCALENDAR\nPRODID;X=\xE9:\x80\nVERSION:1.0\n"
        ));
        assert!(!is_vcalendar_1(b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(!is_vcalendar_1(b"BEGIN:VCARD\r\nVERSION:1.0\r\n"));
        // Version après le premier composant : pas celle du VCALENDAR.
        assert!(!is_vcalendar_1(
            b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nVERSION:1.0\n"
        ));
        assert!(!is_vcalendar_1(b""));
    }

    #[test]
    fn offsets_in_every_form() {
        assert_eq!(parse_offset("+01"), Some(3600));
        assert_eq!(parse_offset("-05:00"), Some(-5 * 3600));
        assert_eq!(parse_offset("+0530"), Some(5 * 3600 + 30 * 60));
        assert_eq!(parse_offset("2"), Some(7200));
        assert_eq!(parse_offset("+15"), None);
        assert_eq!(parse_offset("+0160"), None);
        assert_eq!(parse_offset("Europe/Paris"), None);
        assert_eq!(parse_offset(""), None);
    }

    #[test]
    fn moments_in_every_form() {
        let at =
            |h, m, s| DateTime::new(Date::new(2024, 1, 5).unwrap(), Time::new(h, m, s).unwrap());
        assert_eq!(
            parse_moment("20240105"),
            Some(Moment::Date(Date::new(2024, 1, 5).unwrap()))
        );
        assert_eq!(
            parse_moment("20240105T0930"),
            Some(Moment::Local(at(9, 30, 0)))
        );
        assert_eq!(
            parse_moment("2024-01-05T09:30:15Z"),
            Some(Moment::Utc(at(9, 30, 15)))
        );
        assert_eq!(parse_moment("20240105Z"), None);
        assert_eq!(parse_moment("20241305T093000"), None);
        assert_eq!(parse_moment("20240105T2500"), None);
        assert_eq!(parse_moment("2024010"), None);
        assert_eq!(parse_moment("2024+105T093000"), None);
    }

    #[test]
    fn trigger_durations() {
        assert_eq!(duration(-900), "-PT15M");
        assert_eq!(duration(0), "PT0S");
        assert_eq!(duration(90_061), "P1DT1H1M1S");
        assert_eq!(duration(-86_400), "-P1D");
        assert_eq!(duration(i64::MIN), "-P106751991167300DT15H30M8S");
    }

    #[test]
    fn rules_translated() {
        let rule = |raw: &str| translate_rule(raw).map(|(rule, _)| rule);
        assert_eq!(
            rule("W2 MO TU$ #4").as_deref(),
            Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TU")
        );
        // Rangs suivis de leurs jours ; un rang après un jour ouvre une
        // nouvelle liste.
        assert_eq!(
            rule("MP1 1+ 2+ MO 1- FR #0").as_deref(),
            Some("FREQ=MONTHLY;INTERVAL=1;BYDAY=1MO,2MO,-1FR")
        );
        assert_eq!(rule("MP1 1+ #0"), None, "rang sans jour");
        assert_eq!(rule("MP1 6+ MO #0"), None, "sixième lundi");
        assert_eq!(rule("D0 #3"), None, "intervalle nul");
        assert_eq!(rule("W1 XX #3"), None, "jour inconnu");
        assert_eq!(rule("YM1 13 #0"), None, "treizième mois");
        assert_eq!(rule("MD1 32 #0"), None);
        assert_eq!(rule("D1 #x"), None);
        assert_eq!(rule(""), None);
        assert_eq!(rule(&"W1 MO ".repeat(40)), None, "règle démesurée");
        assert!(matches!(
            translate_rule("D1 #0"),
            Some((_, RuleEnd::Forever))
        ));
        assert!(matches!(
            translate_rule("D1 19991231"),
            Some((_, RuleEnd::Until(Moment::Date(_))))
        ));
    }

    #[test]
    fn todos_nested_and_unclosed_components_are_not_events() {
        let translated = translate(
            "BEGIN:VCALENDAR\nVERSION:1.0\n\
             BEGIN:VTODO\nBEGIN:VEVENT\nUID:cachee\nDTSTART:20240105\nEND:VEVENT\nEND:VTODO\n\
             BEGIN:VEVENT\nUID:a\nDTSTART:20240105\nBEGIN:VEVENT\nUID:b\nEND:VEVENT\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:c\nDTSTART:20240105\n",
        )
        .unwrap();
        assert_eq!(translated.text.matches("BEGIN:VEVENT").count(), 1);
        assert!(translated.text.contains("UID:a\r\n"));
        assert!(!translated.text.contains("cachee"));
        assert_eq!(translated.skipped, 1, "événement non fermé");
    }

    #[test]
    fn texts_are_escaped_for_icalendar() {
        let translated = translate(
            "BEGIN:VCALENDAR\nVERSION:1.0\nBEGIN:VEVENT\nUID:a\\;b\nDTSTART:20240105\n\
             SUMMARY:Un\\nDeux, trois; quatre\\\\\nX-EVIL;ENCODING=QUOTED-PRINTABLE:a=0D=0AEND:VEVENT\n\
             X-bad name:x\nEND:VEVENT\nEND:VCALENDAR\n",
        )
        .unwrap();
        let text = translated.text;
        assert!(text.contains("UID:a\\;b\r\n"), "{text}");
        assert!(
            text.contains("SUMMARY:Un\\nDeux\\, trois\\; quatre\\\\\r\n"),
            "{text}"
        );
        // Un saut de ligne décodé ne ferme pas l'événement.
        assert!(text.contains("X-EVIL:a\\nEND:VEVENT\r\n"), "{text}");
        assert!(!text.contains("bad"), "{text}");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Contenu quelconque : ni panique, ni plus d'événements écrits et
        /// écartés que de VEVENT ouverts.
        #[test]
        fn any_content_translates_without_panic(body in "(?s).{0,400}") {
            let text = format!("BEGIN:VCALENDAR\nVERSION:1.0\n{body}");
            if let Ok(translated) = translate(&text) {
                let opened = text.to_ascii_uppercase().matches("BEGIN:VEVENT").count();
                let written = translated.text.matches("BEGIN:VEVENT").count();
                prop_assert!(written + translated.skipped <= opened);
            }
        }
    }
}

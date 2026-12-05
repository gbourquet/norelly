//! Disponibilités des participants demandées au serveur d'agenda
//! (RFC 6638 § 5 : requête `VFREEBUSY` iTIP `REQUEST` postée sur la boîte
//! d'envoi CalDAV, réponse `schedule-response`), sans E/S.
//!
//! - [`FreeBusyRequest`] : la requête (organisateur, participants,
//!   période), écrite en iCalendar par [`FreeBusyRequest::to_ical`] ;
//! - [`read_answers`] : les réponses du serveur, une par participant,
//!   lues et revalidées ([`parse_free_busy`]) ; un participant sans
//!   réponse lisible a des disponibilités inconnues.
//!
//! Tout ce que le serveur renvoie est hostile : taille, nombre de
//! périodes et forme des dates sont bornés et vérifiés.

use super::availability::{MAX_BUSY_PERIODS, TimeSlot, merge_busy};
use super::expansion::ExpansionRange;
use super::itip::same_address;
use super::time::{Date, DateTime, Instant, Time};
use crate::address::EmailAddress;

#[cfg(test)]
mod tests;

/// Participants interrogés au plus en une requête.
pub const MAX_FREEBUSY_ATTENDEES: usize = 50;
/// Taille au plus de la réponse d'un participant (`calendar-data`).
pub const MAX_FREEBUSY_DATA_BYTES: usize = 256 * 1024;
/// Taille au plus de la réponse du serveur (`schedule-response`).
pub const MAX_SCHEDULE_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
/// Longueur au plus de l'identifiant d'une requête.
pub const MAX_REQUEST_ID_CHARS: usize = 64;

/// Requête refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FreeBusyError {
    #[error("aucun participant à interroger")]
    NoAttendee,
    #[error("identifiant de requête invalide")]
    InvalidId,
}

/// Requête de disponibilités, à poster sur la boîte d'envoi du compte de
/// l'organisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeBusyRequest {
    id: String,
    organizer: EmailAddress,
    attendees: Vec<EmailAddress>,
    range: ExpansionRange,
    stamp: Instant,
}

impl FreeBusyRequest {
    /// Requête `id` (lettres, chiffres et tirets, au plus
    /// [`MAX_REQUEST_ID_CHARS`] ; tiré au hasard par l'appelant) de
    /// `organizer` sur `range`, horodatée `stamp`. Les participants sont
    /// pris une fois chacun, sans l'organisateur, au plus
    /// [`MAX_FREEBUSY_ATTENDEES`] ; `NoAttendee` s'il n'en reste aucun.
    pub fn new(
        id: &str,
        organizer: EmailAddress,
        attendees: &[EmailAddress],
        range: ExpansionRange,
        stamp: Instant,
    ) -> Result<Self, FreeBusyError> {
        if id.is_empty()
            || id.chars().count() > MAX_REQUEST_ID_CHARS
            || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(FreeBusyError::InvalidId);
        }
        let mut kept: Vec<EmailAddress> = Vec::new();
        for attendee in attendees {
            if kept.len() == MAX_FREEBUSY_ATTENDEES {
                break;
            }
            if !same_address(attendee, &organizer)
                && !kept.iter().any(|k| same_address(k, attendee))
            {
                kept.push(attendee.clone());
            }
        }
        if kept.is_empty() {
            return Err(FreeBusyError::NoAttendee);
        }
        Ok(Self {
            id: id.to_owned(),
            organizer,
            attendees: kept,
            range,
            stamp,
        })
    }

    /// Participants interrogés.
    #[must_use]
    pub fn attendees(&self) -> &[EmailAddress] {
        &self.attendees
    }

    #[must_use]
    pub const fn organizer(&self) -> &EmailAddress {
        &self.organizer
    }

    /// Période demandée.
    #[must_use]
    pub const fn range(&self) -> ExpansionRange {
        self.range
    }

    /// Texte iCalendar de la requête (`METHOD:REQUEST`, un `VFREEBUSY`),
    /// lignes terminées par CRLF et pliées à 75 octets.
    #[must_use]
    pub fn to_ical(&self) -> String {
        let mut lines = vec![
            "BEGIN:VCALENDAR".to_owned(),
            "VERSION:2.0".to_owned(),
            "PRODID:-//Norelly//Norelly//FR".to_owned(),
            "METHOD:REQUEST".to_owned(),
            "BEGIN:VFREEBUSY".to_owned(),
            format!("UID:{}", self.id),
            format!("DTSTAMP:{}", utc_text(self.stamp)),
            format!("DTSTART:{}", utc_text(self.range.start())),
            format!("DTEND:{}", utc_text(self.range.end())),
            format!("ORGANIZER:mailto:{}", self.organizer),
        ];
        lines.extend(
            self.attendees
                .iter()
                .map(|a| format!("ATTENDEE:mailto:{a}")),
        );
        lines.push("END:VFREEBUSY".to_owned());
        lines.push("END:VCALENDAR".to_owned());
        lines.iter().map(|line| folded(line)).collect()
    }
}

/// Réponse du serveur pour un destinataire, telle que lue par
/// l'adaptateur (`recipient`, `request-status`, `calendar-data`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeBusyAnswer {
    /// Adresse du destinataire (`mailto:…`), brute.
    pub recipient: String,
    /// Statut de la demande (`2.0;Success`), brut.
    pub status: String,
    /// Disponibilités du destinataire (VCALENDAR `METHOD:REPLY`), brutes.
    pub data: Option<String>,
}

/// Disponibilités d'un participant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParticipantBusy {
    /// Périodes occupées, triées et fusionnées (vide : libre partout).
    Known(Vec<TimeSlot>),
    /// Inconnues : pas de réponse, refus du serveur, réponse illisible.
    Unknown,
}

/// Disponibilités de chacun des participants `wanted`, dans leur ordre,
/// d'après les réponses `answers` à une requête sur `range`. Une réponse
/// compte si son destinataire est le participant (`mailto:`, sans tenir
/// compte de la casse du domaine), si son statut est un succès (`2.x`) et
/// si ses disponibilités sont lisibles ([`parse_free_busy`]).
#[must_use]
pub fn read_answers(
    wanted: &[EmailAddress],
    answers: &[FreeBusyAnswer],
    range: ExpansionRange,
) -> Vec<(EmailAddress, ParticipantBusy)> {
    wanted
        .iter()
        .map(|attendee| {
            let busy = answers
                .iter()
                .find(|answer| {
                    recipient_address(&answer.recipient).is_some_and(|r| same_address(&r, attendee))
                })
                .filter(|answer| succeeded(&answer.status))
                .and_then(|answer| answer.data.as_deref())
                .and_then(|data| parse_free_busy(data, range))
                .map_or(ParticipantBusy::Unknown, ParticipantBusy::Known);
            (attendee.clone(), busy)
        })
        .collect()
}

/// Périodes occupées d'une réponse `VFREEBUSY` (`FREEBUSY`, hors
/// `FBTYPE=FREE`), en UTC, ramenées à `range`, triées et fusionnées ;
/// `None` si la réponse est trop grosse, sans `VFREEBUSY`, porte une
/// période illisible ou plus de [`MAX_BUSY_PERIODS`] périodes.
#[must_use]
pub fn parse_free_busy(data: &str, range: ExpansionRange) -> Option<Vec<TimeSlot>> {
    if data.len() > MAX_FREEBUSY_DATA_BYTES {
        return None;
    }
    let mut stack: Vec<String> = Vec::new();
    let mut seen = false;
    let mut periods = 0_usize;
    let mut busy = Vec::new();
    for line in unfold(data) {
        let Some((head, value)) = line.split_once(':') else {
            continue;
        };
        let mut parts = head.split(';');
        let name = parts.next().unwrap_or_default().trim();
        if name.eq_ignore_ascii_case("BEGIN") {
            let component = value.trim().to_ascii_uppercase();
            seen |= component == "VFREEBUSY";
            stack.push(component);
            continue;
        }
        if name.eq_ignore_ascii_case("END") {
            stack.pop();
            continue;
        }
        if !name.eq_ignore_ascii_case("FREEBUSY") || stack.last().is_none_or(|c| c != "VFREEBUSY") {
            continue;
        }
        let free = parts.any(|param| {
            param.split_once('=').is_some_and(|(key, value)| {
                key.trim().eq_ignore_ascii_case("FBTYPE")
                    && value.trim().eq_ignore_ascii_case("FREE")
            })
        });
        for period in value.split(',') {
            let (start, end) = parse_period(period.trim())?;
            periods += 1;
            if periods > MAX_BUSY_PERIODS {
                return None;
            }
            if !free
                && let Some(slot) = TimeSlot::new(start.max(range.start()), end.min(range.end()))
            {
                busy.push(slot);
            }
        }
    }
    seen.then(|| merge_busy(busy))
}

/// Adresse d'un destinataire `mailto:…` (préfixe sans tenir compte de la
/// casse).
fn recipient_address(raw: &str) -> Option<EmailAddress> {
    let raw = raw.trim();
    if !raw.get(..7)?.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    EmailAddress::parse(raw.get(7..)?).ok()
}

/// Statut iTIP de succès (`2`, `2.0`, `2.8`… ; RFC 5546 § 3.6).
fn succeeded(status: &str) -> bool {
    let code = status.trim().split(';').next().unwrap_or_default().trim();
    let mut numbers = code.split('.');
    numbers.next() == Some("2")
        && numbers.all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Heure UTC `AAAAMMJJTHHMMSSZ`.
fn utc_text(at: Instant) -> String {
    let utc = at.to_utc();
    let (date, time) = (utc.date(), utc.time());
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        date.year(),
        date.month(),
        date.day(),
        time.hour(),
        time.minute(),
        time.second()
    )
}

/// Ligne iCalendar terminée par CRLF, pliée à 75 octets (RFC 5545
/// § 3.1), sans couper un caractère.
fn folded(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + line.len() / 25 + 2);
    let mut width = 0;
    for c in line.chars() {
        if width + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push_str("\r\n");
    out
}

/// Lignes logiques (pliage défait).
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for physical in text.split('\n') {
        let physical = physical.strip_suffix('\r').unwrap_or(physical);
        if let Some(rest) = physical.strip_prefix([' ', '\t'])
            && let Some(last) = lines.last_mut()
        {
            last.push_str(rest);
        } else {
            lines.push(physical.to_owned());
        }
    }
    lines
}

/// Période `début/fin` ou `début/durée`, en UTC, non vide.
fn parse_period(raw: &str) -> Option<(Instant, Instant)> {
    let (start, rest) = raw.split_once('/')?;
    let start = parse_utc(start)?;
    let end = if rest.starts_with(['P', 'p', '+', '-']) {
        start.checked_add(parse_duration(rest)?)?
    } else {
        parse_utc(rest)?
    };
    (end > start).then_some((start, end))
}

/// Heure UTC `AAAAMMJJTHHMMSSZ`.
pub(crate) fn parse_utc(raw: &str) -> Option<Instant> {
    let raw = raw.strip_suffix(['Z', 'z'])?;
    let (date, time) = raw.split_once(['T', 't'])?;
    if date.len() != 8
        || time.len() != 6
        || !date.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let number = |text: &str| text.parse::<u16>().ok();
    let small = |text: &str| number(text).and_then(|n| u8::try_from(n).ok());
    let date = Date::new(
        i32::from(number(&date[..4])?),
        small(&date[4..6])?,
        small(&date[6..])?,
    )
    .ok()?;
    let time = Time::new(small(&time[..2])?, small(&time[2..4])?, small(&time[4..])?).ok()?;
    Some(Instant::from_utc(DateTime::new(date, time)))
}

/// Durée positive (`P1W`, `P1DT2H`, `PT1H30M`, RFC 5545 § 3.3.6), en
/// secondes, d'au plus un an ; une durée négative est refusée.
fn parse_duration(raw: &str) -> Option<i64> {
    const MAX_SECONDS: i64 = 366 * 86_400;
    let raw = raw.strip_prefix('+').unwrap_or(raw);
    let rest = raw.strip_prefix(['P', 'p'])?;
    let mut total: i64 = 0;
    let mut number = String::new();
    let mut in_time = false;
    let mut any = false;
    for c in rest.chars() {
        if c.is_ascii_digit() {
            if number.len() >= 9 {
                return None;
            }
            number.push(c);
            continue;
        }
        let unit = match c.to_ascii_uppercase() {
            'T' if number.is_empty() && !in_time => {
                in_time = true;
                continue;
            }
            'W' if !in_time => 7 * 86_400,
            'D' if !in_time => 86_400,
            'H' if in_time => 3600,
            'M' if in_time => 60,
            'S' if in_time => 1,
            _ => return None,
        };
        let value: i64 = number.parse().ok()?;
        number.clear();
        total = total.checked_add(value.checked_mul(unit)?)?;
        any = true;
    }
    (any && number.is_empty() && total > 0 && total <= MAX_SECONDS).then_some(total)
}

/// Périodes où l'un au moins est occupé : l'utilisateur (`own`) et les
/// participants dont les disponibilités sont connues ; triées et
/// fusionnées.
#[must_use]
pub fn combined_busy(
    own: &[TimeSlot],
    attendees: &[(EmailAddress, ParticipantBusy)],
) -> Vec<TimeSlot> {
    let known = attendees.iter().flat_map(|(_, busy)| match busy {
        ParticipantBusy::Known(slots) => slots.as_slice(),
        ParticipantBusy::Unknown => &[],
    });
    merge_busy(own.iter().chain(known).copied())
}

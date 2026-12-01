//! Invitations (iTIP, RFC 5546) : méthode, organisateur, participants et
//! statut traduits entre `calcard-next` et le modèle du domaine.
//!
//! Un organisateur ou un participant n'entre dans le modèle que désigné
//! par une adresse électronique valide (`mailto:`) ; sinon (salle
//! désignée par un `urn:`, adresse illisible) il reste parmi les
//! propriétés inconnues, réécrit tel quel. Ses paramètres que le modèle ne
//! connaît pas (`CUTYPE`, `SENT-BY`, `DELEGATED-TO`, `X-…`) sont gardés
//! dans une propriété écrite seule (`ATTENDEE;CUTYPE=ROOM:`), relue dans
//! un VEVENT d'emballage à l'écriture : elle ne peut rien y ajouter
//! d'autre que des paramètres.

use calcard_next::icalendar::{
    ICalendar, ICalendarEntry, ICalendarMethod, ICalendarParameter, ICalendarParameterName,
    ICalendarParameterValue, ICalendarParticipationRole, ICalendarParticipationStatus,
    ICalendarProperty, ICalendarStatus, ICalendarValue, Uri,
};
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::event::clean_single_line;
use norelly_domain::calendar::itip::{
    Attendee, AttendeeRole, EventStatus, MAX_PARTICIPANT_NAME_CHARS, Method, Organizer, PartStat,
    ParticipantParams,
};

/// Méthode iTIP d'une propriété `METHOD` ; `None` pour une valeur
/// inconnue.
pub(crate) fn read_method(entry: &ICalendarEntry) -> Option<Method> {
    Method::parse(entry.values.first()?.as_text()?)
}

/// Propriété `METHOD` d'un message iTIP.
pub(crate) fn method_entry(method: Method) -> ICalendarEntry {
    let value = match method {
        Method::Publish => ICalendarMethod::Publish,
        Method::Request => ICalendarMethod::Request,
        Method::Reply => ICalendarMethod::Reply,
        Method::Add => ICalendarMethod::Add,
        Method::Cancel => ICalendarMethod::Cancel,
        Method::Refresh => ICalendarMethod::Refresh,
        Method::Counter => ICalendarMethod::Counter,
        Method::DeclineCounter => ICalendarMethod::Declinecounter,
    };
    ICalendarEntry::new(ICalendarProperty::Method).with_value(value)
}

/// Statut d'un VEVENT ; `None` pour un statut inconnu ou propre aux
/// tâches, gardé alors parmi les propriétés inconnues.
pub(crate) fn read_status(entry: &ICalendarEntry) -> Option<EventStatus> {
    EventStatus::parse(entry.values.first()?.as_text()?)
}

pub(crate) fn status_entry(status: EventStatus) -> ICalendarEntry {
    let value = match status {
        EventStatus::Tentative => ICalendarStatus::Tentative,
        EventStatus::Confirmed => ICalendarStatus::Confirmed,
        EventStatus::Cancelled => ICalendarStatus::Cancelled,
    };
    ICalendarEntry::new(ICalendarProperty::Status).with_value(value)
}

/// Organisateur ou participant lu : adresse, nom, paramètres du modèle,
/// autres paramètres gardés.
struct Participant {
    address: EmailAddress,
    name: String,
    role: AttendeeRole,
    partstat: PartStat,
    rsvp: bool,
    params: ParticipantParams,
}

/// Adresse d'une valeur `mailto:` (casse du schéma indifférente).
fn mail_address(entry: &ICalendarEntry) -> Option<EmailAddress> {
    let [value] = entry.values.as_slice() else {
        return None;
    };
    let text = value.as_text()?.trim();
    let scheme = text.get(..7)?;
    if !scheme.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    EmailAddress::parse(text.get(7..)?).ok()
}

/// Texte d'un paramètre.
fn param_text(value: &ICalendarParameterValue) -> Option<&str> {
    value.as_text()
}

fn read_participant(entry: &ICalendarEntry, attendee: bool) -> Option<Participant> {
    let address = mail_address(entry)?;
    let mut name = String::new();
    let mut role = AttendeeRole::Required;
    let mut partstat = PartStat::NeedsAction;
    let mut rsvp = false;
    let mut others = Vec::new();
    for param in &entry.params {
        match (&param.name, attendee) {
            (ICalendarParameterName::Cn, _) if name.is_empty() => {
                name = clean_single_line(
                    param_text(&param.value).unwrap_or_default(),
                    MAX_PARTICIPANT_NAME_CHARS,
                );
            }
            (ICalendarParameterName::Role, true) => {
                role = AttendeeRole::parse(param_text(&param.value).unwrap_or_default());
            }
            (ICalendarParameterName::Partstat, true) => {
                partstat = PartStat::parse(param_text(&param.value).unwrap_or_default());
            }
            (ICalendarParameterName::Rsvp, true) => {
                rsvp = match &param.value {
                    ICalendarParameterValue::Bool(value) => *value,
                    value => param_text(value).is_some_and(|t| t.eq_ignore_ascii_case("TRUE")),
                };
            }
            // Second `CN` : écarté, comme une propriété à valeur unique
            // en double.
            (ICalendarParameterName::Cn, _) => {}
            _ => others.push(param.clone()),
        }
    }
    let params = if others.is_empty() {
        ParticipantParams::default()
    } else {
        let mut kept = ICalendarEntry::new(entry.name.clone());
        kept.params = others;
        let mut raw = String::new();
        kept.write_to(&mut raw).ok()?;
        ParticipantParams::new(raw).ok()?
    };
    Some(Participant {
        address,
        name,
        role,
        partstat,
        rsvp,
        params,
    })
}

/// Organisateur du modèle lu d'un `ORGANIZER` ; `None` s'il n'est pas
/// désigné par une adresse électronique valide (ou ses paramètres
/// inconnus sont démesurés).
pub(crate) fn read_organizer(entry: &ICalendarEntry) -> Option<Organizer> {
    let participant = read_participant(entry, false)?;
    Some(Organizer {
        address: participant.address,
        name: participant.name,
        params: participant.params,
    })
}

/// Participant du modèle lu d'un `ATTENDEE` ; `None` comme pour
/// [`read_organizer`].
pub(crate) fn read_attendee(entry: &ICalendarEntry) -> Option<Attendee> {
    let participant = read_participant(entry, true)?;
    Some(Attendee {
        address: participant.address,
        name: participant.name,
        role: participant.role,
        partstat: participant.partstat,
        rsvp: participant.rsvp,
        params: participant.params,
    })
}

/// Paramètres gardés d'un participant, relus de leur propriété écrite
/// seule dans un VEVENT d'emballage : ceux de la première propriété
/// seulement, jamais le modèle (`CN`, `ROLE`, `PARTSTAT`, `RSVP`).
fn kept_params(params: &ParticipantParams) -> Vec<ICalendarParameter> {
    if params.is_empty() {
        return Vec::new();
    }
    let wrapped = format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{}END:VEVENT\r\nEND:VCALENDAR\r\n",
        params.as_str()
    );
    let Ok(source) = ICalendar::parse(&wrapped) else {
        return Vec::new();
    };
    source
        .components
        .iter()
        .flat_map(|c| c.entries.iter())
        .find(|e| {
            matches!(
                e.name,
                ICalendarProperty::Attendee | ICalendarProperty::Organizer
            )
        })
        .map(|e| {
            e.params
                .iter()
                .filter(|p| {
                    !matches!(
                        p.name,
                        ICalendarParameterName::Cn
                            | ICalendarParameterName::Role
                            | ICalendarParameterName::Partstat
                            | ICalendarParameterName::Rsvp
                    )
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn mailto(address: &EmailAddress) -> ICalendarValue {
    ICalendarValue::Uri(Uri::Location(format!("mailto:{address}")))
}

pub(crate) fn organizer_entry(organizer: &Organizer) -> ICalendarEntry {
    let mut entry = ICalendarEntry::new(ICalendarProperty::Organizer);
    if !organizer.name.is_empty() {
        entry
            .params
            .push(ICalendarParameter::cn(organizer.name.clone()));
    }
    entry.params.extend(kept_params(&organizer.params));
    entry.values.push(mailto(&organizer.address));
    entry
}

pub(crate) fn attendee_entry(attendee: &Attendee) -> ICalendarEntry {
    let mut entry = ICalendarEntry::new(ICalendarProperty::Attendee);
    if !attendee.name.is_empty() {
        entry
            .params
            .push(ICalendarParameter::cn(attendee.name.clone()));
    }
    let role = match attendee.role {
        AttendeeRole::Chair => ICalendarParticipationRole::Chair,
        AttendeeRole::Required => ICalendarParticipationRole::ReqParticipant,
        AttendeeRole::Optional => ICalendarParticipationRole::OptParticipant,
        AttendeeRole::NonParticipant => ICalendarParticipationRole::NonParticipant,
    };
    entry
        .params
        .push(ICalendarParameter::new(ICalendarParameterName::Role, role));
    let partstat = match attendee.partstat {
        PartStat::NeedsAction => ICalendarParticipationStatus::NeedsAction,
        PartStat::Accepted => ICalendarParticipationStatus::Accepted,
        PartStat::Declined => ICalendarParticipationStatus::Declined,
        PartStat::Tentative => ICalendarParticipationStatus::Tentative,
        PartStat::Delegated => ICalendarParticipationStatus::Delegated,
    };
    entry.params.push(ICalendarParameter::new(
        ICalendarParameterName::Partstat,
        partstat,
    ));
    if attendee.rsvp {
        entry
            .params
            .push(ICalendarParameter::new(ICalendarParameterName::Rsvp, true));
    }
    entry.params.extend(kept_params(&attendee.params));
    entry.values.push(mailto(&attendee.address));
    entry
}

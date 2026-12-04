//! Fichier d'agenda joint à un mail (ADR-018) : billet de train,
//! réservation, programme de conférence. Ce n'est pas une invitation : il
//! n'attend aucune réponse, il s'ajoute à l'agenda par l'import
//! ([`super::import`], doublons reconnus par `UID`).
//!
//! - [`is_calendar_attachment`] : la pièce jointe est-elle un fichier
//!   d'agenda (d'après son type ou son nom) ;
//! - [`attached_calendar`] : ce que le fichier lu propose d'ajouter (un
//!   événement, ou leur nombre), ou rien s'il ne s'ajoute pas ainsi.

use super::codec::DecodedCalendar;
use super::event::Event;
use super::import::check_importable;
use super::itip::{Method, main_event};

/// Types d'un fichier iCalendar.
const CALENDAR_MEDIA_TYPES: [&str; 2] = ["text/calendar", "application/ics"];

/// Extension d'un fichier iCalendar.
const CALENDAR_EXTENSION: &str = ".ics";

/// La pièce jointe de type `media_type`, nommée `name`, est un fichier
/// d'agenda : type iCalendar, ou nom en `.ics` (casse indifférente), quel
/// que soit le type annoncé (souvent `application/octet-stream`).
#[must_use]
pub fn is_calendar_attachment(media_type: &str, name: Option<&str>) -> bool {
    let media_type = media_type.trim();
    CALENDAR_MEDIA_TYPES
        .iter()
        .any(|t| t.eq_ignore_ascii_case(media_type))
        || name.is_some_and(|name| {
            name.len() > CALENDAR_EXTENSION.len()
                && name
                    .get(name.len() - CALENDAR_EXTENSION.len()..)
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(CALENDAR_EXTENSION))
        })
}

/// Nombre maximal de fichiers d'agenda joints lus par message : les
/// suivants restent des pièces jointes ordinaires (un message hostile ne
/// fait pas lire des centaines de fichiers à son ouverture).
pub const MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE: usize = 3;

/// Pour chaque pièce jointe d'un message (type, nom), dans l'ordre : est-ce
/// un fichier d'agenda à lire ([`is_calendar_attachment`]), parmi les
/// [`MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE`] premiers.
#[must_use]
pub fn calendar_attachments_to_read<'a>(
    attachments: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Vec<bool> {
    let mut left = MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE;
    attachments
        .into_iter()
        .map(|(media_type, name)| {
            let read = left > 0 && is_calendar_attachment(media_type, name);
            if read {
                left -= 1;
            }
            read
        })
        .collect()
}

/// Ce qu'un fichier d'agenda joint propose d'ajouter à l'agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachedCalendar {
    /// Un seul événement (ou une série) : celui qui le décrit (la série,
    /// sinon sa première occurrence modifiée).
    One(Box<Event>),
    /// Plusieurs événements (séries comptées une fois).
    Several(usize),
}

/// Ce que le fichier joint `decoded` propose d'ajouter à l'agenda, ou
/// `None` s'il ne s'ajoute pas ainsi :
/// - un fichier sans méthode ou publié (`METHOD:PUBLISH`), avec un ou
///   plusieurs événements, s'ajoute ;
/// - un message d'invitation (requête, réponse, annulation…) se traite
///   par la carte de l'invitation, pas par un ajout ;
/// - un fichier que l'import refuse (sans événement, démesuré) ne propose
///   rien.
#[must_use]
pub fn attached_calendar(decoded: &DecodedCalendar) -> Option<AttachedCalendar> {
    if !matches!(decoded.method, None | Some(Method::Publish)) {
        return None;
    }
    check_importable(decoded).ok()?;
    match decoded.objects.as_slice() {
        [object] => main_event(object).map(|event| AttachedCalendar::One(Box::new(event.clone()))),
        objects => Some(AttachedCalendar::Several(objects.len())),
    }
}

#[cfg(test)]
mod tests;

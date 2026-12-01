//! Lecture et écriture iCalendar (VCALENDAR, VEVENT) par le port
//! [`crate::ports::CalendarCodec`] : import d'un fichier, invitations,
//! CalDAV (ADR-018). Les entrées sont hostiles : taille lue et nombre
//! d'événements bornés avant toute analyse.

use super::itip::Method;
use super::object::CalendarObject;

/// Taille maximale d'un fichier iCalendar lu, en octets.
pub const MAX_ICALENDAR_BYTES: usize = 10 << 20;
/// Événements (VEVENT) au plus dans un fichier lu ou écrit.
pub const MAX_ICALENDAR_EVENTS: usize = 10_000;

/// Contenu d'un fichier iCalendar : la méthode iTIP du premier VCALENDAR
/// (`METHOD`, absente d'un simple fichier), les objets lus, et le nombre
/// d'événements écartés (invalides selon le domaine).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCalendar {
    pub method: Option<Method>,
    pub objects: Vec<CalendarObject>,
    pub skipped: usize,
}

/// Lecture ou écriture refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalendarCodecError {
    #[error("fichier de plus de {MAX_ICALENDAR_BYTES} octets")]
    TooLarge,
    #[error("plus de {MAX_ICALENDAR_EVENTS} événements")]
    TooManyEvents,
    #[error("contenu qui n'est pas de l'iCalendar")]
    NotICalendar,
}

//! Lecture et écriture iCalendar (VCALENDAR, VEVENT, VTODO) par le port
//! [`crate::ports::CalendarCodec`] : import d'un fichier, invitations,
//! CalDAV (ADR-018). Les entrées sont hostiles : taille lue et nombre
//! d'événements bornés avant toute analyse, nombre de tâches lues borné.

use super::itip::Method;
use super::object::CalendarObject;
use crate::tasks::task::Task;

/// Taille maximale d'un fichier iCalendar lu, en octets.
pub const MAX_ICALENDAR_BYTES: usize = 10 << 20;
/// Événements (VEVENT) au plus dans un fichier lu ou écrit.
pub const MAX_ICALENDAR_EVENTS: usize = 10_000;

/// Tâches (VTODO) au plus lues d'un fichier ou écrites dans un fichier ;
/// au-delà, les tâches lues sont écartées et comptées.
pub const MAX_ICALENDAR_TASKS: usize = 10_000;

/// Contenu d'un fichier iCalendar : la méthode iTIP du premier VCALENDAR
/// (`METHOD`, absente d'un simple fichier), les objets lus, et le nombre
/// d'événements écartés (invalides selon le domaine) ; les tâches à part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCalendar {
    pub method: Option<Method>,
    pub objects: Vec<CalendarObject>,
    pub skipped: usize,
    pub tasks: DecodedTasks,
}

/// Tâches (VTODO) d'un fichier iCalendar : celles que le domaine accepte,
/// une par `UID`, dans l'ordre du fichier, et le nombre de tâches écartées
/// (refusées, `UID` en double, occurrence modifiée d'une tâche répétée,
/// au-delà de [`MAX_ICALENDAR_TASKS`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DecodedTasks {
    pub tasks: Vec<Task>,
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

/// `UID` d'un événement lu dans un fichier qui n'en porte pas (vCalendar
/// 1.0 de vieux téléphones ou d'Outlook) : empreinte de ses champs
/// `fields` (début, fin, titre, répétition), si bien qu'un même fichier
/// importé deux fois donne les mêmes `UID` et que ses événements sont
/// reconnus comme déjà importés. Deux événements de mêmes champs n'en
/// font qu'un. L'empreinte (deux FNV-1a de 64 bits) n'a rien de
/// cryptographique : un fichier peut de toute façon choisir ses `UID`.
#[must_use]
pub fn derived_uid(fields: &[&str]) -> String {
    const PRIME: u64 = 0x0000_0100_0000_01B3;
    let mut hashes = [0xCBF2_9CE4_8422_2325_u64, 0x6C62_272E_07BB_0142_u64];
    for field in fields {
        // Longueur, puis contenu : les champs ne se confondent pas.
        let length = (field.len() as u64).to_le_bytes();
        for byte in length.iter().chain(field.as_bytes()) {
            for hash in &mut hashes {
                *hash = (*hash ^ u64::from(*byte)).wrapping_mul(PRIME);
            }
        }
    }
    let [first, second] = hashes;
    format!("{first:016x}{second:016x}@vcalendar.norelly")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::event::check_uid;

    #[test]
    fn derived_uid_is_stable_valid_and_tells_fields_apart() {
        let fields = ["20240105T090000Z", "20240105T100000Z", "Réunion"];
        let uid = derived_uid(&fields);
        assert_eq!(uid, derived_uid(&fields));
        assert_eq!(check_uid(&uid), Ok(()));
        assert!(uid.ends_with("@vcalendar.norelly"), "{uid}");
        assert_ne!(
            uid,
            derived_uid(&["20240105T090000Z", "20240105T100000Z", "Réunions"])
        );
        // La séparation des champs compte : « ab » + « c » ≠ « a » + « bc ».
        assert_ne!(derived_uid(&["ab", "c"]), derived_uid(&["a", "bc"]));
        assert_ne!(derived_uid(&["a"]), derived_uid(&["a", ""]));
    }
}

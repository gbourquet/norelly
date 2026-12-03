//! Partage de l'agenda (ADR-018) : un agenda entier enregistré dans un
//! fichier iCalendar que les autres agendas (Google, Outlook, Apple)
//! savent importer, un événement envoyé par mail en pièce jointe.
//!
//! Les bornes de l'export sont celles de la lecture : tout fichier
//! exporté se réimporte. Le nom du fichier proposé vient du nom de
//! l'agenda (ou du titre de l'événement), rendu sûr comme celui d'une
//! pièce jointe. Le lien vers un mail d'origine ne sort jamais du poste.

use super::agenda::CalendarOwner;
use super::codec::{MAX_ICALENDAR_BYTES, MAX_ICALENDAR_EVENTS};
use super::object::CalendarObject;
use crate::account::AccountId;
use crate::reading::safe_file_name_or;

/// Événements (VEVENT) au plus dans un agenda exporté : ceux d'un
/// fichier lu.
pub const MAX_CALENDAR_EXPORT_EVENTS: usize = MAX_ICALENDAR_EVENTS;
/// Taille maximale d'un fichier exporté, en octets : celle d'un fichier
/// lu.
pub const MAX_CALENDAR_EXPORT_BYTES: usize = MAX_ICALENDAR_BYTES;
/// Extension d'un fichier iCalendar.
pub const CALENDAR_FILE_EXTENSION: &str = "ics";
/// Nom de base proposé quand le nom de l'agenda ou le titre de
/// l'événement est vide ou inutilisable.
pub const DEFAULT_CALENDAR_FILE_STEM: &str = "agenda";

/// Export refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalendarExportError {
    /// Agenda sans événement.
    #[error("aucun événement à exporter")]
    Empty,
    /// Plus de [`MAX_CALENDAR_EXPORT_EVENTS`] événements, ou fichier de
    /// plus de [`MAX_CALENDAR_EXPORT_BYTES`] octets.
    #[error("agenda trop gros pour un fichier")]
    TooLarge,
}

/// Nom du fichier iCalendar proposé pour `stem` (nom de l'agenda, titre de
/// l'événement) : rendu sûr comme un nom de pièce jointe (ni séparateur,
/// ni caractère interdit, ni nom réservé de Windows), ses points
/// intérieurs changés en `_` (aucune extension intermédiaire), suivi de
/// `.ics` ; vide ou inutilisable, [`DEFAULT_CALENDAR_FILE_STEM`].
#[must_use]
pub fn calendar_file_name(stem: &str) -> String {
    let stem = safe_file_name_or(stem, DEFAULT_CALENDAR_FILE_STEM).replace('.', "_");
    safe_file_name_or(
        &format!("{stem}.{CALENDAR_FILE_EXTENSION}"),
        &format!("{DEFAULT_CALENDAR_FILE_STEM}.{CALENDAR_FILE_EXTENSION}"),
    )
}

/// Nombre d'événements (principal et occurrences modifiées) de `objects`.
#[must_use]
pub fn event_count(objects: &[CalendarObject]) -> usize {
    objects
        .iter()
        .map(|o| usize::from(o.master().is_some()) + o.overrides().len())
        .sum()
}

/// Les objets d'un agenda s'exportent-ils ? Au moins un événement, au
/// plus [`MAX_CALENDAR_EXPORT_EVENTS`] ; rend leur nombre.
pub fn check_calendar_export(objects: &[CalendarObject]) -> Result<usize, CalendarExportError> {
    match event_count(objects) {
        0 => Err(CalendarExportError::Empty),
        n if n > MAX_CALENDAR_EXPORT_EVENTS => Err(CalendarExportError::TooLarge),
        n => Ok(n),
    }
}

/// Un fichier de `bytes` octets tient-il dans un export (il se
/// réimporte) ?
pub fn check_export_size(bytes: usize) -> Result<(), CalendarExportError> {
    if bytes > MAX_CALENDAR_EXPORT_BYTES {
        return Err(CalendarExportError::TooLarge);
    }
    Ok(())
}

/// Compte qui envoie par mail un événement d'un agenda de `owner`, parmi
/// les comptes `accounts` : celui de l'agenda ; pour un agenda « Sur cet
/// ordinateur », `shown` (le compte affiché) s'il est l'un des comptes,
/// sinon le premier ; `None` sans compte.
#[must_use]
pub fn event_mail_sender(
    owner: CalendarOwner,
    shown: Option<AccountId>,
    accounts: &[AccountId],
) -> Option<AccountId> {
    match owner {
        CalendarOwner::Account(account) => Some(account),
        CalendarOwner::ThisComputer => shown
            .filter(|shown| accounts.contains(shown))
            .or_else(|| accounts.first().copied()),
    }
}

/// Titre d'un objet envoyé par mail (sujet du message, nom de la pièce
/// jointe) : celui de l'événement principal, sinon de la première
/// occurrence modifiée.
#[must_use]
pub fn event_mail_title(object: &CalendarObject) -> &str {
    object
        .master()
        .or_else(|| object.overrides().first())
        .map_or("", |event| event.input().title.as_str())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
    use crate::calendar::event::{Event, EventInput, EventTime};

    fn single(uid: &str, title: &str) -> CalendarObject {
        let mut input = EventInput::new(uid, EventTime::Date(day(2025, 6, 2)));
        input.title = title.to_owned();
        CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()
    }

    #[test]
    fn nom_de_fichier_tire_du_nom_de_l_agenda() {
        assert_eq!(calendar_file_name("Travail"), "Travail.ics");
        assert_eq!(calendar_file_name("Fêtes 2025"), "Fêtes 2025.ics");
        // Ni séparateur ni extension intermédiaire.
        assert_eq!(calendar_file_name("Club/Équipe"), "Club_Équipe.ics");
        assert_eq!(calendar_file_name("v1.2 exe"), "v1_2 exe.ics");
        assert_eq!(calendar_file_name("a:b*c?"), "a_b_c_.ics");
        // Vide ou inutilisable : nom par défaut.
        assert_eq!(calendar_file_name(""), "agenda.ics");
        assert_eq!(calendar_file_name(" .. "), "agenda.ics");
        // Nom réservé de Windows : jamais tel quel.
        assert_ne!(calendar_file_name("CON"), "CON.ics");
        // Borné, extension gardée.
        let long = calendar_file_name(&"é".repeat(400));
        assert!(long.ends_with(".ics"), "{long}");
        assert!(long.len() <= crate::reading::MAX_FILE_NAME_BYTES, "{long}");
    }

    #[test]
    fn export_compte_les_evenements_et_refuse_vide_ou_trop() {
        assert_eq!(check_calendar_export(&[]), Err(CalendarExportError::Empty));
        let objects = vec![single("a@x", "A"), single("b@x", "B")];
        assert_eq!(check_calendar_export(&objects), Ok(2));

        // Une série et son occurrence modifiée comptent pour deux.
        let mut master = EventInput::new("serie@x", paris(wall(day(2025, 6, 2), 10, 0)));
        master.rule = Some(
            crate::calendar::recurrence::RecurrenceRule::new(
                crate::calendar::recurrence::RecurrenceRuleInput::new(
                    crate::calendar::recurrence::Frequency::Daily,
                ),
            )
            .unwrap(),
        );
        let mut moved = EventInput::new("serie@x", paris(wall(day(2025, 6, 3), 11, 0)));
        moved.recurrence_id = Some(paris(wall(day(2025, 6, 3), 10, 0)));
        let series = CalendarObject::new(
            Some(Event::new(master, &ZoneTable).unwrap()),
            vec![Event::new(moved, &ZoneTable).unwrap()],
        )
        .unwrap();
        assert_eq!(event_count(std::slice::from_ref(&series)), 2);

        let many: Vec<CalendarObject> = (0..=MAX_CALENDAR_EXPORT_EVENTS)
            .map(|i| single(&format!("{i}@x"), ""))
            .collect();
        assert_eq!(
            check_calendar_export(&many),
            Err(CalendarExportError::TooLarge)
        );
        assert_eq!(
            check_calendar_export(&many[..MAX_CALENDAR_EXPORT_EVENTS]),
            Ok(MAX_CALENDAR_EXPORT_EVENTS)
        );
    }

    #[test]
    fn fichier_exporte_borne_comme_un_fichier_lu() {
        assert_eq!(check_export_size(MAX_CALENDAR_EXPORT_BYTES), Ok(()));
        assert_eq!(
            check_export_size(MAX_CALENDAR_EXPORT_BYTES + 1),
            Err(CalendarExportError::TooLarge)
        );
    }

    #[test]
    fn expediteur_compte_de_l_agenda_sinon_celui_propose() {
        let mine = AccountId::new(2).unwrap();
        let shown = AccountId::new(5).unwrap();
        let gone = AccountId::new(9).unwrap();
        let accounts = [mine, shown];
        let local = CalendarOwner::ThisComputer;
        assert_eq!(
            event_mail_sender(CalendarOwner::Account(mine), Some(shown), &accounts),
            Some(mine)
        );
        assert_eq!(
            event_mail_sender(CalendarOwner::Account(mine), None, &accounts),
            Some(mine)
        );
        // « Sur cet ordinateur » : le compte affiché, s'il existe ;
        // sinon le premier compte ; aucun sans compte.
        assert_eq!(
            event_mail_sender(local, Some(shown), &accounts),
            Some(shown)
        );
        assert_eq!(event_mail_sender(local, None, &accounts), Some(mine));
        assert_eq!(event_mail_sender(local, Some(gone), &accounts), Some(mine));
        assert_eq!(event_mail_sender(local, Some(shown), &[]), None);
        assert_eq!(event_mail_sender(local, None, &[]), None);
    }

    #[test]
    fn titre_de_l_evenement_envoye() {
        assert_eq!(event_mail_title(&single("a@x", "Réunion")), "Réunion");
        assert_eq!(event_mail_title(&single("a@x", "")), "");
        // Occurrence reçue sans sa série : son titre.
        let mut lone = EventInput::new("seule@x", paris(wall(day(2025, 6, 3), 11, 0)));
        lone.recurrence_id = Some(paris(wall(day(2025, 6, 3), 10, 0)));
        lone.title = "Occurrence".to_owned();
        let lone = CalendarObject::new(None, vec![Event::new(lone, &ZoneTable).unwrap()]).unwrap();
        assert_eq!(event_mail_title(&lone), "Occurrence");
    }
}

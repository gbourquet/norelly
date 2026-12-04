//! Export d'une liste de tâches dans un fichier iCalendar (VTODO), que les
//! autres clients (Thunderbird, Apple Rappels, Nextcloud) savent importer.
//!
//! Mêmes bornes que la lecture : tout fichier exporté se réimporte. Le nom
//! du fichier proposé vient du nom de la liste, par la règle de l'agenda
//! ([`crate::calendar::export::calendar_file_name`]).

use crate::calendar::codec::MAX_ICALENDAR_TASKS;
use crate::calendar::export::{CalendarExportError, calendar_file_name};

use super::list::TaskListName;
use super::task::Task;

/// Tâches au plus dans une liste exportée : celles d'un fichier lu.
pub const MAX_TASK_EXPORT_TASKS: usize = MAX_ICALENDAR_TASKS;

/// Les tâches d'une liste s'exportent-elles ? Au moins une, au plus
/// [`MAX_TASK_EXPORT_TASKS`] ; rend leur nombre.
pub fn check_task_list_export(tasks: &[Task]) -> Result<usize, CalendarExportError> {
    match tasks.len() {
        0 => Err(CalendarExportError::Empty),
        n if n > MAX_TASK_EXPORT_TASKS => Err(CalendarExportError::TooLarge),
        n => Ok(n),
    }
}

/// Nom du fichier proposé pour l'export de la liste `name`.
#[must_use]
pub fn task_list_file_name(name: &TaskListName) -> String {
    calendar_file_name(name.as_str())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::tasks::task::TaskInput;

    fn task(uid: &str) -> Task {
        Task::from_stored(TaskInput::new(uid)).unwrap()
    }

    #[test]
    fn liste_vide_ou_trop_longue_refusee() {
        assert_eq!(check_task_list_export(&[]), Err(CalendarExportError::Empty));
        assert_eq!(check_task_list_export(&[task("a"), task("b")]), Ok(2));
        let many: Vec<Task> = (0..=MAX_TASK_EXPORT_TASKS)
            .map(|i| task(&format!("{i}")))
            .collect();
        assert_eq!(
            check_task_list_export(&many),
            Err(CalendarExportError::TooLarge)
        );
    }

    #[test]
    fn nom_de_fichier_tire_du_nom_de_la_liste() {
        let name = |raw: &str| TaskListName::new(raw).unwrap();
        assert_eq!(task_list_file_name(&name("Mes tâches")), "Mes tâches.ics");
        assert_eq!(
            task_list_file_name(&name("Courses/v2.1")),
            "Courses_v2_1.ics"
        );
    }
}

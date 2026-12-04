//! Saisie d'une tâche par l'utilisateur : création (un titre tapé) et
//! modification (titre, notes, échéance avec ou sans heure).
//!
//! L'interface envoie un brouillon ([`TaskDraft`]). Le domaine en fait une
//! tâche validée, avec l'`UID` reçu en paramètre (le domaine ne tire pas
//! d'aléa) ou celui de la tâche modifiée, dont il garde l'état et les
//! propriétés inconnues.

use super::task::{Task, TaskError, TaskInput, TaskStatus};
use crate::calendar::event::EventTime;
use crate::calendar::mail_link::MailLink;
use crate::ports::TimeZones;

/// Tâche saisie dans l'interface, non validée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDraft {
    pub title: String,
    pub notes: String,
    /// Échéance : un jour (`Date`), ou un jour et une heure, murale d'un
    /// fuseau (`Zoned`) le plus souvent.
    pub due: Option<EventTime>,
    /// Mail d'où la tâche est créée ; lu à la création seulement (une
    /// tâche modifiée garde son lien).
    pub mail: Option<MailLink>,
}

impl TaskDraft {
    /// Brouillon d'un ajout rapide : un titre seul.
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            notes: String::new(),
            due: None,
            mail: None,
        }
    }
}

/// Nouvelle tâche `uid`, à faire, tirée du brouillon : titre sans blanc de
/// début ni de fin, obligatoire ([`TaskError::NoTitle`]) ; notes aux fins
/// de ligne ramenées à `\n` ; lien vers le mail d'où elle est créée.
pub fn new_task(uid: &str, draft: TaskDraft, zones: &impl TimeZones) -> Result<Task, TaskError> {
    let mut input = TaskInput::new(uid);
    input.status = Some(TaskStatus::NeedsAction);
    input.mail_link = draft.mail.clone();
    apply(input, draft, zones)
}

/// `input` avec le titre, les notes et l'échéance du brouillon, validée.
fn apply(
    mut input: TaskInput,
    draft: TaskDraft,
    zones: &impl TimeZones,
) -> Result<Task, TaskError> {
    let title = draft.title.trim();
    if title.is_empty() {
        return Err(TaskError::NoTitle);
    }
    input.title = title.to_owned();
    input.notes = draft.notes.replace("\r\n", "\n").replace('\r', "\n");
    input.due = draft.due;
    Task::new(input, zones)
}

/// La tâche `task` modifiée par le brouillon (mêmes règles que
/// [`new_task`]) : son `UID`, son état, l'instant de sa fin, son lien vers
/// un mail et ses propriétés inconnues restent.
pub fn edited_task(
    task: &Task,
    draft: TaskDraft,
    zones: &impl TimeZones,
) -> Result<Task, TaskError> {
    apply(task.input().clone(), draft, zones)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::OpaqueProperties;
    use crate::calendar::event::tests::ZoneTable;
    use crate::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};

    fn day() -> Date {
        Date::new(2025, 6, 10).unwrap()
    }

    #[test]
    fn creation_d_une_tache_a_faire_au_titre_nettoye() {
        let task = new_task("u1", TaskDraft::new("  Acheter du pain  "), &ZoneTable).unwrap();
        assert_eq!(task.uid(), "u1");
        assert_eq!(task.input().title, "Acheter du pain");
        assert_eq!(task.input().status, Some(TaskStatus::NeedsAction));
        assert!(!task.is_done());
        assert_eq!(
            new_task("u1", TaskDraft::new("   "), &ZoneTable),
            Err(TaskError::NoTitle)
        );
    }

    #[test]
    fn notes_et_echeance_avec_ou_sans_heure() {
        let mut draft = TaskDraft::new("Rapport");
        draft.notes = "a\r\nb\rc".to_owned();
        draft.due = Some(EventTime::Date(day()));
        let task = new_task("u1", draft.clone(), &ZoneTable).unwrap();
        assert_eq!(task.input().notes, "a\nb\nc");
        assert_eq!(task.input().due, Some(EventTime::Date(day())));

        draft.due = Some(EventTime::Zoned {
            local: DateTime::new(day(), Time::new(17, 30, 0).unwrap()),
            zone: TimeZoneId::new("Europe/Paris").unwrap(),
        });
        assert_eq!(
            new_task("u1", draft.clone(), &ZoneTable)
                .unwrap()
                .input()
                .due,
            draft.due
        );
        draft.due = Some(EventTime::Zoned {
            local: DateTime::new(day(), Time::MIDNIGHT),
            zone: TimeZoneId::new("Mars/Olympus").unwrap(),
        });
        assert_eq!(
            new_task("u1", draft, &ZoneTable),
            Err(TaskError::UnknownTimeZone)
        );
    }

    fn link() -> MailLink {
        let account = crate::account::AccountId::new(3).unwrap();
        MailLink::new(account, "abc@example.org").unwrap()
    }

    #[test]
    fn creation_depuis_un_mail_garde_le_lien() {
        let mut draft = TaskDraft::new("Relire");
        draft.mail = Some(link());
        let task = new_task("u1", draft, &ZoneTable).unwrap();
        assert_eq!(task.input().mail_link, Some(link()));
    }

    #[test]
    fn modification_garde_le_lien_de_la_tache() {
        let mut draft = TaskDraft::new("Relire");
        draft.mail = Some(link());
        let task = new_task("u1", draft, &ZoneTable).unwrap();
        // Un brouillon sans lien garde celui de la tâche…
        let edited = edited_task(&task, TaskDraft::new("Relire vite"), &ZoneTable).unwrap();
        assert_eq!(edited.input().mail_link, Some(link()));
        // … et un brouillon avec un autre lien ne le remplace pas.
        let other = MailLink::new(crate::account::AccountId::new(4).unwrap(), "z@x").unwrap();
        let mut draft = TaskDraft::new("Relire");
        draft.mail = Some(other);
        let edited = edited_task(&task, draft, &ZoneTable).unwrap();
        assert_eq!(edited.input().mail_link, Some(link()));
    }

    #[test]
    fn modification_garde_uid_etat_fin_et_proprietes_inconnues() {
        let mut input = TaskInput::new("lu@serveur");
        input.title = "Ancien".to_owned();
        input.status = Some(TaskStatus::Completed);
        input.completed = Some(Instant::from_unix_seconds(100).unwrap());
        input.extra = OpaqueProperties::new("PRIORITY:1\r\n".to_owned()).unwrap();
        let task = Task::from_stored(input.clone()).unwrap();

        let mut draft = TaskDraft::new(" Nouveau ");
        draft.notes = "Notes".to_owned();
        let edited = edited_task(&task, draft, &ZoneTable).unwrap();
        assert_eq!(edited.uid(), "lu@serveur");
        assert_eq!(edited.input().title, "Nouveau");
        assert_eq!(edited.input().notes, "Notes");
        assert_eq!(edited.input().status, input.status);
        assert_eq!(edited.input().completed, input.completed);
        assert_eq!(edited.input().extra, input.extra);
        assert_eq!(
            edited_task(&task, TaskDraft::new(""), &ZoneTable),
            Err(TaskError::NoTitle)
        );
    }
}

//! Saisie d'une tâche par l'utilisateur : création (un titre tapé) et
//! modification (titre, notes, échéance avec ou sans heure, répétition).
//!
//! L'interface envoie un brouillon ([`TaskDraft`]). Le domaine en fait une
//! tâche validée, avec l'`UID` reçu en paramètre (le domaine ne tire pas
//! d'aléa) ou celui de la tâche modifiée, dont il garde l'état et les
//! propriétés inconnues.

use super::import::next_sequence;
use super::task::{Task, TaskError, TaskInput, TaskStatus};
use crate::calendar::edit::EventEditError;
use crate::calendar::event::{EventError, EventTime};
use crate::calendar::mail_link::MailLink;
use crate::calendar::recurrence::RecurrenceRule;
use crate::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use crate::calendar::repeat::{Repeat, RepeatView, retimed_rule, rule_repeat_view};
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
    /// Répétition, appliquée à l'échéance : `Keep` garde celle de la tâche
    /// modifiée (règle personnalisée reçue d'ailleurs).
    pub repeat: Repeat,
    /// Rappels : un décalage se rapporte à l'échéance, quel que soit
    /// l'ancrage reçu ; ou un instant fixé. `None` garde ceux de la tâche
    /// modifiée (aucun pour une nouvelle tâche) : saisie qui ne les
    /// propose pas.
    pub reminders: Option<Vec<Reminder>>,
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
            repeat: Repeat::Never,
            reminders: None,
        }
    }
}

/// Nouvelle tâche `uid`, à faire, tirée du brouillon : titre sans blanc de
/// début ni de fin, obligatoire ([`TaskError::NoTitle`]) ; notes aux fins
/// de ligne ramenées à `\n` ; lien vers le mail d'où elle est créée ;
/// décalages des rappels rapportés à l'échéance.
pub fn new_task(uid: &str, draft: TaskDraft, zones: &impl TimeZones) -> Result<Task, TaskError> {
    let mut input = TaskInput::new(uid);
    input.status = Some(TaskStatus::NeedsAction);
    input.mail_link = draft.mail.clone();
    apply(input, draft, zones)
}

/// `input` avec le titre, les notes, l'échéance, la répétition et, s'ils
/// sont saisis, les rappels du brouillon, validée.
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
    input.rule = repeat_rule(&input, draft.due.as_ref(), draft.repeat, zones)?;
    input.due = draft.due;
    if let Some(reminders) = draft.reminders {
        input.reminders = reminders.into_iter().map(on_due).collect();
    }
    Task::new(input, zones)
}

/// Règle de la tâche `current` (avant modification) dont l'échéance
/// devient `due`, selon la répétition saisie :
/// - `Never` : plus de règle (la répétition s'arrête) ;
/// - `Simple` : la règle du choix simple
///   ([`crate::calendar::repeat::SimpleRepeat::rule`]), qui exige une
///   échéance (`RuleWithoutDue`) ; refusée : `InvalidRepeat` ;
/// - `Keep`, ou le choix simple que la tâche présente déjà
///   ([`super::repeat::task_repeat_view`]) : la règle de la tâche, jamais réécrite sans
///   que l'utilisateur la change, sa fin (`UNTIL`) réécrite au même
///   dernier jour si l'échéance change de forme.
fn repeat_rule(
    current: &TaskInput,
    due: Option<&EventTime>,
    repeat: Repeat,
    zones: &impl TimeZones,
) -> Result<Option<RecurrenceRule>, TaskError> {
    let rejected = |error: EventEditError| match error {
        EventEditError::Event(EventError::UnknownTimeZone) => TaskError::UnknownTimeZone,
        _ => TaskError::InvalidRepeat,
    };
    let shown = current
        .due
        .as_ref()
        .map(|old| rule_repeat_view(current.rule.as_ref(), false, old, zones));
    match repeat {
        Repeat::Never => Ok(None),
        Repeat::Simple(simple) if shown != Some(RepeatView::Simple(simple.clone())) => {
            let due = due.ok_or(TaskError::RuleWithoutDue)?;
            simple.rule(due, zones).map(Some).map_err(rejected)
        }
        Repeat::Simple(_) | Repeat::Keep => match (current.rule.clone(), &current.due, due) {
            (Some(rule), Some(old), Some(new)) => retimed_rule(rule, old, new, zones)
                .map(Some)
                .map_err(rejected),
            (Some(_), _, None) => Err(TaskError::RuleWithoutDue),
            _ => Ok(None),
        },
    }
}

/// Rappel `reminder` d'une tâche : un décalage se rapporte à son échéance
/// (`RELATED=END`), un instant fixé reste tel quel.
fn on_due(reminder: Reminder) -> Reminder {
    match reminder.trigger() {
        ReminderTrigger::Relative { offset_seconds, .. } => {
            Reminder::new(ReminderTrigger::Relative {
                anchor: ReminderAnchor::End,
                offset_seconds,
            })
            // Même décalage, déjà accepté.
            .unwrap_or(reminder)
        }
        ReminderTrigger::Absolute(_) => reminder,
    }
}

/// La tâche `task` modifiée par le brouillon (mêmes règles que
/// [`new_task`]) : son `UID`, son état, l'instant de sa fin, son lien vers
/// un mail et ses propriétés inconnues restent ; sa `SEQUENCE` augmente
/// ([`next_sequence`]).
pub fn edited_task(
    task: &Task,
    draft: TaskDraft,
    zones: &impl TimeZones,
) -> Result<Task, TaskError> {
    let mut input = task.input().clone();
    input.extra = next_sequence(&input.extra);
    apply(input, draft, zones)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::OpaqueProperties;
    use crate::calendar::event::tests::ZoneTable;
    use crate::calendar::recurrence::{Frequency, RecurrenceEnd, RecurrenceRuleInput, WeekdayNum};
    use crate::calendar::repeat::{RepeatEnd, RepeatFrequency, SimpleRepeat};
    use crate::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};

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
    fn rappels_ramenes_a_l_echeance() {
        let mut draft = TaskDraft::new("Rapport");
        draft.due = Some(EventTime::Date(day()));
        let at = Reminder::new(ReminderTrigger::Absolute(
            Instant::from_unix_seconds(9).unwrap(),
        ))
        .unwrap();
        draft.reminders = Some(vec![Reminder::before_start(15).unwrap(), at]);
        let task = new_task("u1", draft, &ZoneTable).unwrap();
        assert_eq!(
            task.input().reminders,
            vec![
                Reminder::new(ReminderTrigger::Relative {
                    anchor: ReminderAnchor::End,
                    offset_seconds: -900,
                })
                .unwrap(),
                at,
            ]
        );
    }

    #[test]
    fn rappels_gardes_quand_la_saisie_ne_les_propose_pas() {
        let mut draft = TaskDraft::new("Rapport");
        draft.due = Some(EventTime::Date(day()));
        draft.reminders = Some(vec![Reminder::before_start(15).unwrap()]);
        let task = new_task("u1", draft.clone(), &ZoneTable).unwrap();

        draft.title = "Rapport final".to_owned();
        draft.reminders = None;
        let kept = edited_task(&task, draft.clone(), &ZoneTable).unwrap();
        assert_eq!(kept.input().reminders, task.input().reminders);
        assert_eq!(kept.input().title, "Rapport final");

        draft.reminders = Some(Vec::new());
        let removed = edited_task(&task, draft, &ZoneTable).unwrap();
        assert_eq!(removed.input().reminders, vec![]);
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
        // Propriétés inconnues gardées, version suivante en dernier.
        assert_eq!(
            edited.input().extra.as_str(),
            format!("{}SEQUENCE:1\r\n", input.extra.as_str())
        );
        assert_eq!(
            edited_task(&task, TaskDraft::new(""), &ZoneTable),
            Err(TaskError::NoTitle)
        );
    }

    fn paris_at(date: Date, hour: u8) -> EventTime {
        EventTime::Zoned {
            local: DateTime::new(date, Time::new(hour, 0, 0).unwrap()),
            zone: TimeZoneId::new("Europe/Paris").unwrap(),
        }
    }

    fn weekly(end: RepeatEnd) -> Repeat {
        Repeat::Simple(SimpleRepeat {
            frequency: RepeatFrequency::Weekly,
            interval: 1,
            weekdays: vec![Weekday::Tuesday, Weekday::Friday],
            end,
        })
    }

    #[test]
    fn repetition_saisie_appliquee_a_l_echeance() {
        // Mardi 10 juin 2025.
        let mut draft = TaskDraft::new("Sortir les poubelles");
        draft.due = Some(EventTime::Date(day()));
        draft.repeat = weekly(RepeatEnd::OnDate(Date::new(2025, 12, 31).unwrap()));
        let task = new_task("u1", draft.clone(), &ZoneTable).unwrap();
        let rule = task.input().rule.clone().unwrap();
        assert_eq!(rule.frequency(), Frequency::Weekly);
        assert_eq!(
            rule.parts().by_day,
            vec![
                WeekdayNum::every(Weekday::Tuesday),
                WeekdayNum::every(Weekday::Friday)
            ]
        );
        assert_eq!(
            rule.end(),
            &RecurrenceEnd::Until(EventTime::Date(Date::new(2025, 12, 31).unwrap()))
        );

        // Sans échéance : refusée.
        draft.due = None;
        assert_eq!(
            new_task("u1", draft.clone(), &ZoneTable),
            Err(TaskError::RuleWithoutDue)
        );
        // Répétition impossible (fin avant l'échéance) : refusée.
        draft.due = Some(EventTime::Date(day()));
        draft.repeat = weekly(RepeatEnd::OnDate(Date::new(2025, 1, 1).unwrap()));
        assert_eq!(
            new_task("u1", draft.clone(), &ZoneTable),
            Err(TaskError::InvalidRepeat)
        );
        // « Garder » pour une nouvelle tâche : ne se répète pas.
        draft.repeat = Repeat::Keep;
        assert_eq!(
            new_task("u1", draft, &ZoneTable).unwrap().input().rule,
            None
        );
    }

    #[test]
    fn modification_garde_arrete_ou_change_la_repetition() {
        let mut draft = TaskDraft::new("Payer le loyer");
        draft.due = Some(EventTime::Date(day()));
        draft.repeat = weekly(RepeatEnd::OnDate(Date::new(2025, 12, 31).unwrap()));
        let task = new_task("u1", draft.clone(), &ZoneTable).unwrap();

        // Garder : la règle reste ; l'échéance prend une heure, la fin
        // (UNTIL) suit sa forme, au même dernier jour.
        let mut keep = draft.clone();
        keep.repeat = Repeat::Keep;
        keep.due = Some(paris_at(day(), 9));
        let kept = edited_task(&task, keep.clone(), &ZoneTable).unwrap();
        let rule = kept.input().rule.clone().unwrap();
        assert_eq!(rule.parts().by_day.len(), 2);
        assert_eq!(
            rule.end(),
            &RecurrenceEnd::Until(EventTime::Utc(DateTime::new(
                Date::new(2025, 12, 31).unwrap(),
                Time::new(22, 59, 59).unwrap()
            )))
        );
        // Garder sans échéance : refusé.
        keep.due = None;
        assert_eq!(
            edited_task(&task, keep, &ZoneTable),
            Err(TaskError::RuleWithoutDue)
        );

        // Le choix simple présenté, renvoyé tel quel : la règle reçue
        // n'est pas réécrite (ici, son BYDAY du seul jour de l'échéance).
        let mut received = task.input().clone();
        received.rule = Some(
            RecurrenceRule::new(RecurrenceRuleInput {
                by_day: vec![WeekdayNum::every(Weekday::Tuesday)],
                ..RecurrenceRuleInput::new(Frequency::Weekly)
            })
            .unwrap(),
        );
        let received = Task::new(received, &ZoneTable).unwrap();
        let mut same = TaskDraft::new("Payer le loyer");
        same.due = Some(EventTime::Date(day()));
        same.repeat = Repeat::Simple(SimpleRepeat::new(RepeatFrequency::Weekly));
        assert_eq!(
            edited_task(&received, same, &ZoneTable)
                .unwrap()
                .input()
                .rule,
            received.input().rule
        );

        // Arrêter la répétition : plus de règle, l'échéance reste.
        let mut stop = draft;
        stop.repeat = Repeat::Never;
        let stopped = edited_task(&task, stop, &ZoneTable).unwrap();
        assert_eq!(stopped.input().rule, None);
        assert_eq!(stopped.input().due, Some(EventTime::Date(day())));
    }
}

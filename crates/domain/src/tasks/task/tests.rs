use super::*;
use crate::calendar::event::tests::ZoneTable;
use crate::calendar::recurrence::{Frequency, RecurrenceEnd, RecurrenceRuleInput};
use crate::calendar::reminder::{
    MAX_REMINDERS_PER_EVENT, Reminder, ReminderAnchor, ReminderTrigger,
};
use crate::calendar::time::{Date, DateTime, Time, TimeZoneId};
use crate::tasks::priority::{PriorityLevel, TaskPercent, TaskPriority};

fn day(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap()
}

fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(seconds).unwrap()
}

fn zoned(zone: &str) -> EventTime {
    EventTime::Zoned {
        local: DateTime::new(day(2025, 6, 10), Time::new(9, 0, 0).unwrap()),
        zone: TimeZoneId::new(zone).unwrap(),
    }
}

fn input(title: &str) -> TaskInput {
    let mut input = TaskInput::new("t1@norelly");
    input.title = title.to_owned();
    input
}

#[test]
fn tache_valide_avec_echeance_de_toutes_formes() {
    for due in [
        None,
        Some(EventTime::Date(day(2025, 6, 10))),
        Some(EventTime::Floating(DateTime::new(
            day(2025, 6, 10),
            Time::MIDNIGHT,
        ))),
        Some(EventTime::Utc(DateTime::new(
            day(2025, 6, 10),
            Time::MIDNIGHT,
        ))),
        Some(zoned("Europe/Paris")),
    ] {
        let mut task = input("Acheter du pain");
        task.due = due.clone();
        task.notes = "Ligne 1\n\tLigne 2".to_owned();
        let task = Task::new(task, &ZoneTable).unwrap();
        assert_eq!(task.input().due, due);
        assert_eq!(task.uid(), "t1@norelly");
    }
}

#[test]
fn fuseau_inconnu_refuse_a_la_saisie_pas_a_la_relecture() {
    let mut task = input("Appeler");
    task.due = Some(zoned("Mars/Olympus"));
    assert_eq!(
        Task::new(task.clone(), &ZoneTable),
        Err(TaskError::UnknownTimeZone)
    );
    assert!(Task::from_stored(task).is_ok());
}

#[test]
fn uid_et_textes_hostiles_refuses() {
    assert_eq!(
        Task::new(TaskInput::new("  "), &ZoneTable),
        Err(TaskError::NoUid)
    );
    assert_eq!(
        Task::new(TaskInput::new("a\u{0}b"), &ZoneTable),
        Err(TaskError::InvalidCharacter(TaskField::Uid))
    );
    assert_eq!(
        Task::new(TaskInput::new("u".repeat(1001)), &ZoneTable),
        Err(TaskError::TooLong(TaskField::Uid))
    );
    assert_eq!(
        Task::from_stored(input("Titre\nsur deux lignes")),
        Err(TaskError::InvalidCharacter(TaskField::Title))
    );
    assert_eq!(
        Task::from_stored(input("Titre \u{202E}inversé")),
        Err(TaskError::InvalidCharacter(TaskField::Title))
    );
    assert_eq!(
        Task::from_stored(input(&"é".repeat(MAX_TASK_TITLE_CHARS + 1))),
        Err(TaskError::TooLong(TaskField::Title))
    );
    assert!(Task::from_stored(input(&"é".repeat(MAX_TASK_TITLE_CHARS))).is_ok());
    let mut notes = input("Titre");
    notes.notes = "a\u{7}b".to_owned();
    assert_eq!(
        Task::from_stored(notes.clone()),
        Err(TaskError::InvalidCharacter(TaskField::Notes))
    );
    notes.notes = "n".repeat(MAX_TASK_NOTES_CHARS + 1);
    assert_eq!(
        Task::from_stored(notes),
        Err(TaskError::TooLong(TaskField::Notes))
    );
    // Titre vide : accepté pour une tâche lue d'un fichier.
    assert!(Task::from_stored(input("")).is_ok());
}

#[test]
fn faite_selon_l_etat_ou_la_date_de_fin() {
    let task = |status, completed| {
        let mut input = input("Ranger");
        input.status = status;
        input.completed = completed;
        Task::from_stored(input).unwrap()
    };
    assert!(!task(None, None).is_done());
    assert!(!task(Some(TaskStatus::NeedsAction), None).is_done());
    assert!(!task(Some(TaskStatus::InProcess), None).is_done());
    assert!(!task(Some(TaskStatus::Cancelled), None).is_done());
    assert!(task(Some(TaskStatus::Completed), None).is_done());
    // Fin datée sans état : faite ; état contraire : il l'emporte.
    assert!(task(None, Some(at(10))).is_done());
    assert!(!task(Some(TaskStatus::NeedsAction), Some(at(10))).is_done());
}

#[test]
fn cocher_puis_decocher() {
    let mut open = input("Ranger");
    open.extra = OpaqueProperties::new("PRIORITY:1\r\n".to_owned()).unwrap();
    let open = Task::from_stored(open).unwrap();

    let done = open.completed_at(at(1000));
    assert!(done.is_done());
    assert_eq!(done.input().status, Some(TaskStatus::Completed));
    assert_eq!(done.input().completed, Some(at(1000)));
    // Le titre et les propriétés inconnues restent ; la version augmente.
    assert_eq!(done.input().title, "Ranger");
    assert_eq!(done.input().extra.as_str(), "PRIORITY:1\r\nSEQUENCE:1\r\n");

    // Recocher une tâche faite garde l'instant de sa fin.
    assert_eq!(
        done.completed_at(at(2000)).input().completed,
        Some(at(1000))
    );

    let reopened = done.reopened();
    assert!(!reopened.is_done());
    assert_eq!(reopened.input().status, Some(TaskStatus::NeedsAction));
    assert_eq!(reopened.input().completed, None);
    assert_eq!(
        reopened.input().extra.as_str(),
        "PRIORITY:1\r\nSEQUENCE:2\r\n"
    );
}

#[test]
fn cocher_une_tache_faite_sans_date_la_date() {
    let mut input = input("Ranger");
    input.status = Some(TaskStatus::Completed);
    let task = Task::from_stored(input).unwrap();
    assert_eq!(task.completed_at(at(5)).input().completed, Some(at(5)));
}

#[test]
fn parent_valide_par_les_regles_d_un_uid() {
    let mut child = input("Étape");
    child.parent = Some("parent@norelly".to_owned());
    assert_eq!(
        Task::from_stored(child.clone()).unwrap().parent(),
        Some("parent@norelly")
    );

    child.parent = Some("a\u{202E}b".to_owned());
    assert_eq!(
        Task::from_stored(child.clone()),
        Err(TaskError::InvalidCharacter(TaskField::Parent))
    );
    child.parent = Some("x".repeat(10_000));
    assert_eq!(
        Task::from_stored(child.clone()),
        Err(TaskError::TooLong(TaskField::Parent))
    );
    child.parent = Some("  ".to_owned());
    assert_eq!(
        Task::from_stored(child),
        Err(TaskError::InvalidCharacter(TaskField::Parent))
    );
}

#[test]
fn une_tache_n_est_pas_son_propre_parent() {
    let mut own = input("Boucle");
    own.parent = Some(own.uid.clone());
    assert_eq!(Task::from_stored(own), Err(TaskError::OwnParent));
}

#[test]
fn parent_recu_neutralise_s_il_est_illisible_ou_soi_meme() {
    assert_eq!(
        received_parent("t1", " p@x "),
        Some("p@x".to_owned()),
        "blancs retirés"
    );
    assert_eq!(received_parent("t1", "t1"), None, "soi-même");
    assert_eq!(received_parent("t1", " t1 "), None, "soi-même, blancs");
    assert_eq!(received_parent("t1", ""), None);
    assert_eq!(received_parent("t1", "a\u{0}b"), None);
    assert_eq!(received_parent("t1", &"x".repeat(10_000)), None);
}

#[test]
fn partage_sans_lien_vers_le_mail() {
    use crate::account::AccountId;
    let mut task = input("Relire");
    task.mail_link = Some(MailLink::new(AccountId::new(3).unwrap(), "abc@x").unwrap());
    let task = Task::new(task, &ZoneTable).unwrap();
    let shared = task.without_mail_link();
    assert_eq!(shared.input().mail_link, None);
    assert_eq!(shared.input().title, "Relire");
    assert_eq!(shared.uid(), task.uid());
}

fn priority(raw: u8) -> Option<TaskPriority> {
    TaskPriority::new(raw)
}

#[test]
fn priorite_reglee_par_niveau_valeur_recue_gardee() {
    let mut received = input("Ranger");
    received.priority = priority(2);
    let task = Task::from_stored(received).unwrap();
    assert_eq!(task.priority_level(), Some(PriorityLevel::High));
    // Même niveau : la valeur reçue reste.
    assert_eq!(
        task.with_priority(Some(PriorityLevel::High))
            .input()
            .priority,
        priority(2)
    );
    let low = task.with_priority(Some(PriorityLevel::Low));
    assert_eq!(low.input().priority, priority(9));
    assert_eq!(low.priority_level(), Some(PriorityLevel::Low));
    assert_eq!(low.input().title, "Ranger");
    assert_eq!(task.with_priority(None).input().priority, None);
    assert_eq!(task.with_priority(None).priority_level(), None);
}

#[test]
fn marquer_en_cours_puis_a_faire() {
    let mut done = input("Ranger");
    done.status = Some(TaskStatus::Completed);
    done.completed = Some(at(10));
    done.percent = TaskPercent::new(40);
    let done = Task::from_stored(done).unwrap();

    let started = done.in_process(true);
    assert!(started.is_in_process());
    assert!(!started.is_done());
    assert_eq!(started.input().status, Some(TaskStatus::InProcess));
    assert_eq!(started.input().completed, None);
    assert_eq!(started.input().percent, TaskPercent::new(40));

    let stopped = started.in_process(false);
    assert!(!stopped.is_in_process());
    assert_eq!(stopped.input().status, Some(TaskStatus::NeedsAction));

    // Retirer « en cours » d'une tâche qui ne l'est pas : sans effet.
    assert_eq!(done.in_process(false), done);
    // Cocher une tâche en cours la rend faite.
    assert!(started.completed_at(at(20)).is_done());
}

fn rule(edit: impl FnOnce(&mut RecurrenceRuleInput)) -> RecurrenceRule {
    let mut input = RecurrenceRuleInput::new(Frequency::Daily);
    edit(&mut input);
    RecurrenceRule::new(input).unwrap()
}

#[test]
fn tache_repetee_valide_selon_la_forme_de_son_echeance() {
    let date = EventTime::Date(day(2025, 6, 10));
    let floating = EventTime::Floating(DateTime::new(day(2025, 6, 10), Time::MIDNIGHT));
    let end_of_day = DateTime::new(day(2025, 7, 1), Time::new(23, 59, 59).unwrap());
    for (due, until) in [
        (date.clone(), EventTime::Date(day(2025, 7, 1))),
        (floating.clone(), EventTime::Floating(end_of_day)),
        (zoned("Europe/Paris"), EventTime::Utc(end_of_day)),
    ] {
        let mut task = input("Arroser");
        task.due = Some(due);
        task.rule = Some(rule(|r| r.end = RecurrenceEnd::Until(until.clone())));
        assert!(Task::new(task, &ZoneTable).is_ok());
    }

    // Sans échéance, la règle n'a rien à quoi s'appliquer.
    let mut task = input("Arroser");
    task.rule = Some(rule(|_| {}));
    assert_eq!(
        Task::new(task.clone(), &ZoneTable),
        Err(TaskError::RuleWithoutDue)
    );
    assert_eq!(Task::from_stored(task), Err(TaskError::RuleWithoutDue));

    // Échéance d'un jour entier : pas d'heure fixée par la règle.
    let mut task = input("Arroser");
    task.due = Some(date.clone());
    task.rule = Some(rule(|r| r.by_hour = vec![9]));
    assert_eq!(Task::new(task, &ZoneTable), Err(TaskError::RuleNotAllDay));

    // UNTIL de la forme de l'échéance.
    let mut task = input("Arroser");
    task.due = Some(date);
    task.rule = Some(rule(|r| r.end = RecurrenceEnd::Until(floating.clone())));
    assert_eq!(
        Task::new(task, &ZoneTable),
        Err(TaskError::UntilKindMismatch)
    );
    let mut task = input("Arroser");
    task.due = Some(zoned("Europe/Paris"));
    task.rule = Some(rule(|r| r.end = RecurrenceEnd::Until(floating)));
    assert_eq!(
        Task::new(task, &ZoneTable),
        Err(TaskError::UntilKindMismatch)
    );
}

fn on_due(offset_seconds: i64) -> Reminder {
    Reminder::new(ReminderTrigger::Relative {
        anchor: ReminderAnchor::End,
        offset_seconds,
    })
    .unwrap()
}

#[test]
fn rappels_rapportes_a_l_echeance_ou_a_un_instant() {
    let mut task = input("Rapport");
    task.due = Some(EventTime::Date(day(2025, 6, 10)));
    task.reminders = vec![
        on_due(-900),
        Reminder::new(ReminderTrigger::Absolute(at(1000))).unwrap(),
    ];
    assert_eq!(
        Task::new(task.clone(), &ZoneTable)
            .unwrap()
            .input()
            .reminders,
        task.reminders
    );
    // Un décalage rapporté au début (DTSTART, hors du modèle) est refusé :
    // le traducteur le garde parmi les propriétés inconnues.
    task.reminders = vec![Reminder::before_start(10).unwrap()];
    assert_eq!(Task::from_stored(task.clone()), Err(TaskError::Reminder));
    task.reminders = vec![on_due(-60); MAX_REMINDERS_PER_EVENT + 1];
    assert_eq!(Task::from_stored(task.clone()), Err(TaskError::Reminder));
    task.reminders.truncate(MAX_REMINDERS_PER_EVENT);
    assert!(Task::from_stored(task).is_ok());
}

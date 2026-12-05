//! Tâches (VTODO) hostiles ou hors du modèle lues par `calcard-next` :
//! ce que le modèle ne lit pas reste opaque, ce qui n'a pas sa place dans
//! une tâche est écarté, le nombre de tâches est borné.
#![allow(clippy::unwrap_used)]

use norelly_calendar::{ICalendarCodec, JiffTimeZones};
use norelly_domain::calendar::codec::MAX_ICALENDAR_TASKS;
use norelly_domain::calendar::event::{EventTime, OpaqueProperties};
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput,
};
use norelly_domain::calendar::time::{Date, Instant};
use norelly_domain::ports::CalendarCodec;
use norelly_domain::tasks::priority::{PriorityLevel, TaskPercent, TaskPriority};
use norelly_domain::tasks::task::{Task, TaskInput, TaskStatus};

fn calendar(body: &str) -> Vec<u8> {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//T//T//FR\r\n{body}END:VCALENDAR\r\n")
        .into_bytes()
}

#[test]
fn valeurs_hors_du_modele_gardees_opaques() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Premier\r\nSUMMARY:Second\r\n\
             STATUS:X-BLOQUEE\r\nCOMPLETED;TZID=Europe/Paris:20250601T100000\r\n\
             RRULE:FREQ=WEEKLY\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let [task] = decoded.tasks.tasks.as_slice() else {
        panic!("une tâche : {decoded:?}");
    };
    let input = task.input();
    assert_eq!(input.title, "Premier", "seul le premier titre compte");
    assert_eq!(input.status, None);
    assert_eq!(input.completed, None);
    let extra = input.extra.as_str();
    assert!(extra.contains("STATUS:X-BLOQUEE"), "{extra}");
    assert!(extra.contains("COMPLETED"), "{extra}");
    assert!(extra.contains("RRULE:FREQ=WEEKLY"), "{extra}");
    assert!(!extra.contains("Second"), "{extra}");

    // Réécrite, la tâche garde ces valeurs sans doubler l'état.
    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(task, Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(written.matches("STATUS").count(), 1, "{written}");
    assert!(written.contains("RRULE:FREQ=WEEKLY"), "{written}");
}

#[test]
fn composant_imbrique_hors_de_place_ecarte() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Tâche\r\n\
             BEGIN:VEVENT\r\nUID:cache@t\r\nDTSTART:20250601T100000Z\r\nEND:VEVENT\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\n\
             BEGIN:VTODO\r\nUID:cachee@t\r\nEND:VTODO\r\nEND:VALARM\r\n\
             END:VTODO\r\n",
        ))
        .unwrap();
    assert_eq!(decoded.objects, vec![], "aucun événement caché lu");
    let [task] = decoded.tasks.tasks.as_slice() else {
        panic!("une tâche : {decoded:?}");
    };
    let extra = task.input().extra.as_str();
    assert!(extra.contains("BEGIN:VALARM"), "{extra}");
    assert!(!extra.contains("VEVENT"), "{extra}");
    assert!(!extra.contains("cachee"), "{extra}");
}

#[test]
fn etats_et_textes_nettoyes() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Titre\\nsur deux lignes\u{202E}\r\n\
             STATUS:in-process\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:b@t\r\nSTATUS:CANCELLED\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:c@t\r\nDUE:pas une date\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let tasks = &decoded.tasks.tasks;
    assert_eq!(tasks.len(), 2, "{decoded:?}");
    assert_eq!(tasks[0].input().title, "Titre sur deux lignes");
    assert_eq!(tasks[0].input().status, Some(TaskStatus::InProcess));
    assert_eq!(tasks[1].input().status, Some(TaskStatus::Cancelled));
    assert_eq!(decoded.tasks.skipped, 1, "échéance illisible écartée");
}

#[test]
fn lien_vers_le_mail_jamais_ecrit_ni_lu() {
    use norelly_domain::account::AccountId;
    use norelly_domain::calendar::mail_link::MailLink;
    use norelly_domain::tasks::task::{Task, TaskInput};

    // Écrit : le lien reste sur le poste.
    let mut input = TaskInput::new("a@t");
    input.title = "Relire".to_owned();
    input.mail_link =
        Some(MailLink::new(AccountId::new(3).unwrap(), "secret.42@example.org").unwrap());
    let task = Task::new(input, &norelly_calendar::JiffTimeZones).unwrap();
    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(&task, Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert!(!written.contains("secret.42"), "{written}");
    let listed = String::from_utf8(
        ICalendarCodec
            .encode_task_list(
                &norelly_domain::tasks::list::TaskListName::new("Liste").unwrap(),
                &[task],
                Instant::from_unix_seconds(0).unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!listed.contains("secret.42"), "{listed}");

    // Lu : une propriété de lien venue d'un fichier est écartée, sans être
    // gardée parmi les propriétés inconnues.
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:b@t\r\nSUMMARY:Piège\r\n\
             X-NORELLY-MAIL:3;abc@example.org\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let [read] = decoded.tasks.tasks.as_slice() else {
        panic!("une tâche : {decoded:?}");
    };
    assert_eq!(read.input().mail_link, None);
    let extra = read.input().extra.as_str();
    assert!(!extra.contains("X-NORELLY-MAIL"), "{extra}");
}

#[test]
fn priorite_et_avancement_lus_valeur_recue_gardee() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nPRIORITY:2\r\nPERCENT-COMPLETE:40\r\n\
             STATUS:IN-PROCESS\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:b@t\r\nPRIORITY:0\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:c@t\r\nPRIORITY:15\r\nPERCENT-COMPLETE:250\r\n\
             END:VTODO\r\n",
        ))
        .unwrap();
    let [a, b, c] = decoded.tasks.tasks.as_slice() else {
        panic!("trois tâches : {decoded:?}");
    };
    assert_eq!(a.input().priority, TaskPriority::new(2));
    assert_eq!(a.priority_level(), Some(PriorityLevel::High));
    assert_eq!(a.input().percent, TaskPercent::new(40));
    assert!(a.is_in_process());
    assert_eq!(a.input().extra.as_str(), "", "rien d'opaque");
    assert_eq!(b.input().priority, TaskPriority::new(0));
    assert_eq!(b.priority_level(), None);

    // Hors bornes : gardées opaques, réécrites telles quelles.
    assert_eq!(c.input().priority, None);
    assert_eq!(c.input().percent, None);
    let extra = c.input().extra.as_str();
    assert!(extra.contains("PRIORITY:15"), "{extra}");
    assert!(extra.contains("PERCENT-COMPLETE:250"), "{extra}");

    let stamp = Instant::from_unix_seconds(0).unwrap();
    let rewrite =
        |task: &Task| String::from_utf8(ICalendarCodec.encode_task(task, stamp).unwrap()).unwrap();
    let written = rewrite(a);
    assert!(written.contains("PRIORITY:2\r\n"), "{written}");
    assert!(written.contains("PERCENT-COMPLETE:40\r\n"), "{written}");
    assert!(rewrite(b).contains("PRIORITY:0\r\n"));
    // Un niveau choisi remplace la valeur hors bornes, sans la doubler.
    let changed = rewrite(&c.with_priority(Some(PriorityLevel::Low)));
    assert_eq!(changed.matches("PRIORITY").count(), 1, "{changed}");
    assert!(changed.contains("PRIORITY:9\r\n"), "{changed}");
    assert!(changed.contains("PERCENT-COMPLETE:250"), "{changed}");
}

#[test]
fn nombre_de_taches_borne() {
    let body: String = (0..=MAX_ICALENDAR_TASKS)
        .map(|i| format!("BEGIN:VTODO\r\nUID:{i}@t\r\nEND:VTODO\r\n"))
        .collect();
    let decoded = ICalendarCodec.decode(&calendar(&body)).unwrap();
    assert_eq!(decoded.tasks.tasks.len(), MAX_ICALENDAR_TASKS);
    assert_eq!(decoded.tasks.skipped, 1);
}

/// Tâches écrites par Thunderbird, Apple Rappels et Nextcloud Tâches :
/// le modèle lit ce qu'il connaît, la version (`SEQUENCE`, `DTSTAMP`) et
/// les propriétés propres à chaque client restent gardées pour l'import.
#[test]
fn taches_d_autres_clients_importables() {
    use norelly_domain::calendar::event::EventTime;
    use norelly_domain::tasks::import::task_revision;

    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nCREATED:20250601T080000Z\r\nLAST-MODIFIED:20250601T090000Z\r\n\
             DTSTAMP:20250601T090000Z\r\nUID:2b0f6c1e-tb@mozilla\r\n\
             SUMMARY:Appeler le plombier\r\nSTATUS:NEEDS-ACTION\r\nPRIORITY:5\r\n\
             DUE;TZID=Europe/Paris:20250605T180000\r\nPERCENT-COMPLETE:0\r\n\
             X-MOZ-GENERATION:2\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:A1B2-apple\r\nDTSTAMP:20250604T100000Z\r\n\
             SUMMARY:Acheter du lait\r\nDUE;VALUE=DATE:20250606\r\nSTATUS:COMPLETED\r\n\
             COMPLETED:20250604T100000Z\r\nX-APPLE-SORT-ORDER:12\r\nSEQUENCE:3\r\n\
             END:VTODO\r\n\
             BEGIN:VTODO\r\nUID:nc-123\r\nCREATED:20250601T080000Z\r\n\
             DTSTAMP:20250602T080000Z\r\nSUMMARY:Préparer la réunion\r\n\
             DESCRIPTION:Ordre du jour\\nBudget\r\nSTATUS:IN-PROCESS\r\n\
             PERCENT-COMPLETE:40\r\nCATEGORIES:Travail\r\nX-OC-HIDESUBTASKS:0\r\n\
             END:VTODO\r\n",
        ))
        .unwrap();
    let [thunderbird, apple, nextcloud] = decoded.tasks.tasks.as_slice() else {
        panic!("trois tâches : {decoded:?}");
    };
    assert_eq!(thunderbird.input().title, "Appeler le plombier");
    assert!(matches!(
        thunderbird.input().due,
        Some(EventTime::Zoned { .. })
    ));
    let extra = thunderbird.input().extra.as_str();
    assert!(extra.contains("X-MOZ-GENERATION:2"), "{extra}");
    assert!(apple.is_done());
    assert!(matches!(apple.input().due, Some(EventTime::Date(_))));
    assert_eq!(task_revision(apple).sequence, 3);
    assert!(task_revision(apple).stamp.is_some());
    assert!(
        apple
            .input()
            .extra
            .as_str()
            .contains("X-APPLE-SORT-ORDER:12")
    );
    assert_eq!(nextcloud.input().notes, "Ordre du jour\nBudget");
    assert_eq!(nextcloud.input().status, Some(TaskStatus::InProcess));
    let extra = nextcloud.input().extra.as_str();
    assert!(extra.contains("CATEGORIES:Travail"), "{extra}");
}

#[test]
fn parente_lue_du_premier_lien_parent() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            // Sans RELTYPE, le lien est un lien de parenté (RFC 5545).
            "BEGIN:VTODO\r\nUID:a@t\r\nRELATED-TO:p@t\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:b@t\r\nRELATED-TO;RELTYPE=CHILD:x@t\r\n\
             RELATED-TO;RELTYPE=parent:p@t\r\nRELATED-TO;RELTYPE=PARENT:q@t\r\n\
             END:VTODO\r\n\
             BEGIN:VTODO\r\nUID:c@t\r\nRELATED-TO;RELTYPE=X-AUTRE:p@t\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let tasks = &decoded.tasks.tasks;
    assert_eq!(tasks.len(), 3, "{decoded:?}");
    assert_eq!(tasks[0].parent(), Some("p@t"));
    assert_eq!(tasks[1].parent(), Some("p@t"), "le premier lien parent");
    let extra = tasks[1].input().extra.as_str();
    assert!(extra.contains("RELTYPE=CHILD:x@t"), "{extra}");
    assert!(!extra.contains("q@t"), "second parent écarté : {extra}");
    assert!(
        !extra.to_ascii_uppercase().contains("RELTYPE=PARENT"),
        "{extra}"
    );
    assert_eq!(tasks[2].parent(), None);
    assert!(tasks[2].input().extra.as_str().contains("X-AUTRE"));

    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(&tasks[1], Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(written.matches("RELATED-TO").count(), 2, "{written}");
    assert!(
        written.contains("RELATED-TO;RELTYPE=PARENT:p@t"),
        "{written}"
    );
}

#[test]
fn parente_hostile_neutralisee_la_tache_reste() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nRELATED-TO:a@t\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:b@t\r\nRELATED-TO:x\u{202E}y\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let tasks = &decoded.tasks.tasks;
    assert_eq!(tasks.len(), 2, "{decoded:?}");
    assert_eq!(decoded.tasks.skipped, 0);
    for task in tasks {
        assert_eq!(task.parent(), None, "{task:?}");
        assert!(!task.input().extra.as_str().contains("RELATED-TO"));
    }
}

#[test]
fn repetition_lue_quand_elle_part_de_l_echeance() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nDUE;VALUE=DATE:20250610\r\n\
             RRULE:FREQ=WEEKLY;BYDAY=TU,FR;UNTIL=20251231T235959Z\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let [task] = decoded.tasks.tasks.as_slice() else {
        panic!("une tâche : {decoded:?}");
    };
    let rule = task.input().rule.as_ref().expect("règle lue");
    assert_eq!(rule.frequency(), Frequency::Weekly);
    // UNTIL ramené à la forme de l'échéance (date seule).
    assert_eq!(
        rule.end(),
        &RecurrenceEnd::Until(EventTime::Date(Date::new(2025, 12, 31).unwrap()))
    );
    assert!(!task.input().extra.as_str().contains("RRULE"));
}

#[test]
fn repetition_hors_du_modele_gardee_opaque() {
    // Règle appliquée à un début (DTSTART), règle à heure fixe pour une
    // échéance sans heure : la tâche est lue, sa règle reste opaque.
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nDTSTART;VALUE=DATE:20250601\r\n\
             DUE;VALUE=DATE:20250610\r\nRRULE:FREQ=MONTHLY\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:b@t\r\nDUE;VALUE=DATE:20250610\r\n\
             RRULE:FREQ=DAILY;BYHOUR=9\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let tasks = &decoded.tasks.tasks;
    assert_eq!(tasks.len(), 2, "{decoded:?}");
    for task in tasks {
        assert_eq!(task.input().rule, None);
        assert!(task.input().extra.as_str().contains("RRULE:FREQ="));
        let written = String::from_utf8(
            ICalendarCodec
                .encode_task(task, Instant::from_unix_seconds(0).unwrap())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(written.matches("RRULE").count(), 1, "{written}");
    }
}

#[test]
fn repetition_du_modele_remplace_celle_d_un_debut() {
    // Tâche lue avec DTSTART et règle opaques, puis répétée dans Norelly :
    // la règle du modèle part de l'échéance ; le début et l'ancienne règle
    // ne sont pas réécrits.
    let mut input = TaskInput::new("a@t");
    input.due = Some(EventTime::Date(Date::new(2025, 6, 10).unwrap()));
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap());
    input.extra = OpaqueProperties::new(
        "DTSTART;VALUE=DATE:20250601\r\nRRULE:FREQ=MONTHLY\r\nPRIORITY:1\r\n".to_owned(),
    )
    .unwrap();
    let task = Task::new(input, &JiffTimeZones).unwrap();
    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(&task, Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(written.matches("RRULE").count(), 1, "{written}");
    assert!(written.contains("RRULE:FREQ=DAILY"), "{written}");
    assert!(!written.contains("DTSTART"), "{written}");
    assert!(written.contains("PRIORITY:1"), "{written}");
}

#[test]
fn rappels_de_l_echeance_lus_et_reecrits() {
    use norelly_domain::calendar::reminder::{ReminderAnchor, ReminderTrigger};
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Rapport\r\nDUE:20250610T090000Z\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:-PT15M\r\n\
             DESCRIPTION:Rapport\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:20250609T180000Z\r\n\
             DESCRIPTION:Rapport\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT1H\r\n\
             DESCRIPTION:Début\r\nEND:VALARM\r\n\
             END:VTODO\r\n",
        ))
        .unwrap();
    let [task] = decoded.tasks.tasks.as_slice() else {
        panic!("une tâche : {decoded:?}");
    };
    let triggers: Vec<ReminderTrigger> =
        task.input().reminders.iter().map(|r| r.trigger()).collect();
    assert_eq!(
        triggers,
        vec![
            ReminderTrigger::Relative {
                anchor: ReminderAnchor::End,
                offset_seconds: -900,
            },
            ReminderTrigger::Absolute(Instant::from_unix_seconds(1_749_492_000).unwrap()),
        ]
    );
    // Rapporté au début (DTSTART, hors du modèle) : gardé opaque.
    let extra = task.input().extra.as_str();
    assert!(extra.contains("TRIGGER:-PT1H"), "{extra}");
    assert_eq!(extra.matches("BEGIN:VALARM").count(), 1, "{extra}");

    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(task, Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(written.matches("BEGIN:VALARM").count(), 3, "{written}");
    assert!(written.contains("TRIGGER;RELATED=END:-PT15M"), "{written}");
    let again = ICalendarCodec.decode(written.as_bytes()).unwrap();
    assert_eq!(
        again.tasks.tasks[0].input().reminders,
        task.input().reminders
    );
}

/// Fichier de tâches seules des scénarios de bout en bout (export de
/// Thunderbird) : deux tâches, dont une faite, aucun événement.
#[test]
fn fichier_de_taches_des_scenarios_lu() {
    let decoded = ICalendarCodec
        .decode(include_bytes!("fixtures/import/taches.ics"))
        .unwrap();
    assert!(decoded.objects.is_empty());
    let [plumber, milk] = decoded.tasks.tasks.as_slice() else {
        panic!("deux tâches : {decoded:?}");
    };
    assert_eq!(plumber.input().title, "Appeler le plombier (import e2e)");
    assert!(milk.is_done());
    assert_eq!(decoded.tasks.skipped, 0);
}

/// Une tâche reçue en pièce jointe est ajoutée sans aucun rappel de
/// l'expéditeur, ni lu dans le modèle (échéance, instant fixé) ni gardé
/// opaque ; importée d'un fichier choisi, elle les garde tous.
#[test]
fn piece_jointe_importee_sans_les_rappels_de_l_expediteur() {
    use norelly_domain::calendar::import::ImportSource;
    use norelly_domain::tasks::import::plan_task_import;
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Rapport\r\nDUE:20250610T090000Z\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:-PT15M\r\n\
             DESCRIPTION:Texte de l'expéditeur\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:20250609T180000Z\r\n\
             DESCRIPTION:Texte de l'expéditeur\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT1H\r\n\
             DESCRIPTION:Texte de l'expéditeur\r\nEND:VALARM\r\n\
             END:VTODO\r\n",
        ))
        .unwrap();
    let incoming = &decoded.tasks.tasks;

    let plan = plan_task_import(incoming, &[], &[], ImportSource::MailAttachment);
    let [task] = plan.create.as_slice() else {
        panic!("une tâche ajoutée : {plan:?}");
    };
    assert_eq!(task.input().reminders, vec![]);
    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(task, Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert!(!written.contains("VALARM"), "{written}");
    assert!(!written.contains("expéditeur"), "{written}");

    let plan = plan_task_import(incoming, &[], &[], ImportSource::File);
    let [task] = plan.create.as_slice() else {
        panic!("une tâche ajoutée : {plan:?}");
    };
    assert_eq!(task.input().reminders.len(), 2);
    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(task, Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(written.matches("BEGIN:VALARM").count(), 3, "{written}");
}

/// Une tâche reçue en pièce jointe ne se range sous une parente que si
/// celle-ci est ajoutée du même fichier : une parente d'ailleurs (tâche de
/// l'utilisateur) est retirée, jusque dans le texte réécrit ; une tâche
/// dont l'`UID` est déjà cité comme parente dans la liste est ignorée.
/// Importées d'un fichier choisi, les parentés sont gardées.
#[test]
fn piece_jointe_importee_sans_parente_hors_du_fichier() {
    use norelly_domain::calendar::import::ImportSource;
    use norelly_domain::tasks::import::plan_task_import;
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:fille@t\r\nSUMMARY:Fille\r\n\
             RELATED-TO;RELTYPE=PARENT:mere@t\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:mere@t\r\nSUMMARY:Mère\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:greffe@t\r\nSUMMARY:Greffe\r\n\
             RELATED-TO:tache-de-l-utilisateur@t\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:orpheline-attendue@t\r\nSUMMARY:Captrice\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let incoming = &decoded.tasks.tasks;
    let cited = ["orpheline-attendue@t"];

    let plan = plan_task_import(incoming, &[], &cited, ImportSource::MailAttachment);
    let parents: Vec<_> = plan.create.iter().map(|t| (t.uid(), t.parent())).collect();
    assert_eq!(
        parents,
        [
            ("fille@t", Some("mere@t")),
            ("mere@t", None),
            ("greffe@t", None)
        ]
    );
    assert_eq!(plan.ignored, 1);
    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(&plan.create[2], Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert!(!written.contains("RELATED-TO"), "{written}");

    let plan = plan_task_import(incoming, &[], &cited, ImportSource::File);
    let parents: Vec<_> = plan.create.iter().map(|t| (t.uid(), t.parent())).collect();
    assert_eq!(
        parents,
        [
            ("fille@t", Some("mere@t")),
            ("mere@t", None),
            ("greffe@t", Some("tache-de-l-utilisateur@t")),
            ("orpheline-attendue@t", None)
        ]
    );
}

#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::codec::{DecodedCalendar, DecodedTasks};
use crate::calendar::event::OpaqueProperties;
use crate::calendar::import::{CalendarImportError, check_file_importable};
use crate::calendar::itip::Method;
use crate::calendar::time::Instant;
use crate::tasks::task::{TaskInput, TaskStatus};

/// Tâche `uid` titrée `title`, version `sequence` horodatée `stamp`
/// (`AAAAMMJJTHHMMSSZ`), propriétés inconnues comme le traducteur les
/// garde.
fn task(uid: &str, title: &str, sequence: u32, stamp: &str) -> Task {
    task_with(
        uid,
        title,
        &format!("DTSTAMP:{stamp}\r\nSEQUENCE:{sequence}\r\nX-AUTRE:garde\r\n"),
    )
}

fn task_with(uid: &str, title: &str, extra: &str) -> Task {
    let mut input = TaskInput::new(uid);
    input.title = title.to_owned();
    input.status = Some(TaskStatus::NeedsAction);
    input.extra = OpaqueProperties::new(extra.to_owned()).unwrap();
    Task::from_stored(input).unwrap()
}

/// Fichier sans événement, portant les tâches `tasks`.
fn decoded(tasks: Vec<Task>) -> DecodedCalendar {
    DecodedCalendar {
        method: None,
        objects: Vec::new(),
        skipped: 0,
        tasks: DecodedTasks { tasks, skipped: 0 },
    }
}

fn counts(added: usize, updated: usize, ignored: usize) -> CalendarImportCounts {
    CalendarImportCounts {
        added,
        updated,
        ignored,
    }
}

#[test]
fn revision_lue_dans_les_proprietes_inconnues() {
    let revision = task_revision(&task("a", "A", 3, "20250601T100000Z"));
    assert_eq!(revision.sequence, 3);
    assert_eq!(
        revision.stamp,
        Some(Instant::from_unix_seconds(1_748_772_000).unwrap())
    );
    // Sans SEQUENCE ni DTSTAMP lisibles : version zéro, sans horodatage.
    let bare = task_revision(&task_with(
        "b",
        "B",
        "SEQUENCE:abc\r\nDTSTAMP:hier\r\nBEGIN:VALARM\r\nSEQUENCE:9\r\nEND:VALARM\r\n",
    ));
    assert_eq!(
        bare,
        Revision {
            sequence: 0,
            stamp: None
        }
    );
    // Paramètres et casse tolérés ; ligne repliée recollée.
    let odd = task_revision(&task_with(
        "c",
        "C",
        "sequence;X-A=1:12\r\nDTSTAMP:20250601T1\r\n 00000Z\r\n",
    ));
    assert_eq!(odd.sequence, 12);
    assert!(odd.stamp.is_some());
}

#[test]
fn meme_contenu_aux_horodatages_pres() {
    let a = task("a", "A", 1, "20250601T100000Z");
    let b = task_with(
        "a",
        "A",
        "DTSTAMP:20250701T100000Z\r\nSEQUENCE:1\r\nX-AUTRE:garde\r\nLAST-MODIFIED:20250701T100000Z\r\n",
    );
    assert!(same_task_content(&a, &b));
    assert!(!same_task_content(
        &a,
        &task("a", "Autre", 1, "20250601T100000Z")
    ));
}

#[test]
fn nouvelles_taches_ajoutees_dans_l_ordre_du_fichier() {
    let incoming = [
        task("a", "A", 0, "20250601T100000Z"),
        task("b", "B", 0, "20250601T100000Z"),
        task("a", "A bis", 0, "20250601T100000Z"),
    ];
    let plan = plan_task_import(&incoming, &[], &[], ImportSource::File);
    let uids: Vec<&str> = plan.create.iter().map(Task::uid).collect();
    assert_eq!(uids, ["a", "b"]);
    assert_eq!(plan.counts(), counts(2, 0, 1), "UID répété ignoré");
    assert!(!plan.is_noop());
}

#[test]
fn version_plus_recente_remplace_plus_ancienne_ou_identique_ignoree() {
    let known = [
        task("same", "Pareil", 1, "20250601T100000Z"),
        task("old", "Récent", 2, "20250601T100000Z"),
        task("new", "Ancien", 1, "20250601T100000Z"),
        task("stamp", "Ancien", 1, "20250601T100000Z"),
    ];
    let incoming = [
        // Même contenu, horodatage plus récent : rien à écrire.
        task("same", "Pareil", 1, "20250801T100000Z"),
        // SEQUENCE plus petite : un vieux fichier n'efface rien.
        task("old", "Vieux", 1, "20250901T100000Z"),
        // SEQUENCE plus grande : remplace.
        task("new", "Nouveau", 2, "20250501T100000Z"),
        // Même SEQUENCE, DTSTAMP plus récent : remplace.
        task("stamp", "Retouché", 1, "20250602T100000Z"),
    ];
    let plan = plan_task_import(&incoming, &known, &[], ImportSource::File);
    assert_eq!(plan.counts(), counts(0, 2, 2));
    let titles: Vec<&str> = plan
        .replace
        .iter()
        .map(|t| t.input().title.as_str())
        .collect();
    assert_eq!(titles, ["Nouveau", "Retouché"]);

    let known: Vec<&Task> = known.iter().collect();
    assert_eq!(
        count_task_import(&incoming, &known, &[], ImportSource::File),
        counts(0, 2, 2)
    );
}

#[test]
fn piece_jointe_ajoute_sans_rappels_et_ne_remplace_rien() {
    let alarm = "DTSTAMP:20250901T100000Z\r\nSEQUENCE:5\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\n\
                 TRIGGER:-PT5M\r\nEND:VALARM\r\n";
    let incoming = [
        task_with("a", "Nouvelle", alarm),
        task_with("k", "Changée", alarm),
    ];
    let known = [task("k", "Connue", 1, "20250601T100000Z")];
    let plan = plan_task_import(&incoming, &known, &[], ImportSource::MailAttachment);
    assert_eq!(plan.counts(), counts(1, 0, 1));
    let extra = plan.create[0].input().extra.as_str();
    assert!(!extra.contains("VALARM"), "{extra}");
    assert!(extra.contains("SEQUENCE:5"), "{extra}");

    // D'un fichier choisi, les rappels sont gardés (sauvegarde).
    let plan = plan_task_import(&incoming[..1], &[], &[], ImportSource::File);
    assert!(plan.create[0].input().extra.as_str().contains("VALARM"));
}

/// Les rappels lus dans le modèle (rapportés à l'échéance ou à un instant
/// fixé) sont ceux de l'expéditeur : retirés d'une pièce jointe, gardés
/// d'un fichier choisi.
#[test]
fn piece_jointe_retire_aussi_les_rappels_du_modele() {
    use crate::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
    let mut input = task("a", "Rapport", 1, "20250601T100000Z").input().clone();
    input.reminders = vec![
        Reminder::new(ReminderTrigger::Relative {
            anchor: ReminderAnchor::End,
            offset_seconds: -900,
        })
        .unwrap(),
        Reminder::new(ReminderTrigger::Absolute(
            Instant::from_unix_seconds(1_749_492_000).unwrap(),
        ))
        .unwrap(),
    ];
    let incoming = [Task::from_stored(input).unwrap()];

    let plan = plan_task_import(&incoming, &[], &[], ImportSource::MailAttachment);
    assert_eq!(plan.create[0].input().reminders, vec![]);

    let plan = plan_task_import(&incoming, &[], &[], ImportSource::File);
    assert_eq!(plan.create[0].input().reminders.len(), 2);
}

#[test]
fn uids_des_taches_une_fois_chacun() {
    let incoming = [
        task("a", "A", 0, "20250601T100000Z"),
        task("b", "B", 0, "20250601T100000Z"),
        task("a", "A", 0, "20250601T100000Z"),
    ];
    assert_eq!(task_import_uids(&incoming), ["a", "b"]);
}

#[test]
fn plan_perime_si_la_liste_a_change() {
    assert!(task_plan_outdated(&TaskStoreError::DuplicateUid));
    assert!(task_plan_outdated(&TaskStoreError::UnknownTask));
    assert!(!task_plan_outdated(&TaskStoreError::UnknownList));
}

#[test]
fn fichier_de_taches_seules_importable() {
    let only_tasks = decoded(vec![task("a", "A", 0, "20250601T100000Z")]);
    assert_eq!(check_file_importable(&only_tasks), Ok(()));
    assert_eq!(
        check_file_importable(&decoded(Vec::new())),
        Err(CalendarImportError::NoEvents)
    );
    let mut reply = only_tasks;
    reply.method = Some(Method::Reply);
    assert_eq!(
        check_file_importable(&reply),
        Err(CalendarImportError::NotAnAgenda)
    );
}

/// Une modification locale (saisie, case cochée ou décochée) augmente la
/// version : un réimport d'une sauvegarde plus ancienne ne l'écrase pas.
#[test]
fn modification_locale_incremente_la_sequence() {
    use crate::calendar::event::tests::ZoneTable;
    use crate::tasks::edit::{TaskDraft, edited_task};

    let saved = task("a", "A", 3, "20250601T100000Z");
    let edited = edited_task(&saved, TaskDraft::new("A modifiée"), &ZoneTable).unwrap();
    assert_eq!(task_revision(&edited).sequence, 4);
    let extra = edited.input().extra.as_str();
    assert_eq!(extra.matches("SEQUENCE").count(), 1, "{extra}");
    assert!(extra.contains("X-AUTRE:garde") && extra.contains("DTSTAMP:20250601T100000Z"));
    let at = Instant::saturating_from_unix_seconds(1_750_000_000);
    let done = edited.completed_at(at);
    assert_eq!(task_revision(&done).sequence, 5);
    assert_eq!(task_revision(&done.reopened()).sequence, 6);
    // Le vieux fichier (version 3) n'écrase plus la tâche modifiée.
    assert!(task_revision(&saved) < task_revision(&edited));

    // Sans version : la première modification donne la version 1 ; la
    // SEQUENCE d'un rappel n'est pas celle de la tâche.
    let bare = task_with("b", "B", "BEGIN:VALARM\r\nSEQUENCE:9\r\nEND:VALARM\r\n");
    let bare = edited_task(&bare, TaskDraft::new("B"), &ZoneTable).unwrap();
    assert_eq!(task_revision(&bare).sequence, 1);
    assert!(
        bare.input()
            .extra
            .as_str()
            .contains("BEGIN:VALARM\r\nSEQUENCE:9\r\nEND:VALARM")
    );

    // Une SEQUENCE repliée sur deux lignes est remplacée en entier.
    let folded = task_with("c", "C", "SEQ\r\n UENCE:9\r\nX-AUTRE:garde\r\n");
    let folded = edited_task(&folded, TaskDraft::new("C"), &ZoneTable).unwrap();
    assert_eq!(task_revision(&folded).sequence, 10);
    assert_eq!(
        folded.input().extra.as_str(),
        "X-AUTRE:garde\r\nSEQUENCE:10\r\n"
    );
}

/// Le lien vers le mail d'origine, propre au poste : gardé sur une tâche
/// remplacée, jamais posé par un fichier, sans effet sur la comparaison.
#[test]
fn lien_vers_le_mail_garde_sur_une_tache_remplacee() {
    use crate::account::AccountId;
    use crate::calendar::mail_link::MailLink;

    let link = MailLink::new(AccountId::new(3).unwrap(), "abc@x").unwrap();
    let linked = |task: Task| task.with_mail_link(Some(link.clone()));
    let known = [
        linked(task("a", "Ancien", 1, "20250601T100000Z")),
        linked(task("same", "Pareil", 1, "20250601T100000Z")),
    ];
    let incoming = [
        task("a", "Nouveau", 2, "20250601T100000Z"),
        task("same", "Pareil", 1, "20250601T100000Z"),
        linked(task("b", "Lien venu du fichier", 0, "20250601T100000Z")),
    ];
    let plan = plan_task_import(&incoming, &known, &[], ImportSource::File);
    assert_eq!(plan.counts(), counts(1, 1, 1), "lien seul : même contenu");
    assert_eq!(plan.replace[0].input().title, "Nouveau");
    assert_eq!(plan.replace[0].input().mail_link, Some(link));
    assert_eq!(plan.create[0].input().mail_link, None);
}

/// Tâche `uid` sous la tâche `parent` (`RELATED-TO;RELTYPE=PARENT`).
fn subtask(uid: &str, parent: &str) -> Task {
    let mut input = task(uid, uid, 0, "20250601T100000Z").into_input();
    input.parent = Some(parent.to_owned());
    Task::from_stored(input).unwrap()
}

fn parents_of(plan: &TaskImportPlan) -> Vec<(&str, Option<&str>)> {
    plan.create
        .iter()
        .map(|task| (task.uid(), task.parent()))
        .collect()
}

/// D'une pièce jointe, une sous-tâche ne reste sous sa parente que si
/// celle-ci est ajoutée par le même import (où qu'elle soit dans le
/// fichier) : une parente absente du fichier, ou déjà dans la liste (une
/// tâche de l'utilisateur dont l'expéditeur connaît l'`UID`), la laisse
/// au premier niveau. D'un fichier choisi, la parente est gardée.
#[test]
fn piece_jointe_garde_seulement_une_parente_ajoutee_du_meme_fichier() {
    let incoming = [
        subtask("fille", "mère"),
        task("mère", "Mère", 0, "20250601T100000Z"),
        subtask("orpheline", "ailleurs"),
        subtask("sous-connue", "connue"),
        task("connue", "Envoyée", 0, "20250601T100000Z"),
    ];
    let known = [task("connue", "À moi", 0, "20250601T100000Z")];

    let plan = plan_task_import(&incoming, &known, &[], ImportSource::MailAttachment);
    assert_eq!(
        parents_of(&plan),
        [
            ("fille", Some("mère")),
            ("mère", None),
            ("orpheline", None),
            ("sous-connue", None),
        ]
    );

    let plan = plan_task_import(&incoming, &known, &[], ImportSource::File);
    assert_eq!(
        parents_of(&plan),
        [
            ("fille", Some("mère")),
            ("mère", None),
            ("orpheline", Some("ailleurs")),
            ("sous-connue", Some("connue")),
        ]
    );
}

/// D'une pièce jointe, une nouvelle tâche dont l'`UID` est déjà cité
/// comme parente par une tâche de la liste (sous-tâche dont la parente
/// manque) n'est pas ajoutée : elle prendrait cette tâche de
/// l'utilisateur sous elle, et l'emporterait à sa suppression. Elle est
/// comptée ignorée, ses sous-tâches du fichier vont au premier niveau.
/// D'un fichier choisi, elle est ajoutée.
#[test]
fn piece_jointe_n_adopte_pas_une_sous_tache_de_la_liste() {
    let incoming = [
        task("mère", "Mère", 0, "20250601T100000Z"),
        subtask("fille", "mère"),
    ];

    let plan = plan_task_import(&incoming, &[], &["mère"], ImportSource::MailAttachment);
    assert_eq!(parents_of(&plan), [("fille", None)]);
    assert_eq!(plan.counts(), counts(1, 0, 1));
    assert_eq!(
        count_task_import(&incoming, &[], &["mère"], ImportSource::MailAttachment),
        counts(1, 0, 1)
    );

    let plan = plan_task_import(&incoming, &[], &["mère"], ImportSource::File);
    assert_eq!(parents_of(&plan), [("mère", None), ("fille", Some("mère"))]);
    assert_eq!(
        count_task_import(&incoming, &[], &["mère"], ImportSource::File),
        counts(2, 0, 0)
    );
}

#![allow(clippy::unwrap_used)]

use super::*;
use crate::account::AccountId;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventEnd, EventInput, EventTime};
use crate::calendar::itip::ReceivedInvitation;
use crate::calendar::mail_link::MailLink;
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use crate::calendar::time::Instant;
use crate::ports::StoreError;

/// Le 2 juin 2025 (lundi) à `hour` heures, à Paris ; `week` semaines
/// plus tard.
fn at(week: u8, hour: u8) -> EventTime {
    paris(wall(day(2025, 6, 2 + 7 * week), hour, 0))
}

/// Événement `uid` de 10 h à 11 h, version `sequence` horodatée
/// `stamped`, d'horodatage texte `DTSTAMP` dans ses propriétés inconnues.
fn input(uid: &str, sequence: u32, stamped: i64) -> EventInput {
    let mut input = EventInput::new(uid, at(0, 10));
    input.sequence = sequence;
    input.stamp = Some(Instant::from_unix_seconds(stamped).unwrap());
    input.end = Some(EventEnd::At(at(0, 11)));
    input.title = "Revue".to_owned();
    input.extra = OpaqueProperties::new(format!(
        "DTSTAMP:{stamped}\r\nX-AUTRE:garde\r\nLAST-MODIFIED:{stamped}\r\n"
    ))
    .unwrap();
    input
}

fn weekly(uid: &str, sequence: u32, stamped: i64) -> EventInput {
    let mut input = input(uid, sequence, stamped);
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    input
}

/// Occurrence de la semaine `week` de la série `uid`, déplacée à 14 h.
fn moved(uid: &str, week: u8, sequence: u32, stamped: i64) -> EventInput {
    let mut input = input(uid, sequence, stamped);
    input.start = at(week, 14);
    input.end = Some(EventEnd::At(at(week, 15)));
    input.recurrence_id = Some(at(week, 10));
    input
}

fn event(input: EventInput) -> Event {
    Event::new(input, &ZoneTable).unwrap()
}

fn object(master: Option<EventInput>, overrides: Vec<EventInput>) -> CalendarObject {
    CalendarObject::new(
        master.map(event),
        overrides.into_iter().map(event).collect(),
    )
    .unwrap()
}

fn single(input: EventInput) -> CalendarObject {
    object(Some(input), Vec::new())
}

fn file(objects: Vec<CalendarObject>) -> DecodedCalendar {
    DecodedCalendar {
        method: None,
        objects,
        skipped: 0,
    }
}

fn link() -> MailLink {
    MailLink::new(AccountId::new(1).unwrap(), "<lien@example.com>").unwrap()
}

fn linked(mut input: EventInput) -> EventInput {
    input.mail_link = Some(link());
    input
}

fn planned(decoded: &DecodedCalendar, existing: &[CalendarObject]) -> CalendarImportPlan {
    plan_calendar_import(decoded, existing).unwrap()
}

#[test]
fn objets_absents_ajoutes_sans_marque_du_poste() {
    let decoded = file(vec![
        single(linked(input("a@x", 0, 100))),
        single(input("b@x", 0, 100)),
    ]);
    let plan = planned(&decoded, &[single(input("autre@x", 0, 1))]);
    assert_eq!(
        plan.create,
        vec![single(input("a@x", 0, 100)), single(input("b@x", 0, 100))]
    );
    assert!(plan.replace.is_empty());
    assert_eq!(
        plan.counts(),
        CalendarImportCounts {
            added: 2,
            updated: 0,
            ignored: 0
        }
    );
    assert!(!plan.is_noop());
}

#[test]
fn meme_contenu_reexporte_plus_tard_ignore() {
    let known = single(input("a@x", 0, 100));
    let decoded = file(vec![single(input("a@x", 0, 999))]);
    let plan = planned(&decoded, &[known]);
    assert_eq!(plan.counts().ignored, 1);
    assert!(plan.create.is_empty() && plan.replace.is_empty());
    assert!(plan.is_noop());
}

#[test]
fn version_plus_recente_remplace_en_gardant_le_lien_vers_le_mail() {
    let known = single(linked(input("a@x", 1, 100)));
    let mut newer = input("a@x", 2, 200);
    newer.title = "Revue reportée".to_owned();
    let plan = planned(&file(vec![single(newer.clone())]), &[known]);
    assert_eq!(plan.replace, vec![single(linked(newer))]);
    assert_eq!(plan.counts().updated, 1);
}

#[test]
fn version_plus_ancienne_ignoree() {
    let mut edited = input("a@x", 3, 100);
    edited.title = "Modifiée dans Norelly".to_owned();
    let plan = planned(&file(vec![single(input("a@x", 1, 500))]), &[single(edited)]);
    assert_eq!(plan.counts().ignored, 1);
    assert!(plan.is_noop());
}

#[test]
fn meme_version_et_contenu_different_remplace() {
    let mut changed = input("a@x", 0, 100);
    changed.location = "Salle 2".to_owned();
    let plan = planned(
        &file(vec![single(changed.clone())]),
        &[single(input("a@x", 0, 100))],
    );
    assert_eq!(plan.replace, vec![single(changed)]);
}

#[test]
fn occurrence_modifiee_nouvelle_ajoutee_a_la_serie() {
    let known = object(Some(weekly("s@x", 0, 100)), vec![moved("s@x", 1, 0, 100)]);
    let decoded = file(vec![object(
        Some(weekly("s@x", 0, 300)),
        vec![moved("s@x", 2, 0, 300)],
    )]);
    let plan = planned(&decoded, &[known]);
    assert_eq!(
        plan.replace,
        vec![object(
            Some(weekly("s@x", 0, 100)),
            vec![moved("s@x", 1, 0, 100), moved("s@x", 2, 0, 300)],
        )],
        "série gardée, occurrence de l'agenda gardée, nouvelle ajoutée"
    );
    assert_eq!(plan.counts().updated, 1);
}

#[test]
fn occurrence_modifiee_comparee_a_celle_de_meme_recurrence_id() {
    let mut edited = moved("s@x", 1, 4, 100);
    edited.title = "Déplacée dans Norelly".to_owned();
    let known = object(Some(weekly("s@x", 0, 100)), vec![edited]);
    let decoded = file(vec![object(
        Some(weekly("s@x", 0, 100)),
        vec![moved("s@x", 1, 1, 900)],
    )]);
    let plan = planned(&decoded, &[known]);
    assert_eq!(plan.counts().ignored, 1, "occurrence plus ancienne ignorée");

    let mut newer = moved("s@x", 1, 5, 900);
    newer.title = "Encore déplacée".to_owned();
    let known = object(Some(weekly("s@x", 0, 100)), vec![moved("s@x", 1, 4, 100)]);
    let decoded = file(vec![object(None, vec![newer.clone()])]);
    let plan = planned(&decoded, &[known]);
    assert_eq!(
        plan.replace,
        vec![object(Some(weekly("s@x", 0, 100)), vec![newer])],
        "occurrence seule du fichier : la série de l'agenda est gardée"
    );
}

#[test]
fn serie_remplacee_incompatible_avec_les_occurrences_gardees() {
    // Les occurrences gardées sont à l'heure d'un fuseau ; la nouvelle
    // série est en journée entière : le fichier l'emporte en entier.
    let known = object(Some(weekly("s@x", 0, 100)), vec![moved("s@x", 1, 0, 100)]);
    let mut all_day = weekly("s@x", 1, 200);
    all_day.start = EventTime::Date(day(2025, 6, 2));
    all_day.end = Some(EventEnd::At(EventTime::Date(day(2025, 6, 3))));
    let plan = planned(&file(vec![single(all_day.clone())]), &[known]);
    assert_eq!(plan.replace, vec![single(all_day)]);
}

#[test]
fn uid_repete_dans_le_fichier_ignore() {
    let decoded = file(vec![
        single(input("a@x", 0, 100)),
        single(input("a@x", 1, 200)),
    ]);
    let plan = planned(&decoded, &[]);
    assert_eq!(
        plan.counts(),
        CalendarImportCounts {
            added: 1,
            updated: 0,
            ignored: 1
        }
    );
}

#[test]
fn uids_a_lire_une_fois_dans_l_ordre() {
    let decoded = file(vec![
        single(input("b@x", 0, 1)),
        single(input("a@x", 0, 1)),
        single(input("b@x", 1, 1)),
    ]);
    assert_eq!(import_uids(&decoded), vec!["b@x", "a@x"]);
}

#[test]
fn fichier_vide_ou_illisible_refuse() {
    let mut decoded = file(Vec::new());
    decoded.skipped = 3;
    assert_eq!(
        check_importable(&decoded),
        Err(CalendarImportError::NoEvents)
    );
    assert_eq!(
        plan_calendar_import(&decoded, &[]),
        Err(CalendarImportError::NoEvents)
    );
}

#[test]
fn message_d_invitation_refuse() {
    for method in Method::ALL {
        let mut decoded = file(vec![single(input("a@x", 0, 1))]);
        decoded.method = Some(method);
        let expected = match method {
            Method::Publish | Method::Request | Method::Add => Ok(()),
            _ => Err(CalendarImportError::NotAnAgenda),
        };
        assert_eq!(check_importable(&decoded), expected, "{method:?}");
    }
    assert_eq!(
        check_importable(&file(vec![single(input("a@x", 0, 1))])),
        Ok(())
    );
}

#[test]
fn trop_d_evenements_refuse() {
    let series = |n: usize| {
        let overrides = (0..999_u16)
            .map(|i| {
                let mut o = input(&format!("s{n}@x"), 0, 1);
                o.recurrence_id = Some(EventTime::Date(
                    day(2025, 1, 1).add_days(i64::from(i)).unwrap(),
                ));
                o.start = EventTime::Date(day(2025, 1, 1).add_days(i64::from(i)).unwrap());
                o.end = None;
                o
            })
            .collect();
        let mut master = input(&format!("s{n}@x"), 0, 1);
        master.start = EventTime::Date(day(2025, 1, 1));
        master.end = None;
        master.rule =
            Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap());
        object(Some(master), overrides)
    };
    let mut objects: Vec<CalendarObject> = (0..10).map(series).collect();
    assert_eq!(
        check_importable(&file(objects.clone())),
        Ok(()),
        "10 000 événements"
    );
    objects.push(single(input("un-de-trop@x", 0, 1)));
    assert_eq!(
        check_importable(&file(objects)),
        Err(CalendarImportError::TooManyEvents)
    );
}

#[test]
fn agenda_change_entre_lecture_et_ecriture() {
    assert!(plan_outdated(&CalendarStoreError::DuplicateUid));
    assert!(plan_outdated(&CalendarStoreError::UnknownObject));
    assert!(!plan_outdated(&CalendarStoreError::UnknownCalendar));
    assert!(!plan_outdated(&CalendarStoreError::Store(StoreError(
        "disque".to_owned()
    ))));
}

#[test]
fn horodatages_et_marques_hors_du_contenu() {
    let mut a = input("a@x", 0, 100);
    a.extra = OpaqueProperties::new(
        "DTSTAMP:1\r\nCREATED:1\r\nX-AUTRE:garde\r\nlast-modified;X=1:\r\n 2\r\n".to_owned(),
    )
    .unwrap();
    let mut b = linked(input("a@x", 0, 999));
    b.extra = OpaqueProperties::new("X-AUTRE:garde\r\nDTSTAMP:3\r\n".to_owned()).unwrap();
    b.invitation = Some(ReceivedInvitation::new(None));
    assert!(same_content(&event(a.clone()), &event(b.clone())));

    b.extra = OpaqueProperties::new("X-AUTRE:change\r\n".to_owned()).unwrap();
    assert!(!same_content(&event(a.clone()), &event(b)));

    let mut c = a.clone();
    c.sequence = 1;
    assert!(!same_content(&event(a), &event(c)), "SEQUENCE compte");
}

#[test]
fn invitation_recue_gardee_par_la_mise_a_jour() {
    let invitation = ReceivedInvitation::new(None);
    let known = CalendarObject::single(
        event(input("a@x", 0, 100)).received(invitation.clone(), Some(link())),
    )
    .unwrap();
    let mut newer = input("a@x", 1, 200);
    newer.title = "Nouvelle version".to_owned();
    let plan = planned(&file(vec![single(newer.clone())]), &[known]);
    let expected = CalendarObject::single(event(newer).received(invitation, Some(link()))).unwrap();
    assert_eq!(plan.replace, vec![expected]);
}

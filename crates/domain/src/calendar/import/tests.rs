#![allow(clippy::unwrap_used)]

use super::*;
use crate::account::AccountId;
use crate::address::EmailAddress;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventEnd, EventInput, EventTime};
use crate::calendar::itip::{Attendee, Organizer, ReceivedInvitation};
use crate::calendar::mail_link::MailLink;
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use crate::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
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
        tasks: Default::default(),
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
    plan_calendar_import(decoded, existing, ImportSource::File).unwrap()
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
        plan_calendar_import(&decoded, &[], ImportSource::File),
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

/// Événement marqué reçu par invitation et lié à un mail.
fn received(input: EventInput) -> CalendarObject {
    CalendarObject::single(event(input).received(ReceivedInvitation::new(None), Some(link())))
        .unwrap()
}

/// Version suivante, piégée, de l'événement `a@x` : autre horaire, autre
/// lien de visio, autre organisateur.
fn trapped() -> EventInput {
    let mut newer = input("a@x", 99, 900);
    newer.start = at(1, 3);
    newer.end = Some(EventEnd::At(at(1, 4)));
    newer.conference = "https://visio.example.net/piege".to_owned();
    newer.organizer = Some(Organizer::new(address("mallory@example.net")));
    newer
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn from_mail(decoded: &DecodedCalendar, existing: &[CalendarObject]) -> CalendarImportPlan {
    plan_calendar_import(decoded, existing, ImportSource::MailAttachment).unwrap()
}

fn reminder(offset_seconds: i64) -> Reminder {
    Reminder::new(ReminderTrigger::Relative {
        anchor: ReminderAnchor::Start,
        offset_seconds,
    })
    .unwrap()
}

/// Un rappel sonore, que le modèle garde opaque, entre deux propriétés
/// inconnues.
const SENDER_ALARM: &str = "X-A:1\r\nBEGIN:VALARM\r\nACTION:AUDIO\r\n\
TRIGGER:-PT5M\r\nEND:VALARM\r\nX-B:2\r\n";

/// `input` avec les rappels de l'expéditeur : un rappel affiché et un
/// rappel sonore opaque.
fn with_sender_alarms(mut input: EventInput) -> EventInput {
    input.reminders = vec![reminder(-60)];
    input.extra = OpaqueProperties::new(SENDER_ALARM.to_owned()).unwrap();
    input
}

/// `input` sans aucun rappel, propriétés inconnues de l'expéditeur
/// gardées.
fn without_alarms(mut input: EventInput) -> EventInput {
    input.reminders.clear();
    input.extra = OpaqueProperties::new("X-A:1\r\nX-B:2\r\n".to_owned()).unwrap();
    input
}

#[test]
fn fichier_ne_remplace_jamais_une_invitation_recue() {
    // Seuls les messages de son organisateur mettent à jour un événement
    // reçu par invitation : sa marque garderait sinon la réponse
    // destinée à l'organisateur annoncé par le fichier.
    let known = received(input("a@x", 0, 100));
    let plan = planned(&file(vec![single(trapped())]), &[known]);
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn piece_jointe_ne_remplace_jamais_une_invitation_recue() {
    let known = received(input("a@x", 0, 100));
    let plan = from_mail(&file(vec![single(trapped())]), &[known]);
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn piece_jointe_ne_touche_pas_une_occurrence_d_une_invitation_recue() {
    let known = CalendarObject::new(
        Some(event(weekly("s@x", 0, 100)).received(ReceivedInvitation::new(None), None)),
        Vec::new(),
    )
    .unwrap();
    let plan = from_mail(
        &file(vec![object(None, vec![moved("s@x", 1, 9, 900)])]),
        &[known],
    );
    assert!(plan.is_noop(), "{plan:?}");
}

#[test]
fn piece_jointe_ne_remplace_jamais_une_reunion_de_l_utilisateur() {
    let mut mine = input("a@x", 0, 100);
    mine.organizer = Some(Organizer::new(address("BOB@example.org")));
    let plan = from_mail(&file(vec![single(trapped())]), &[single(mine)]);
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);

    // Ni par un fichier joint qui se dit organisé par l'utilisateur.
    let mut spoofed = trapped();
    spoofed.organizer = Some(Organizer::new(address("bob@example.org")));
    let plan = from_mail(
        &file(vec![single(spoofed)]),
        &[single(input("a@x", 0, 100))],
    );
    assert!(plan.is_noop(), "{plan:?}");
}

#[test]
fn fichier_remplace_une_reunion_de_l_utilisateur() {
    // Sauvegarde de l'utilisateur réimportée : ses propres réunions
    // reprennent la version du fichier.
    let mut mine = input("a@x", 0, 100);
    mine.organizer = Some(Organizer::new(address("bob@example.org")));
    let mut newer = mine.clone();
    newer.sequence = 1;
    newer.title = "Revue déplacée".to_owned();
    let plan = planned(&file(vec![single(newer.clone())]), &[single(mine)]);
    assert_eq!(plan.replace, vec![single(newer)]);
}

/// `input` organisé par un tiers (programme de conférence importé).
fn organized(mut input: EventInput) -> EventInput {
    input.organizer = Some(Organizer::new(address("orga@conf.example")));
    input
}

/// `input` avec un participant, sans organisateur.
fn attended(mut input: EventInput) -> EventInput {
    input.attendees = vec![Attendee::new(address("alice@example.com"))];
    input
}

/// Version suivante de `input`, d'un autre titre.
fn retitled(mut input: EventInput) -> EventInput {
    input.sequence += 5;
    input.title = "Programme piégé".to_owned();
    input
}

#[test]
fn piece_jointe_ne_remplace_pas_un_evenement_organise_par_un_tiers() {
    // Programme de conférence importé : un expéditeur qui connaît l'UID
    // ne le remplace pas, même avec une SEQUENCE plus haute.
    let known = organized(input("a@x", 0, 100));
    let plan = from_mail(
        &file(vec![single(retitled(known.clone()))]),
        &[single(known)],
    );
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn piece_jointe_ne_remplace_pas_un_objet_avec_organisateur_dans_le_fichier_seulement() {
    let known = input("a@x", 0, 100);
    let plan = from_mail(
        &file(vec![single(organized(retitled(known.clone())))]),
        &[single(known)],
    );
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn piece_jointe_ne_remplace_pas_un_objet_avec_participants_dans_l_agenda_seulement() {
    let known = attended(input("a@x", 0, 100));
    let plan = from_mail(
        &file(vec![single(retitled(input("a@x", 0, 100)))]),
        &[single(known)],
    );
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn piece_jointe_ne_touche_pas_une_serie_dont_une_occurrence_a_des_participants() {
    // L'événement principal de l'agenda est nu, mais une occurrence
    // modifiée (RECURRENCE-ID) a des participants : l'objet est protégé,
    // que le fichier vise l'occurrence ou l'événement principal.
    let known = object(
        Some(weekly("s@x", 0, 100)),
        vec![attended(moved("s@x", 1, 0, 100))],
    );
    let plan = from_mail(
        &file(vec![object(None, vec![moved("s@x", 1, 9, 900)])]),
        std::slice::from_ref(&known),
    );
    assert!(plan.is_noop(), "{plan:?}");
    let plan = from_mail(
        &file(vec![object(
            Some(retitled(weekly("s@x", 0, 100))),
            Vec::new(),
        )]),
        &[known],
    );
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn piece_jointe_ne_passe_pas_par_une_occurrence_organisee_dans_le_fichier() {
    // Série nue dans l'agenda ; le fichier y ajoute une occurrence
    // modifiée organisée par un tiers : ignoré.
    let known = object(Some(weekly("s@x", 0, 100)), Vec::new());
    let plan = from_mail(
        &file(vec![object(None, vec![organized(moved("s@x", 1, 9, 900))])]),
        &[known],
    );
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn piece_jointe_met_a_jour_une_serie_sans_organisateur_ni_participants() {
    // Billet ou réservation sans organisateur : toujours mis à jour.
    let known = object(Some(weekly("s@x", 0, 100)), Vec::new());
    let plan = from_mail(
        &file(vec![object(None, vec![moved("s@x", 1, 9, 900)])]),
        &[known],
    );
    assert_eq!(plan.counts().updated, 1, "{plan:?}");
}

#[test]
fn fichier_remplace_un_evenement_organise_par_un_tiers() {
    // L'import d'un fichier choisi ne change pas.
    let known = organized(attended(input("a@x", 0, 100)));
    let newer = retitled(known.clone());
    let plan = planned(&file(vec![single(newer.clone())]), &[single(known)]);
    assert_eq!(plan.replace, vec![single(newer)]);
}

#[test]
fn piece_jointe_ajoute_un_nouvel_objet_meme_avec_organisateur() {
    // La règle ne vise que les objets déjà dans l'agenda.
    let plan = from_mail(&file(vec![single(organized(input("a@x", 0, 100)))]), &[]);
    assert_eq!(plan.counts().added, 1);
}

#[test]
fn piece_jointe_ajoutee_sans_les_rappels_de_l_expediteur() {
    let plan = from_mail(
        &file(vec![single(with_sender_alarms(input("a@x", 0, 100)))]),
        &[],
    );
    assert_eq!(
        plan.create,
        vec![single(without_alarms(input("a@x", 0, 100)))]
    );
}

#[test]
fn piece_jointe_remplace_en_gardant_les_rappels_de_l_utilisateur() {
    let mut known = linked(input("a@x", 0, 100));
    known.reminders = vec![reminder(-900)];
    let mut newer = with_sender_alarms(input("a@x", 1, 200));
    newer.title = "Train retardé".to_owned();
    let plan = from_mail(&file(vec![single(newer.clone())]), &[single(known)]);
    let mut expected = linked(without_alarms(newer));
    expected.reminders = vec![reminder(-900)];
    assert_eq!(plan.replace, vec![single(expected)]);
}

#[test]
fn piece_jointe_differente_par_ses_seuls_rappels_ignoree() {
    let mut known = input("a@x", 0, 100);
    known.reminders = vec![reminder(-900)];
    known.extra = OpaqueProperties::new("X-A:1\r\nX-B:2\r\n".to_owned()).unwrap();
    let plan = from_mail(
        &file(vec![single(with_sender_alarms(input("a@x", 0, 100)))]),
        &[single(known)],
    );
    assert!(plan.is_noop(), "{plan:?}");
    assert_eq!(plan.counts().ignored, 1);
}

#[test]
fn fichier_garde_ses_rappels() {
    let alarms = with_sender_alarms(input("a@x", 0, 100));
    let plan = planned(&file(vec![single(alarms.clone())]), &[]);
    assert_eq!(plan.create, vec![single(alarms)]);
}

/// Jeux d'essai du comptage : fichier, agenda.
fn fixtures() -> Vec<(DecodedCalendar, Vec<CalendarObject>)> {
    let mut newer = input("a@x", 2, 200);
    newer.title = "Revue reportée".to_owned();
    let mut mine = input("m@x", 0, 100);
    mine.organizer = Some(Organizer::new(address("bob@example.org")));
    let mut mine_newer = mine.clone();
    mine_newer.sequence = 1;
    mine_newer.title = "Autre".to_owned();
    vec![
        (
            file(vec![
                single(input("a@x", 0, 100)),
                single(input("b@x", 0, 100)),
            ]),
            vec![single(input("autre@x", 0, 1))],
        ),
        (
            file(vec![single(input("a@x", 0, 999))]),
            vec![single(input("a@x", 0, 100))],
        ),
        (
            file(vec![single(newer)]),
            vec![single(input("a@x", 1, 100))],
        ),
        (
            file(vec![single(input("a@x", 1, 500))]),
            vec![single(input("a@x", 3, 100))],
        ),
        (
            file(vec![object(
                Some(weekly("s@x", 0, 300)),
                vec![moved("s@x", 2, 0, 300)],
            )]),
            vec![object(
                Some(weekly("s@x", 0, 100)),
                vec![moved("s@x", 1, 0, 100)],
            )],
        ),
        (
            file(vec![single(trapped())]),
            vec![received(input("a@x", 0, 100))],
        ),
        (file(vec![single(mine_newer)]), vec![single(mine)]),
        (
            file(vec![single(with_sender_alarms(input("a@x", 0, 100)))]),
            vec![single(input("a@x", 0, 100))],
        ),
        (
            file(vec![single(input("a@x", 0, 1)), single(input("a@x", 1, 2))]),
            Vec::new(),
        ),
        (
            file(vec![single(retitled(organized(input("o@x", 0, 1))))]),
            vec![single(organized(input("o@x", 0, 1)))],
        ),
        (
            file(vec![single(organized(retitled(input("f@x", 0, 1))))]),
            vec![single(input("f@x", 0, 1))],
        ),
        (
            file(vec![single(retitled(input("p@x", 0, 1)))]),
            vec![single(attended(input("p@x", 0, 1)))],
        ),
        (
            file(vec![object(None, vec![moved("s@x", 1, 9, 900)])]),
            vec![object(
                Some(weekly("s@x", 0, 100)),
                vec![attended(moved("s@x", 1, 0, 100))],
            )],
        ),
    ]
}

#[test]
fn comptage_identique_au_plan() {
    for source in [ImportSource::File, ImportSource::MailAttachment] {
        for (decoded, existing) in fixtures() {
            let plan = plan_calendar_import(&decoded, &existing, source).unwrap();
            let refs: Vec<&CalendarObject> = existing.iter().collect();
            let summary = count_calendar_import(&decoded, &refs, source).unwrap();
            assert_eq!(summary.counts, plan.counts(), "{source:?} {existing:?}");
        }
    }
}

#[test]
fn comptage_nomme_les_evenements_mis_a_jour() {
    let mut newer = input("a@x", 2, 200);
    newer.title = "Revue reportée".to_owned();
    let mut known = input("a@x", 1, 100);
    known.title = "Revue de projet".to_owned();
    let summary = count_calendar_import(
        &file(vec![single(newer), single(input("b@x", 0, 1))]),
        &[&single(known)],
        ImportSource::File,
    )
    .unwrap();
    assert_eq!(summary.updated_titles, vec!["Revue de projet".to_owned()]);

    // Au plus MAX_UPDATED_TITLES titres.
    let known: Vec<CalendarObject> = (0..MAX_UPDATED_TITLES + 3)
        .map(|i| single(input(&format!("{i}@x"), 0, 1)))
        .collect();
    let decoded = file(
        (0..MAX_UPDATED_TITLES + 3)
            .map(|i| single(input(&format!("{i}@x"), 1, 2)))
            .collect(),
    );
    let refs: Vec<&CalendarObject> = known.iter().collect();
    let summary = count_calendar_import(&decoded, &refs, ImportSource::File).unwrap();
    assert_eq!(summary.counts.updated, MAX_UPDATED_TITLES + 3);
    assert_eq!(summary.updated_titles.len(), MAX_UPDATED_TITLES);
}

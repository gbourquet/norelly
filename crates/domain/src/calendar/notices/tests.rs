#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventDuration, EventEnd, EventInput, EventTime};
use crate::calendar::itip::{Attendee, Organizer, PartStat};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use crate::calendar::series::{SeriesChange, occurrence_event};

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn attendee(raw: &str) -> Attendee {
    let mut attendee = Attendee::new(address(raw));
    attendee.rsvp = true;
    attendee
}

/// Réunion d'Alice avec Bob et Carol (Alice parmi les participants, comme
/// le fait Google).
fn meeting(sequence: u32) -> EventInput {
    let mut input = EventInput::new("revue@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.title = "Revue".to_owned();
    input.sequence = sequence;
    input.organizer = Some(Organizer::new(address("alice@example.com")));
    let mut alice = attendee("alice@example.com");
    alice.partstat = PartStat::Accepted;
    input.attendees = vec![
        alice,
        attendee("bob@example.org"),
        attendee("carol@example.net"),
    ];
    input
}

fn object(input: EventInput) -> CalendarObject {
    CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()
}

fn weekly(sequence: u32) -> CalendarObject {
    let mut input = meeting(sequence);
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    object(input)
}

fn addresses(list: &[Recipient]) -> Vec<String> {
    list.iter().map(|r| r.address().to_string()).collect()
}

fn summary(notices: &[Notice]) -> Vec<(Method, Vec<String>)> {
    notices
        .iter()
        .map(|n| (n.method, addresses(&n.to)))
        .collect()
}

fn bob_carol() -> Vec<String> {
    vec!["bob@example.org".to_owned(), "carol@example.net".to_owned()]
}

#[test]
fn l_organisateur_peut_prevenir_les_participants() {
    let own = [address("ALICE@example.com")];
    assert!(notifiable(&object(meeting(0)), &own));
    // Un autre compte, ou un participant : pas l'organisateur.
    assert!(!notifiable(
        &object(meeting(0)),
        &[address("bob@example.org")]
    ));
    // Sans participant autre que l'organisateur : personne à prévenir.
    let mut alone = meeting(0);
    alone.attendees.truncate(1);
    assert!(!notifiable(&object(alone), &own));
    // Sans organisateur : un simple événement.
    let mut plain = meeting(0);
    plain.organizer = None;
    assert!(!notifiable(&object(plain), &own));
}

#[test]
fn modification_envoyee_a_tous_les_participants() {
    let before = object(meeting(0));
    let mut edited = meeting(1);
    edited.title = "Revue budget".to_owned();
    let after = object(edited);
    let notices = update_notices(&before, &after, None);
    assert_eq!(summary(&notices), [(Method::Request, bob_carol())]);
    assert_eq!(notices[0].object, after);
}

#[test]
fn mise_a_jour_a_tous_hors_l_organisateur() {
    let after = object(meeting(1));
    let request = update_request(&after).unwrap();
    assert_eq!(request.method, Method::Request);
    assert_eq!(addresses(&request.to), bob_carol());
    let mut plain = meeting(0);
    plain.organizer = None;
    assert_eq!(update_request(&object(plain)), None);
}

#[test]
fn participants_retires_recoivent_l_annulation() {
    let before = object(meeting(0));
    let mut edited = meeting(1);
    edited
        .attendees
        .retain(|a| a.address != address("carol@example.net"));
    edited.attendees.push(attendee("dave@example.com"));
    let after = object(edited);
    let notices = update_notices(&before, &after, None);
    assert_eq!(
        summary(&notices),
        [
            (
                Method::Request,
                vec!["bob@example.org".to_owned(), "dave@example.com".to_owned()]
            ),
            (Method::Cancel, vec!["carol@example.net".to_owned()]),
        ]
    );
    let cancel = notices[1].object.master().unwrap().input();
    assert_eq!(cancel.status, Some(EventStatus::Cancelled));
    assert_eq!(cancel.sequence, 1);
}

#[test]
fn decoupage_la_nouvelle_serie_part_aussi() {
    let before = weekly(0);
    let after = weekly(1);
    let mut split = meeting(0);
    split.uid = "suite@norelly".to_owned();
    let split = object(split);
    let notices = update_notices(&before, &after, Some(&split));
    assert_eq!(
        summary(&notices),
        [
            (Method::Request, bob_carol()),
            (Method::Request, bob_carol())
        ]
    );
    assert_eq!(notices[1].object.uid(), "suite@norelly");
}

#[test]
fn sans_organisateur_rien_a_envoyer() {
    let mut plain = meeting(0);
    plain.organizer = None;
    let plain = object(plain);
    assert!(update_notices(&plain, &plain, None).is_empty());
    assert!(deletion_notices(&plain, Deletion::Whole).is_empty());
}

#[test]
fn suppression_annule_toute_la_reunion() {
    let before = weekly(3);
    let notices = deletion_notices(&before, Deletion::Whole);
    assert_eq!(summary(&notices), [(Method::Cancel, bob_carol())]);
    let input = notices[0].object.master().unwrap().input();
    assert_eq!(input.status, Some(EventStatus::Cancelled));
    assert_eq!(input.sequence, 4);
    assert!(input.rule.is_some());
}

#[test]
fn suppression_d_une_occurrence_annule_cette_occurrence() {
    let before = weekly(0);
    let rest = weekly(1);
    let key = paris(wall(day(2025, 6, 9), 10, 0));
    let occurrence = occurrence_event(&before, &key, &ZoneTable).unwrap();
    let notices = deletion_notices(
        &before,
        Deletion::Occurrence {
            rest: &rest,
            occurrence: &occurrence,
        },
    );
    assert_eq!(summary(&notices), [(Method::Cancel, bob_carol())]);
    let sent = &notices[0].object;
    assert!(sent.master().is_none());
    let cancelled = sent.overrides()[0].input();
    assert_eq!(cancelled.recurrence_id, Some(key));
    assert_eq!(cancelled.status, Some(EventStatus::Cancelled));
    assert_eq!(cancelled.sequence, 1);
}

#[test]
fn suppression_des_suivantes_envoie_la_serie_ecourtee() {
    let before = weekly(0);
    let rest = weekly(1);
    let notices = deletion_notices(&before, Deletion::Following { rest: &rest });
    assert_eq!(summary(&notices), [(Method::Request, bob_carol())]);
    assert_eq!(notices[0].object, rest);
}

#[test]
fn annulation_de_chaque_evenement() {
    let mut moved = meeting(2);
    moved.recurrence_id = Some(paris(wall(day(2025, 6, 9), 10, 0)));
    moved.start = paris(wall(day(2025, 6, 9), 14, 0));
    moved.end = Some(EventEnd::At(paris(wall(day(2025, 6, 9), 15, 0))));
    let series = CalendarObject::new(
        weekly(0).master().cloned(),
        vec![Event::new(moved, &ZoneTable).unwrap()],
    )
    .unwrap();
    let done = cancelled(&series);
    let statuses: Vec<_> = done
        .master()
        .into_iter()
        .chain(done.overrides())
        .map(|e| (e.input().status, e.input().sequence))
        .collect();
    assert_eq!(
        statuses,
        [
            (Some(EventStatus::Cancelled), 1),
            (Some(EventStatus::Cancelled), 3)
        ]
    );
}

/// Réponses de l'événement : (adresse, réponse, réponse attendue).
fn responses(event: &Event) -> Vec<(String, PartStat, bool)> {
    event
        .input()
        .attendees
        .iter()
        .map(|a| (a.address.to_string(), a.partstat, a.rsvp))
        .collect()
}

/// Réunion où Bob a accepté et Carol répondu « peut-être ».
fn answered(sequence: u32) -> EventInput {
    let mut input = meeting(sequence);
    input.attendees[1].partstat = PartStat::Accepted;
    input.attendees[1].rsvp = false;
    input.attendees[2].partstat = PartStat::Tentative;
    input
}

fn answered_weekly(sequence: u32) -> EventInput {
    let mut input = answered(sequence);
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    input
}

fn awaiting() -> Vec<(String, PartStat, bool)> {
    vec![
        ("alice@example.com".to_owned(), PartStat::Accepted, true),
        ("bob@example.org".to_owned(), PartStat::NeedsAction, true),
        ("carol@example.net".to_owned(), PartStat::NeedsAction, true),
    ]
}

fn kept() -> Vec<(String, PartStat, bool)> {
    responses(&Event::new(answered(0), &ZoneTable).unwrap())
}

#[test]
fn changement_d_horaire_prevenu_redemande_une_reponse() {
    let before = object(answered(0));
    let changes: [fn(&mut EventInput); 5] = [
        |i| {
            i.start = paris(wall(day(2025, 6, 2), 9, 0));
        },
        |i| i.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 12, 0)))),
        |i| {
            i.start = EventTime::Date(day(2025, 6, 3));
            i.end = None;
        },
        |i| {
            i.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap());
        },
        |i| i.rdates = vec![paris(wall(day(2025, 6, 9), 10, 0))],
    ];
    for change in changes {
        let mut edited = answered(1);
        change(&mut edited);
        let after = object(edited);
        let sent = rescheduled(&before, &after, &ZoneTable);
        assert_eq!(responses(sent.master().unwrap()), awaiting());
        assert_eq!(
            sent.master().unwrap().input().start,
            after.master().unwrap().input().start
        );
    }
}

#[test]
fn modification_mineure_garde_les_reponses() {
    let before = object(answered(0));
    let mut edited = answered(1);
    edited.title = "Revue budget".to_owned();
    edited.location = "Salle 2".to_owned();
    edited.description = "Ordre du jour".to_owned();
    edited.conference = "https://visio.example.com/revue".to_owned();
    let after = object(edited);
    let sent = rescheduled(&before, &after, &ZoneTable);
    assert_eq!(sent, after);
    assert_eq!(responses(sent.master().unwrap()), kept());

    // Le même horaire écrit autrement (heure UTC et durée reçues, heure de
    // Paris et fin réécrites par le dialogue) : réponses gardées.
    let mut received = answered(0);
    received.start = EventTime::Utc(wall(day(2025, 6, 2), 9, 0));
    received.end = Some(EventEnd::Duration(EventDuration::new(0, 3600).unwrap()));
    let mut edited = answered(1);
    edited.title = "Revue budget".to_owned();
    let after = object(edited);
    assert_eq!(rescheduled(&object(received), &after, &ZoneTable), after);
}

#[test]
fn occurrence_deplacee_redemande_une_reponse_pour_elle_seule() {
    let before = object(answered_weekly(0));
    let key = paris(wall(day(2025, 6, 9), 10, 0));
    let occurrence = |edit: fn(&mut EventInput)| {
        let mut input = occurrence_event(&before, &key, &ZoneTable)
            .unwrap()
            .into_input();
        edit(&mut input);
        CalendarObject::new(
            before.master().cloned(),
            vec![Event::new(input, &ZoneTable).unwrap()],
        )
        .unwrap()
    };
    // Déplacée au lendemain : elle seule attend de nouvelles réponses.
    let moved = occurrence(|i| {
        i.start = paris(wall(day(2025, 6, 10), 10, 0));
        i.end = Some(EventEnd::At(paris(wall(day(2025, 6, 10), 11, 0))));
    });
    let sent = rescheduled(&before, &moved, &ZoneTable);
    assert_eq!(responses(&sent.overrides()[0]), awaiting());
    assert_eq!(responses(sent.master().unwrap()), kept());
    // Renommée seulement : réponses gardées.
    let renamed = occurrence(|i| i.title = "Revue spéciale".to_owned());
    assert_eq!(rescheduled(&before, &renamed, &ZoneTable), renamed);
    // Une occurrence déjà modifiée, déplacée de nouveau.
    let again = {
        let mut input = moved.overrides()[0].input().clone();
        input.sequence = 1;
        input.start = paris(wall(day(2025, 6, 10), 15, 0));
        input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 10), 16, 0))));
        CalendarObject::new(
            moved.master().cloned(),
            vec![Event::new(input, &ZoneTable).unwrap()],
        )
        .unwrap()
    };
    let sent = rescheduled(&moved, &again, &ZoneTable);
    assert_eq!(responses(&sent.overrides()[0]), awaiting());
}

#[test]
fn decoupage_la_nouvelle_serie_redemande_une_reponse_si_l_horaire_change() {
    let before = object(answered_weekly(0));
    let key = paris(wall(day(2025, 6, 9), 10, 0));
    let mut cut = answered_weekly(1);
    cut.title = "Revue (fin)".to_owned();
    let cut = object(cut);
    let split = |hour: u8, title: &str| {
        let mut input = answered_weekly(0);
        input.uid = "suite@norelly".to_owned();
        input.title = title.to_owned();
        input.start = paris(wall(day(2025, 6, 9), hour, 0));
        input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 9), hour + 1, 0))));
        object(input)
    };
    let change = |split| SeriesChange {
        object: cut.clone(),
        split: Some(split),
    };
    // Les suivantes à 14 h : la nouvelle série attend des réponses, la
    // série écourtée garde les siennes.
    let sent = rescheduled_change(&before, &key, change(split(14, "Revue")), &ZoneTable);
    assert_eq!(sent.object, cut);
    assert_eq!(
        responses(sent.split.as_ref().unwrap().master().unwrap()),
        awaiting()
    );
    // Les suivantes renommées seulement : réponses gardées.
    let renamed = change(split(10, "Revue v2"));
    assert_eq!(
        rescheduled_change(&before, &key, renamed.clone(), &ZoneTable),
        renamed
    );
    // Sans découpage : la modification comparée à l'objet d'avant.
    let mut moved = answered_weekly(1);
    moved.start = paris(wall(day(2025, 6, 2), 9, 0));
    let whole = SeriesChange {
        object: object(moved),
        split: None,
    };
    let sent = rescheduled_change(&before, &key, whole, &ZoneTable);
    assert_eq!(responses(sent.object.master().unwrap()), awaiting());
}

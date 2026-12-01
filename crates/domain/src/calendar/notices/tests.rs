#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventEnd, EventInput};
use crate::calendar::itip::{Attendee, Organizer, PartStat};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use crate::calendar::series::occurrence_event;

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

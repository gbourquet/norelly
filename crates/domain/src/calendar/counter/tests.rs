#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::codec::DecodedCalendar;
use crate::calendar::event::EventDuration;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::itip::{Organizer, PartStat};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use crate::calendar::time::TimeZoneId;

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn attendee(raw: &str, partstat: PartStat) -> Attendee {
    let mut attendee = Attendee::new(address(raw));
    attendee.partstat = partstat;
    attendee
}

/// Réunion organisée par Alice (le compte), Bob et Carol invités.
fn meeting() -> EventInput {
    let mut input = EventInput::new("revue@example.com", paris(wall(day(2025, 6, 2), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.title = "Revue".to_owned();
    input.sequence = 2;
    input.organizer = Some(Organizer::new(address("alice@example.com")));
    let mut bob = attendee("Bob@Example.org", PartStat::Accepted);
    bob.name = "Bob".to_owned();
    input.attendees = vec![
        attendee("alice@example.com", PartStat::Accepted),
        bob,
        attendee("carol@example.org", PartStat::Tentative),
    ];
    input
}

fn object(input: EventInput) -> CalendarObject {
    CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()
}

/// Proposition de Bob : le même jour, de 14 h à 15 h.
fn proposal() -> EventInput {
    let mut input = meeting();
    input.start = paris(wall(day(2025, 6, 2), 14, 0));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 15, 0))));
    input.attendees = vec![attendee("bob@example.org", PartStat::Tentative)];
    input.comment = "Plutôt l'après-midi ?".to_owned();
    input
}

fn message(method: Method, input: EventInput) -> ItipMessage {
    ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(method),
        objects: vec![object(input)],
        skipped: 0,
    })
    .unwrap()
}

fn counter() -> ItipMessage {
    message(Method::Counter, proposal())
}

fn from(raw: &str) -> Vec<Correspondent> {
    vec![Correspondent::new("Bob", raw)]
}

fn own() -> Vec<EmailAddress> {
    vec![address("Alice@example.com")]
}

fn review(
    message: &ItipMessage,
    existing: Option<&CalendarObject>,
    sender: &str,
    auth: SenderAuth,
) -> Result<ReceivedCounter, CounterRefusal> {
    review_counter(message, existing, &own(), &from(sender), auth, None)
}

#[test]
fn proposition_d_un_participant_connu() {
    let existing = object(meeting());
    let received = review(
        &counter(),
        Some(&existing),
        "bob@example.org",
        SenderAuth::Pass,
    )
    .unwrap();
    assert_eq!(received.proposer.address, address("Bob@Example.org"));
    assert_eq!(received.proposer.name, "Bob");
    assert!(received.authenticated);
    assert_eq!(received.start, paris(wall(day(2025, 6, 2), 14, 0)));
    assert_eq!(
        received.end,
        Some(EventEnd::At(paris(wall(day(2025, 6, 2), 15, 0))))
    );
    assert_eq!(received.comment, "Plutôt l'après-midi ?");
    assert_eq!(received.state, CounterState::Pending);

    let unverified = review(
        &counter(),
        Some(&existing),
        "BOB@example.org",
        SenderAuth::Unknown,
    )
    .unwrap();
    assert!(!unverified.authenticated);
}

#[test]
fn proposition_d_un_inconnu_ecartee() {
    let existing = object(meeting());
    assert_eq!(
        review(
            &counter(),
            Some(&existing),
            "mallory@example.net",
            SenderAuth::Pass
        ),
        Err(CounterRefusal::UnknownSender)
    );
    assert_eq!(
        review(
            &counter(),
            Some(&existing),
            "bob@example.org",
            SenderAuth::Fail
        ),
        Err(CounterRefusal::ForgedSender)
    );
    let two = vec![
        Correspondent::new("Bob", "bob@example.org"),
        Correspondent::new("Carol", "carol@example.org"),
    ];
    assert_eq!(
        review_counter(
            &counter(),
            Some(&existing),
            &own(),
            &two,
            SenderAuth::Pass,
            None
        ),
        Err(CounterRefusal::UnknownSender)
    );
    assert_eq!(
        review(
            &counter(),
            Some(&existing),
            "pas une adresse",
            SenderAuth::Pass
        ),
        Err(CounterRefusal::UnknownSender)
    );
}

#[test]
fn proposition_hors_de_l_agenda_ou_d_un_autre_organisateur_ecartee() {
    assert_eq!(
        review(&counter(), None, "bob@example.org", SenderAuth::Pass),
        Err(CounterRefusal::NotInCalendar)
    );
    let mut theirs = meeting();
    theirs.organizer = Some(Organizer::new(address("dave@example.org")));
    assert_eq!(
        review(
            &counter(),
            Some(&object(theirs)),
            "bob@example.org",
            SenderAuth::Pass
        ),
        Err(CounterRefusal::NotOrganizer)
    );
    let mut alone = meeting();
    alone.organizer = None;
    assert_eq!(
        review(
            &counter(),
            Some(&object(alone)),
            "bob@example.org",
            SenderAuth::Pass
        ),
        Err(CounterRefusal::NotOrganizer)
    );
    let existing = object(meeting());
    assert_eq!(
        review(
            &message(Method::Reply, proposal()),
            Some(&existing),
            "bob@example.org",
            SenderAuth::Pass
        ),
        Err(CounterRefusal::NotCounter)
    );
}

#[test]
fn etat_de_la_proposition() {
    let existing = object(meeting());
    let state = |existing: &CalendarObject, decision| {
        review_counter(
            &counter(),
            Some(existing),
            &own(),
            &from("bob@example.org"),
            SenderAuth::Pass,
            decision,
        )
        .unwrap()
        .state
    };
    assert_eq!(
        state(&existing, Some(CounterDecision::Accepted)),
        CounterState::Accepted
    );
    assert_eq!(
        state(&existing, Some(CounterDecision::Declined)),
        CounterState::Declined
    );
    // La réunion a changé depuis la proposition.
    let mut newer = meeting();
    newer.sequence = 3;
    assert_eq!(state(&object(newer), None), CounterState::Outdated);
    // Une proposition plus récente que la réunion reste à traiter.
    let mut older = meeting();
    older.sequence = 1;
    assert_eq!(state(&object(older), None), CounterState::Pending);
    // Série : affichée seulement.
    let mut series = meeting();
    series.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    assert_eq!(state(&object(series), None), CounterState::Unsupported);
}

#[test]
fn decision_codee_et_relue() {
    for decision in CounterDecision::ALL {
        assert_eq!(CounterDecision::parse(decision.as_str()), Some(decision));
    }
    assert_eq!(CounterDecision::parse("maybe"), None);
}

fn pending() -> (CalendarObject, ReceivedCounter) {
    let existing = object(meeting());
    let received = review(
        &counter(),
        Some(&existing),
        "bob@example.org",
        SenderAuth::Pass,
    )
    .unwrap();
    (existing, received)
}

#[test]
fn acceptee_la_reunion_prend_l_horaire_propose() {
    let (existing, received) = pending();
    let moved = accepted_counter(&existing, &received, &ZoneTable).unwrap();
    let input = moved.master().unwrap().input();
    assert_eq!(input.uid, "revue@example.com");
    assert_eq!(input.sequence, 3);
    assert_eq!(input.start, paris(wall(day(2025, 6, 2), 14, 0)));
    assert_eq!(
        input.end,
        Some(EventEnd::At(paris(wall(day(2025, 6, 2), 15, 0))))
    );
    assert_eq!(input.title, "Revue");
    assert!(input.comment.is_empty());
    let answers: Vec<_> = input
        .attendees
        .iter()
        .map(|a| (a.address.to_string(), a.partstat, a.rsvp))
        .collect();
    assert_eq!(
        answers,
        [
            ("alice@example.com".to_owned(), PartStat::Accepted, false),
            ("Bob@example.org".to_owned(), PartStat::NeedsAction, true),
            ("carol@example.org".to_owned(), PartStat::NeedsAction, true),
        ]
    );
}

#[test]
fn proposition_sans_fin_garde_la_duree() {
    let mut with_duration = meeting();
    with_duration.end = Some(EventEnd::Duration(EventDuration::new(0, 5400).unwrap()));
    let existing = object(with_duration);
    let mut open = proposal();
    open.end = None;
    let received = review(
        &message(Method::Counter, open),
        Some(&existing),
        "bob@example.org",
        SenderAuth::Pass,
    )
    .unwrap();
    let moved = accepted_counter(&existing, &received, &ZoneTable).unwrap();
    assert_eq!(
        moved.master().unwrap().input().end,
        Some(EventEnd::Duration(EventDuration::new(0, 5400).unwrap()))
    );
}

#[test]
fn horaire_invalide_ou_proposition_traitee_refusee() {
    let (existing, mut received) = pending();
    received.start = EventTime::Zoned {
        local: wall(day(2025, 6, 2), 14, 0),
        zone: TimeZoneId::new("Mars/Olympus").unwrap(),
    };
    received.end = None;
    assert_eq!(
        accepted_counter(&existing, &received, &ZoneTable),
        Err(CounterError::Event(EventError::UnknownTimeZone))
    );
    for state in [
        CounterState::Accepted,
        CounterState::Declined,
        CounterState::Outdated,
        CounterState::Unsupported,
    ] {
        let (existing, mut received) = pending();
        received.state = state;
        assert_eq!(ensure_pending(&received), Err(CounterError::NotPending));
        assert_eq!(
            accepted_counter(&existing, &received, &ZoneTable),
            Err(CounterError::NotPending)
        );
    }
    let (_, received) = pending();
    assert_eq!(ensure_pending(&received), Ok(()));
}

#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::codec::DecodedCalendar;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{Event, EventEnd, EventInput};
use crate::calendar::itip::{Attendee, Method, Organizer, PartStat};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn attendee(raw: &str, partstat: PartStat) -> Attendee {
    let mut attendee = Attendee::new(address(raw));
    attendee.partstat = partstat;
    attendee.rsvp = true;
    attendee
}

/// Réunion organisée par Alice, avec Bob et Carol sans réponse.
fn meeting() -> EventInput {
    let mut input = EventInput::new("revue@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.title = "Revue".to_owned();
    input.sequence = 2;
    input.organizer = Some(Organizer::new(address("alice@example.com")));
    input.attendees = vec![
        attendee("bob@example.org", PartStat::NeedsAction),
        attendee("carol@example.net", PartStat::NeedsAction),
    ];
    input
}

fn event(input: EventInput) -> Event {
    Event::new(input, &ZoneTable).unwrap()
}

fn single(input: EventInput) -> CalendarObject {
    CalendarObject::single(event(input)).unwrap()
}

/// Réunion hebdomadaire, l'occurrence du 9 juin modifiée.
fn series() -> CalendarObject {
    let mut master = meeting();
    master.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    let mut moved = meeting();
    moved.recurrence_id = Some(paris(wall(day(2025, 6, 9), 10, 0)));
    moved.start = paris(wall(day(2025, 6, 9), 14, 0));
    moved.end = Some(EventEnd::At(paris(wall(day(2025, 6, 9), 15, 0))));
    CalendarObject::new(Some(event(master)), vec![event(moved)]).unwrap()
}

/// Réponse de `who` à la réunion (`recurrence` : à une occurrence).
fn reply(who: &str, partstat: PartStat, recurrence: Option<(u8, u8)>) -> ItipMessage {
    let mut input = meeting();
    input.attendees = vec![attendee(who, partstat)];
    let object = match recurrence {
        None => single(input),
        Some((d, h)) => {
            input.recurrence_id = Some(paris(wall(day(2025, 6, d), h, 0)));
            CalendarObject::new(None, vec![event(input)]).unwrap()
        }
    };
    ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Reply),
        objects: vec![object],
        skipped: 0,
    })
    .unwrap()
}

fn own() -> Vec<EmailAddress> {
    vec![address("alice@example.com")]
}

fn from(raw: &str) -> Vec<Correspondent> {
    vec![Correspondent::new("", raw)]
}

fn partstats(event: &Event) -> Vec<(String, PartStat)> {
    event
        .input()
        .attendees
        .iter()
        .map(|a| (a.address.to_string(), a.partstat))
        .collect()
}

fn bob_and_carol(bob: PartStat, carol: PartStat) -> Vec<(String, PartStat)> {
    vec![
        ("bob@example.org".to_owned(), bob),
        ("carol@example.net".to_owned(), carol),
    ]
}

#[test]
fn la_reponse_d_un_participant_connu_met_a_jour_son_etat() {
    let existing = single(meeting());
    let message = reply("bob@example.org", PartStat::Accepted, None);
    let updated = replied(
        &existing,
        &message,
        &own(),
        &from("Bob@Example.org"),
        SenderAuth::Unknown,
    )
    .unwrap();
    let master = updated.master().unwrap();
    assert_eq!(
        partstats(master),
        bob_and_carol(PartStat::Accepted, PartStat::NeedsAction)
    );
    // Le reste de l'événement ne change pas : ni SEQUENCE, ni titre.
    assert_eq!(master.input().sequence, 2);
    assert_eq!(master.input().title, "Revue");
}

#[test]
fn chaque_reponse_possible_est_reportee() {
    for partstat in [
        PartStat::Accepted,
        PartStat::Tentative,
        PartStat::Declined,
        PartStat::Delegated,
    ] {
        let updated = replied(
            &single(meeting()),
            &reply("carol@example.net", partstat, None),
            &own(),
            &from("carol@example.net"),
            SenderAuth::Pass,
        )
        .unwrap();
        assert_eq!(
            partstats(updated.master().unwrap()),
            bob_and_carol(PartStat::NeedsAction, partstat)
        );
    }
}

#[test]
fn reponse_ecartee_si_l_utilisateur_n_organise_pas() {
    let message = reply("bob@example.org", PartStat::Accepted, None);
    let others = vec![address("dave@example.com")];
    assert_eq!(
        replied(
            &single(meeting()),
            &message,
            &others,
            &from("bob@example.org"),
            SenderAuth::Pass
        ),
        None
    );
}

#[test]
fn reponse_ecartee_d_un_expediteur_qui_n_est_pas_le_participant() {
    let existing = single(meeting());
    let message = reply("bob@example.org", PartStat::Declined, None);
    for (sender, auth) in [
        (from("mallory@example.com"), SenderAuth::Unknown),
        (from("bob@example.org"), SenderAuth::Fail),
        (Vec::new(), SenderAuth::Unknown),
        (
            vec![
                Correspondent::new("", "bob@example.org"),
                Correspondent::new("", "mallory@example.com"),
            ],
            SenderAuth::Unknown,
        ),
    ] {
        assert_eq!(
            replied(&existing, &message, &own(), &sender, auth),
            None,
            "{sender:?} {auth:?}"
        );
    }
}

#[test]
fn reponse_ecartee_d_un_inconnu_de_l_evenement() {
    let message = reply("mallory@example.com", PartStat::Accepted, None);
    assert_eq!(
        replied(
            &single(meeting()),
            &message,
            &own(),
            &from("mallory@example.com"),
            SenderAuth::Pass
        ),
        None
    );
}

#[test]
fn reponse_ecartee_si_ce_n_est_pas_une_reponse() {
    let mut message = reply("bob@example.org", PartStat::Accepted, None);
    message = ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Counter),
        objects: vec![message.into_object()],
        skipped: 0,
    })
    .unwrap();
    assert_eq!(
        replied(
            &single(meeting()),
            &message,
            &own(),
            &from("bob@example.org"),
            SenderAuth::Pass
        ),
        None
    );
}

#[test]
fn reponse_identique_sans_effet() {
    let mut input = meeting();
    input.attendees[0].partstat = PartStat::Accepted;
    let message = reply("bob@example.org", PartStat::Accepted, None);
    assert_eq!(
        replied(
            &single(input),
            &message,
            &own(),
            &from("bob@example.org"),
            SenderAuth::Pass
        ),
        None
    );
}

#[test]
fn reponse_a_la_serie_vaut_pour_ses_occurrences_modifiees() {
    let message = reply("bob@example.org", PartStat::Tentative, None);
    let updated = replied(
        &series(),
        &message,
        &own(),
        &from("bob@example.org"),
        SenderAuth::Unknown,
    )
    .unwrap();
    let expected = bob_and_carol(PartStat::Tentative, PartStat::NeedsAction);
    assert_eq!(partstats(updated.master().unwrap()), expected);
    assert_eq!(partstats(&updated.overrides()[0]), expected);
}

#[test]
fn reponse_a_une_occurrence_ne_vaut_que_pour_elle() {
    let message = reply("bob@example.org", PartStat::Declined, Some((9, 10)));
    let updated = replied(
        &series(),
        &message,
        &own(),
        &from("bob@example.org"),
        SenderAuth::Unknown,
    )
    .unwrap();
    assert_eq!(
        partstats(updated.master().unwrap()),
        bob_and_carol(PartStat::NeedsAction, PartStat::NeedsAction)
    );
    assert_eq!(
        partstats(&updated.overrides()[0]),
        bob_and_carol(PartStat::Declined, PartStat::NeedsAction)
    );
}

#[test]
fn reponse_a_une_occurrence_non_modifiee_sans_effet() {
    // L'occurrence du 16 juin n'est pas une occurrence modifiée : rien
    // où reporter la réponse (la série garde la réponse de la série).
    let message = reply("bob@example.org", PartStat::Declined, Some((16, 10)));
    assert_eq!(
        replied(
            &series(),
            &message,
            &own(),
            &from("bob@example.org"),
            SenderAuth::Unknown
        ),
        None
    );
}

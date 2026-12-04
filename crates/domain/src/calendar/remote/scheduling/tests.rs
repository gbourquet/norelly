use super::*;
use crate::calendar::codec::DecodedCalendar;
use crate::calendar::event::tests::{day, paris, wall};
use crate::calendar::event::{Event, EventInput};
use crate::calendar::itip::{Attendee, Organizer};
use crate::calendar::object::CalendarObject;

fn url(raw: &str) -> DavUrl {
    DavUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

const PRINCIPAL: &str = "https://dav.example.com/principals/alice/";

fn properties(dav: &[&str]) -> SchedulingProperties {
    SchedulingProperties {
        dav: dav.iter().map(|s| (*s).to_owned()).collect(),
        inbox: Some("/inbox/alice/".into()),
        outbox: Some("/outbox/alice/".into()),
        addresses: vec![
            "mailto:Alice@Example.com".into(),
            "/principals/alice/".into(),
            "urn:uuid:1234".into(),
        ],
    }
}

fn scheduling() -> ServerScheduling {
    let principal = url(PRINCIPAL);
    ServerScheduling::from_server(
        &SecretOrigin::of(&principal),
        &principal,
        &properties(&["1, 2, access-control, calendar-access, calendar-auto-schedule"]),
    )
}

#[test]
fn server_properties_are_revalidated() {
    let found = scheduling();
    assert!(found.auto_schedule());
    assert_eq!(
        found.inbox(),
        Some(&url("https://dav.example.com/inbox/alice/"))
    );
    assert_eq!(
        found.outbox(),
        Some(&url("https://dav.example.com/outbox/alice/"))
    );
    // Seules les adresses `mailto:` sont des adresses mail.
    assert_eq!(found.addresses(), [address("Alice@Example.com")]);
}

#[test]
fn auto_schedule_is_read_from_the_dav_header() {
    let principal = url(PRINCIPAL);
    let origin = SecretOrigin::of(&principal);
    for (dav, expected) in [
        (vec!["1, 2, calendar-access"], false),
        (vec!["1, 2", "calendar-access,CALENDAR-AUTO-SCHEDULE"], true),
        (vec!["calendar-auto-schedule-extended"], false),
        (vec![], false),
    ] {
        let found = ServerScheduling::from_server(&origin, &principal, &properties(&dav));
        assert_eq!(found.auto_schedule(), expected, "{dav:?}");
    }
}

#[test]
fn cited_addresses_off_origin_are_dropped() {
    let principal = url(PRINCIPAL);
    let mut raw = properties(&["calendar-auto-schedule"]);
    raw.inbox = Some("https://evil.example.net/inbox/".into());
    raw.outbox = Some("http://dav.example.com/outbox/".into());
    let found = ServerScheduling::from_server(&SecretOrigin::of(&principal), &principal, &raw);
    assert_eq!(found.inbox(), None);
    assert_eq!(found.outbox(), None);
    // Sans boîte d'envoi, le serveur n'envoie rien pour Norelly.
    assert!(!found.sends_for(&address("alice@example.com")));
}

#[test]
fn addresses_are_bounded_and_deduplicated() {
    let principal = url(PRINCIPAL);
    let mut raw = properties(&["calendar-auto-schedule"]);
    raw.addresses = (0..100)
        .map(|i| format!("MAILTO:user{}@example.com", i % 30))
        .collect();
    let found = ServerScheduling::from_server(&SecretOrigin::of(&principal), &principal, &raw);
    assert_eq!(found.addresses().len(), MAX_SCHEDULING_ADDRESSES);
    assert_eq!(found.addresses()[0], address("user0@example.com"));
}

#[test]
fn server_sends_only_for_its_own_addresses() {
    let found = scheduling();
    assert!(found.sends_for(&address("alice@example.com")));
    assert!(!found.sends_for(&address("bob@example.com")));
    assert!(!ServerScheduling::default().sends_for(&address("alice@example.com")));
}

#[test]
fn invitations_go_through_the_server_that_sends_them() {
    let found = scheduling();
    let alice = address("alice@example.com");
    for method in [Method::Request, Method::Cancel, Method::Reply] {
        assert_eq!(
            invitation_route(method, &alice, Some(&found)),
            InvitationRoute::Server,
            "{method:?}"
        );
    }
    // Une proposition d'horaire et son refus ne passent pas par
    // l'enregistrement de l'agenda : toujours par mail.
    for method in [Method::Counter, Method::DeclineCounter, Method::Publish] {
        assert_eq!(
            invitation_route(method, &alice, Some(&found)),
            InvitationRoute::Mail,
            "{method:?}"
        );
    }
    // Agenda local, serveur qui n'envoie pas, autre adresse : par mail.
    assert_eq!(
        invitation_route(Method::Request, &alice, None),
        InvitationRoute::Mail
    );
    assert_eq!(
        invitation_route(Method::Request, &alice, Some(&ServerScheduling::default())),
        InvitationRoute::Mail
    );
    assert_eq!(
        invitation_route(Method::Request, &address("bob@example.com"), Some(&found)),
        InvitationRoute::Mail
    );
}

#[test]
fn schedule_agent_follows_the_route() {
    let found = scheduling();
    assert_eq!(
        schedule_agent_for(&address("alice@example.com"), Some(&found)),
        ScheduleAgent::Server
    );
    assert_eq!(
        schedule_agent_for(&address("bob@example.com"), Some(&found)),
        ScheduleAgent::Client
    );
    assert_eq!(
        schedule_agent_for(&address("alice@example.com"), None),
        ScheduleAgent::Client
    );
}

fn meeting(method: Method, attendees: &[&str]) -> ItipMessage {
    let mut input = EventInput::new("r-1", paris(wall(day(2026, 3, 2), 9, 0)));
    input.title = "Réunion".into();
    let mut organizer = Organizer::new(address("orga@example.com"));
    organizer.name = "Orga".into();
    input.organizer = Some(organizer);
    input.attendees = attendees
        .iter()
        .map(|a| Attendee::new(address(a)))
        .collect();
    let event = Event::from_stored(input).unwrap_or_else(|e| panic!("{e}"));
    let object = CalendarObject::single(event).unwrap_or_else(|e| panic!("{e}"));
    ItipMessage::new(DecodedCalendar {
        method: Some(method),
        objects: vec![object],
        skipped: 0,
    })
    .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn inbox_sender_is_the_organizer_or_the_replying_attendee() {
    let request = meeting(Method::Request, &["alice@example.com", "bob@example.com"]);
    assert_eq!(
        inbox_sender(&request),
        [Correspondent::new("Orga", "orga@example.com")]
    );
    let reply = meeting(Method::Reply, &["bob@example.com"]);
    assert_eq!(
        inbox_sender(&reply),
        [Correspondent::new("", "bob@example.com")]
    );
    // Une réponse de plusieurs participants n'a pas d'expéditeur sûr.
    let several = meeting(Method::Reply, &["bob@example.com", "carol@example.com"]);
    assert!(inbox_sender(&several).is_empty());
}

#[test]
fn inbox_items_are_kept_under_the_inbox() {
    let inbox = url("https://dav.example.com/inbox/alice/");
    let inside = Href::parse("/inbox/alice/abc.ics").unwrap_or_else(|e| panic!("{e}"));
    let outside = Href::parse("/calendars/alice/abc.ics").unwrap_or_else(|e| panic!("{e}"));
    assert!(in_inbox(&inbox, &inside));
    assert!(!in_inbox(&inbox, &outside));
}

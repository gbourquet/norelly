#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::codec::DecodedCalendar;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventEnd, EventInput};
use crate::calendar::itip::{Attendee, ItipMessage, Organizer, PartStat, ReceivedInvitation};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use crate::calendar::reply::ReplyComment;
use crate::calendar::time::{DateTime, TimeZoneId};
use crate::mailbox::Correspondent;
use crate::sender_auth::SenderAuth;

fn comment(raw: &str) -> ReplyComment {
    ReplyComment::new(raw).unwrap()
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn attendee(raw: &str, partstat: PartStat) -> Attendee {
    let mut attendee = Attendee::new(address(raw));
    attendee.partstat = partstat;
    attendee
}

/// Réunion d'Alice, lundi 2 juin 2025 de 10 h à 11 h, avec Bob et Carol.
fn meeting() -> EventInput {
    let mut input = EventInput::new("revue@example.com", paris(wall(day(2025, 6, 2), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.title = "Revue".to_owned();
    input.sequence = 2;
    input.organizer = Some(Organizer::new(address("alice@example.com")));
    input.attendees = vec![
        attendee("alice@example.com", PartStat::Accepted),
        attendee("Bob@Example.org", PartStat::Tentative),
        attendee("carol@example.net", PartStat::NeedsAction),
    ];
    input
}

/// La réunion reçue par Bob.
fn received(input: EventInput) -> CalendarObject {
    let event = Event::new(input, &ZoneTable).unwrap().received(
        ReceivedInvitation::new(Some(address("bob@example.org"))),
        None,
    );
    CalendarObject::single(event).unwrap()
}

fn timed(day_of_month: u8, start: u8, end: u8) -> DraftTimes {
    let paris = TimeZoneId::new("Europe/Paris").unwrap();
    DraftTimes::Timed {
        start: wall(day(2025, 6, day_of_month), start, 0),
        start_zone: paris.clone(),
        end: wall(day(2025, 6, day_of_month), end, 0),
        end_zone: paris,
    }
}

fn at(local: DateTime) -> EventTime {
    paris(local)
}

fn sent(object: &CalendarObject) -> Option<SentCounter> {
    main_event(object)
        .and_then(|e| e.input().invitation.as_ref())
        .and_then(|i| i.counter.clone())
}

#[test]
fn proposition_au_nouvel_horaire_avec_le_seul_participant_utilisateur() {
    let current = received(meeting());
    let proposal = propose_new_time(&current, &timed(5, 14, 15), &comment(""), &ZoneTable).unwrap();

    let event = main_event(&proposal.counter).unwrap().input();
    assert_eq!(event.uid, "revue@example.com");
    assert_eq!(event.sequence, 2, "SEQUENCE de l'invitation, inchangée");
    assert_eq!(event.start, at(wall(day(2025, 6, 5), 14, 0)));
    assert_eq!(
        event.end,
        Some(EventEnd::At(at(wall(day(2025, 6, 5), 15, 0))))
    );
    assert_eq!(event.title, "Revue");
    assert_eq!(
        event.organizer.as_ref().map(|o| o.address.to_string()),
        Some("alice@example.com".to_owned())
    );
    // Le seul participant est l'utilisateur, avec sa réponse : les autres
    // participants ne sont pas divulgués.
    assert_eq!(event.attendees.len(), 1);
    assert_eq!(event.attendees[0].address.to_string(), "Bob@example.org");
    assert_eq!(event.attendees[0].partstat, PartStat::Tentative);
}

#[test]
fn proposition_gardee_sur_l_invitation() {
    let current = received(meeting());
    let proposal = propose_new_time(&current, &timed(5, 14, 15), &comment(""), &ZoneTable).unwrap();

    assert_eq!(
        sent(&proposal.marked),
        Some(SentCounter {
            start: at(wall(day(2025, 6, 5), 14, 0)),
            end: at(wall(day(2025, 6, 5), 15, 0)),
            declined: false,
        })
    );
    // L'événement de l'agenda reste à l'horaire de l'organisateur, avec
    // tous ses participants.
    let kept = main_event(&proposal.marked).unwrap().input();
    assert_eq!(kept.start, at(wall(day(2025, 6, 2), 10, 0)));
    assert_eq!(kept.attendees.len(), 3);
    assert_eq!(
        kept.invitation.as_ref().unwrap().invited_as,
        Some(address("bob@example.org"))
    );
}

#[test]
fn nouvelle_proposition_remplace_la_precedente_meme_refusee() {
    let current = received(meeting());
    let first = propose_new_time(&current, &timed(5, 14, 15), &comment(""), &ZoneTable).unwrap();
    let declined = declined(
        &first.marked,
        &decline(meeting()),
        &[Correspondent::new("Alice", "alice@example.com")],
        SenderAuth::Unknown,
    )
    .unwrap();
    let second = propose_new_time(&declined, &timed(6, 9, 10), &comment(""), &ZoneTable).unwrap();
    let again = sent(&second.marked).unwrap();
    assert_eq!(again.start, at(wall(day(2025, 6, 6), 9, 0)));
    assert!(!again.declined);
}

#[test]
fn journee_entiere_proposee() {
    let current = received(meeting());
    let proposal = propose_new_time(
        &current,
        &DraftTimes::AllDay {
            first: day(2025, 6, 5),
            last: day(2025, 6, 5),
        },
        &comment(""),
        &ZoneTable,
    )
    .unwrap();
    let event = main_event(&proposal.counter).unwrap().input();
    assert_eq!(event.start, EventTime::Date(day(2025, 6, 5)));
    assert_eq!(
        event.end,
        Some(EventEnd::At(EventTime::Date(day(2025, 6, 6))))
    );
}

#[test]
fn commentaire_de_l_utilisateur_a_la_place_de_celui_de_l_organisateur() {
    let mut input = meeting();
    input.comment = "Ordre du jour joint".to_owned();
    let current = received(input);
    let with = propose_new_time(
        &current,
        &timed(5, 14, 15),
        &comment("  Jeudi m'irait mieux.\nMerci  "),
        &ZoneTable,
    )
    .unwrap();
    assert_eq!(
        main_event(&with.counter).unwrap().input().comment,
        "Jeudi m'irait mieux.\nMerci"
    );
    let without = propose_new_time(&current, &timed(5, 14, 15), &comment(" "), &ZoneTable).unwrap();
    assert_eq!(main_event(&without.counter).unwrap().input().comment, "");
    // L'événement de l'agenda garde le commentaire de l'organisateur.
    assert_eq!(
        main_event(&with.marked).unwrap().input().comment,
        "Ordre du jour joint"
    );
}

#[test]
fn serie_proposee_en_entier_regle_gardee() {
    let mut input = meeting();
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    let proposal = propose_new_time(
        &received(input),
        &timed(3, 14, 15),
        &comment(""),
        &ZoneTable,
    )
    .unwrap();
    let event = main_event(&proposal.counter).unwrap().input();
    assert_eq!(event.start, at(wall(day(2025, 6, 3), 14, 0)));
    assert!(event.rule.is_some());
}

#[test]
fn meme_horaire_refuse() {
    let current = received(meeting());
    assert_eq!(
        propose_new_time(&current, &timed(2, 10, 11), &comment(""), &ZoneTable).err(),
        Some(ProposalError::SameTime)
    );
}

#[test]
fn fin_avant_le_debut_refusee() {
    let current = received(meeting());
    assert_eq!(
        propose_new_time(&current, &timed(5, 15, 14), &comment(""), &ZoneTable).err(),
        Some(ProposalError::Event(EventError::EndBeforeStart))
    );
}

#[test]
fn proposition_reservee_a_un_participant_d_une_invitation_recue() {
    // Événement de l'utilisateur, pas une invitation reçue.
    let own = CalendarObject::single(Event::new(meeting(), &ZoneTable).unwrap()).unwrap();
    assert_eq!(
        propose_new_time(&own, &timed(5, 14, 15), &comment(""), &ZoneTable).err(),
        Some(ProposalError::NotInvited)
    );
    // Invité sans figurer parmi les participants (liste de diffusion).
    let anonymous = CalendarObject::single(
        Event::new(meeting(), &ZoneTable)
            .unwrap()
            .received(ReceivedInvitation::new(None), None),
    )
    .unwrap();
    assert_eq!(
        propose_new_time(&anonymous, &timed(5, 14, 15), &comment(""), &ZoneTable).err(),
        Some(ProposalError::NotAttendee)
    );
    // Sans organisateur.
    let mut input = meeting();
    input.organizer = None;
    assert_eq!(
        propose_new_time(
            &received(input),
            &timed(5, 14, 15),
            &comment(""),
            &ZoneTable
        )
        .err(),
        Some(ProposalError::NoOrganizer)
    );
}

#[test]
fn l_organisateur_ne_se_propose_pas_d_horaire() {
    // Invitation reçue par l'organisateur lui-même (copie d'une réunion
    // qu'il organise depuis un autre client).
    let event = Event::new(meeting(), &ZoneTable).unwrap().received(
        ReceivedInvitation::new(Some(address("alice@example.com"))),
        None,
    );
    assert_eq!(
        propose_new_time(
            &CalendarObject::single(event).unwrap(),
            &timed(5, 14, 15),
            &comment(""),
            &ZoneTable
        )
        .err(),
        Some(ProposalError::OwnMeeting)
    );
}

#[test]
fn reunion_annulee_sans_proposition() {
    let mut input = meeting();
    input.status = Some(crate::calendar::itip::EventStatus::Cancelled);
    assert_eq!(
        propose_new_time(
            &received(input),
            &timed(5, 14, 15),
            &comment(""),
            &ZoneTable
        )
        .err(),
        Some(ProposalError::Cancelled)
    );
}

// ---------------------------------------------------------------------
// Refus de la proposition (DECLINECOUNTER) reçu
// ---------------------------------------------------------------------

fn decline(input: EventInput) -> ItipMessage {
    let mut input = input;
    input.attendees = vec![attendee("bob@example.org", PartStat::Tentative)];
    ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::DeclineCounter),
        objects: vec![CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()],
        skipped: 0,
    })
    .unwrap()
}

/// Le refus `message` reçu de `from` (authentification `auth`), appliqué
/// à `current`, l'organisateur vérifié comme à la synchronisation.
fn declined(
    current: &CalendarObject,
    message: &ItipMessage,
    from: &[Correspondent],
    auth: SenderAuth,
) -> Option<CalendarObject> {
    let organizer = message
        .main_event()
        .and_then(|e| e.input().organizer.clone());
    counter_declined(
        current,
        message,
        crate::calendar::itip::check_organizer(organizer.as_ref(), from, auth),
    )
}

fn alice() -> Vec<Correspondent> {
    vec![Correspondent::new("Alice", "Alice@Example.com")]
}

fn proposed() -> CalendarObject {
    propose_new_time(
        &received(meeting()),
        &timed(5, 14, 15),
        &comment(""),
        &ZoneTable,
    )
    .unwrap()
    .marked
}

#[test]
fn refus_de_l_organisateur_marque_la_proposition() {
    for auth in [SenderAuth::Pass, SenderAuth::Unknown] {
        let updated = declined(&proposed(), &decline(meeting()), &alice(), auth).unwrap();
        let counter = sent(&updated).unwrap();
        assert!(counter.declined);
        assert_eq!(counter.start, at(wall(day(2025, 6, 5), 14, 0)));
        // Rien d'autre ne change.
        assert_eq!(
            main_event(&updated).unwrap().input().attendees,
            main_event(&proposed()).unwrap().input().attendees
        );
    }
}

#[test]
fn refus_d_un_autre_que_l_organisateur_ignore() {
    let mallory = vec![Correspondent::new("Alice", "mallory@example.com")];
    assert_eq!(
        declined(&proposed(), &decline(meeting()), &mallory, SenderAuth::Pass),
        None
    );
    assert_eq!(
        declined(&proposed(), &decline(meeting()), &alice(), SenderAuth::Fail),
        None
    );
    // L'organisateur connu est celui de l'agenda, pas celui du message.
    let mut forged = meeting();
    forged.organizer = Some(Organizer::new(address("mallory@example.com")));
    assert_eq!(
        declined(&proposed(), &decline(forged), &mallory, SenderAuth::Pass),
        None
    );
}

#[test]
fn refus_sans_proposition_envoyee_ignore() {
    assert_eq!(
        declined(
            &received(meeting()),
            &decline(meeting()),
            &alice(),
            SenderAuth::Pass
        ),
        None
    );
    let refused = declined(&proposed(), &decline(meeting()), &alice(), SenderAuth::Pass).unwrap();
    assert_eq!(
        declined(&refused, &decline(meeting()), &alice(), SenderAuth::Pass),
        None,
        "déjà refusée : rien à changer"
    );
}

#[test]
fn refus_perime_ignore() {
    let mut old = meeting();
    old.sequence = 1;
    assert_eq!(
        declined(&proposed(), &decline(old), &alice(), SenderAuth::Pass),
        None
    );
}

#[test]
fn autre_methode_ignoree() {
    let mut input = meeting();
    input.attendees = vec![attendee("bob@example.org", PartStat::Tentative)];
    let reply = ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Request),
        objects: vec![CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()],
        skipped: 0,
    })
    .unwrap();
    assert_eq!(
        declined(&proposed(), &reply, &alice(), SenderAuth::Pass),
        None
    );
}

#[test]
fn horaire_propose_presente_comme_une_saisie() {
    let paris_zone = TimeZoneId::new("Europe/Paris").unwrap();
    let timed_counter = SentCounter {
        start: at(wall(day(2025, 6, 5), 14, 0)),
        end: at(wall(day(2025, 6, 5), 15, 0)),
        declined: false,
    };
    assert_eq!(
        counter_times(&timed_counter, &paris_zone, &ZoneTable).unwrap(),
        timed(5, 14, 15)
    );
    let all_day = SentCounter {
        start: EventTime::Date(day(2025, 6, 5)),
        end: EventTime::Date(day(2025, 6, 7)),
        declined: true,
    };
    assert_eq!(
        counter_times(&all_day, &paris_zone, &ZoneTable).unwrap(),
        DraftTimes::AllDay {
            first: day(2025, 6, 5),
            last: day(2025, 6, 6),
        }
    );
}

#[test]
fn horaire_propose_invalide_refuse() {
    let paris_zone = TimeZoneId::new("Europe/Paris").unwrap();
    // Fin avant le début, dans un fuseau : refusée comme une saisie.
    let backwards = SentCounter {
        start: at(wall(day(2025, 6, 5), 15, 0)),
        end: at(wall(day(2025, 6, 5), 14, 0)),
        declined: false,
    };
    assert_eq!(
        counter_times(&backwards, &paris_zone, &ZoneTable),
        Err(EventError::EndBeforeStart)
    );
}

fn request(input: EventInput) -> ItipMessage {
    ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Request),
        objects: vec![CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()],
        skipped: 0,
    })
    .unwrap()
}

#[test]
fn mise_a_jour_mineure_garde_la_proposition_nouvelle_version_l_oublie() {
    use crate::calendar::itip::updates::updated;
    let own = [address("bob@example.org")];
    // Même SEQUENCE : la proposition attend toujours sa réponse.
    let mut minor = meeting();
    minor.location = "Salle 3".to_owned();
    let kept = updated(&proposed(), &request(minor), &own, None).unwrap();
    assert_eq!(sent(&kept), sent(&proposed()));
    // Nouvelle SEQUENCE (réunion déplacée, peut-être à l'horaire proposé) :
    // la proposition est derrière.
    let mut moved = meeting();
    moved.sequence = 3;
    let fresh = updated(&proposed(), &request(moved), &own, None).unwrap();
    assert_eq!(sent(&fresh), None);
}

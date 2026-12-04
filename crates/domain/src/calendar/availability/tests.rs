#![allow(clippy::unwrap_used)]

use super::*;
use crate::address::EmailAddress;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventEnd, EventInput, Transparency};
use crate::calendar::itip::{Attendee, ReceivedInvitation};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

fn zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap()
}

/// Instant de l'heure murale de Paris (une heure de plus que l'UTC dans
/// le fuseau d'essai), le `d` juin 2026.
fn local(d: u8, h: u8, mi: u8) -> Instant {
    zoned_instant(&ZoneTable, &zone(), wall(day(2026, 6, d), h, mi)).unwrap()
}

fn slot(start: Instant, end: Instant) -> TimeSlot {
    TimeSlot::new(start, end).unwrap()
}

fn event(edit: impl FnOnce(&mut EventInput)) -> Event {
    let mut input = EventInput::new("a@norelly", paris(wall(day(2026, 6, 1), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2026, 6, 1), 11, 0))));
    edit(&mut input);
    Event::new(input, &ZoneTable).unwrap()
}

fn length(minutes: u32) -> MeetingLength {
    MeetingLength::new(minutes).unwrap()
}

/// Du lundi 1er juin 2026, sur `days` jours.
fn window(days: u32) -> AvailabilityWindow {
    AvailabilityWindow::new(day(2026, 6, 1), days, zone(), &ZoneTable).unwrap()
}

fn long_ago() -> Instant {
    local(1, 0, 0).checked_add(-30 * 24 * HOUR).unwrap()
}

#[test]
fn periode_non_vide() {
    assert!(TimeSlot::new(local(1, 10, 0), local(1, 10, 0)).is_none());
    assert!(TimeSlot::new(local(1, 11, 0), local(1, 10, 0)).is_none());
    let s = slot(local(1, 10, 0), local(1, 11, 0));
    assert_eq!((s.start(), s.end()), (local(1, 10, 0), local(1, 11, 0)));
}

#[test]
fn evenement_occupe_par_defaut() {
    assert!(blocks_time(&event(|_| {})));
}

#[test]
fn evenement_libre_annule_ou_refuse_n_occupe_rien() {
    assert!(!blocks_time(
        &event(|e| e.transparency = Transparency::Free)
    ));
    assert!(!blocks_time(&event(|e| {
        e.status = Some(EventStatus::Cancelled);
    })));
    assert!(blocks_time(&event(|e| {
        e.status = Some(EventStatus::Tentative);
    })));
    let me = EmailAddress::parse("moi@exemple.fr").unwrap();
    let invited = |partstat: PartStat| {
        event(|e| {
            let mut attendee = Attendee::new(me.clone());
            attendee.partstat = partstat;
            e.attendees = vec![attendee];
            e.invitation = Some(ReceivedInvitation::new(Some(me.clone())));
        })
    };
    assert!(!blocks_time(&invited(PartStat::Declined)));
    assert!(blocks_time(&invited(PartStat::Accepted)));
    assert!(blocks_time(&invited(PartStat::NeedsAction)));
}

#[test]
fn occurrences_occupees_selon_leur_evenement() {
    let master = event(|_| {});
    let mut free_override = master.input().clone();
    free_override.recurrence_id = Some(paris(wall(day(2026, 6, 2), 10, 0)));
    free_override.start = paris(wall(day(2026, 6, 2), 10, 0));
    free_override.end = Some(EventEnd::At(paris(wall(day(2026, 6, 2), 11, 0))));
    free_override.transparency = Transparency::Free;
    let object = CalendarObject::new(
        Some(master),
        vec![Event::new(free_override, &ZoneTable).unwrap()],
    )
    .unwrap();
    let occurrence = |d: u8, source| Occurrence {
        recurrence_id: None,
        start: local(d, 10, 0),
        end: local(d, 11, 0),
        source,
    };
    let empty = Occurrence {
        end: local(3, 10, 0),
        ..occurrence(3, OccurrenceSource::Master)
    };
    let occurrences = [
        occurrence(1, OccurrenceSource::Master),
        occurrence(2, OccurrenceSource::Override(0)),
        empty,
        occurrence(4, OccurrenceSource::Override(7)),
    ];
    let busy = busy_periods(occurrences.iter().map(|o| (&object, o)), None);
    assert_eq!(busy, vec![slot(local(1, 10, 0), local(1, 11, 0))]);
    // La réunion modifiée n'occupe pas son propre créneau.
    let other = Some("autre@norelly");
    assert_eq!(
        busy_periods(occurrences.iter().map(|o| (&object, o)), other),
        busy
    );
    let edited = busy_periods(occurrences.iter().map(|o| (&object, o)), Some("a@norelly"));
    assert!(edited.is_empty());
}

#[test]
fn fusion_des_periodes() {
    let merged = merge_busy([
        slot(local(1, 14, 0), local(1, 15, 0)),
        slot(local(1, 9, 0), local(1, 10, 0)),
        slot(local(1, 9, 30), local(1, 10, 30)),
        slot(local(1, 10, 30), local(1, 11, 0)),
        slot(local(1, 9, 45), local(1, 9, 50)),
    ]);
    assert_eq!(
        merged,
        vec![
            slot(local(1, 9, 0), local(1, 11, 0)),
            slot(local(1, 14, 0), local(1, 15, 0)),
        ]
    );
}

#[test]
fn heures_de_travail_par_defaut() {
    let hours = WorkingHours::default();
    assert!(hours.works_on(Weekday::Monday));
    assert!(hours.works_on(Weekday::Friday));
    assert!(!hours.works_on(Weekday::Saturday));
    assert!(!hours.works_on(Weekday::Sunday));
    let nine = Time::new(9, 0, 0).unwrap();
    let six = Time::new(18, 0, 0).unwrap();
    assert_eq!(WorkingHours::new(six, nine, [true; 7]), None);
    assert_eq!(WorkingHours::new(nine, six, [false; 7]), None);
    assert!(WorkingHours::new(nine, six, [true; 7]).is_some());
}

#[test]
fn duree_bornee() {
    assert_eq!(MeetingLength::new(MIN_MEETING_MINUTES - 1), None);
    assert_eq!(MeetingLength::new(MAX_MEETING_MINUTES + 1), None);
    assert_eq!(length(30).minutes(), 30);
}

#[test]
fn jours_examines_bornes() {
    let w = window(2);
    assert_eq!(w.range().start(), local(1, 0, 0));
    assert_eq!(w.range().end(), local(3, 0, 0));
    let new = |days| AvailabilityWindow::new(day(2026, 6, 1), days, zone(), &ZoneTable);
    assert_eq!(new(0), Err(AvailabilityError::Empty));
    assert_eq!(
        new(MAX_AVAILABILITY_DAYS + 1),
        Err(AvailabilityError::TooLong)
    );
    assert!(new(MAX_AVAILABILITY_DAYS).is_ok());
    let mars = TimeZoneId::new("Mars/Olympus").unwrap();
    assert_eq!(
        AvailabilityWindow::new(day(2026, 6, 1), 1, mars, &ZoneTable),
        Err(AvailabilityError::UnknownZone)
    );
}

#[test]
fn journee_libre_pendant_les_heures_de_travail() {
    let free = free_slots(
        &window(1),
        &WorkingHours::default(),
        &[],
        long_ago(),
        length(30),
        &ZoneTable,
    )
    .unwrap();
    assert_eq!(free, vec![slot(local(1, 9, 0), local(1, 18, 0))]);
}

#[test]
fn moments_libres_entre_les_periodes_occupees() {
    let busy = [
        slot(local(1, 8, 0), local(1, 9, 30)),
        slot(local(1, 12, 0), local(1, 12, 20)),
        // Trop court entre les deux : 12 h 30 à 12 h 45.
        slot(local(1, 12, 45), local(1, 14, 0)),
        slot(local(1, 17, 0), local(1, 20, 0)),
    ];
    let free = free_slots(
        &window(1),
        &WorkingHours::default(),
        &busy,
        long_ago(),
        length(30),
        &ZoneTable,
    )
    .unwrap();
    assert_eq!(
        free,
        vec![
            slot(local(1, 9, 30), local(1, 12, 0)),
            slot(local(1, 14, 0), local(1, 17, 0)),
        ]
    );
}

#[test]
fn debut_aligne_sur_le_pas_des_creneaux() {
    let busy = [slot(local(1, 9, 0), local(1, 10, 10))];
    let free = free_slots(
        &window(1),
        &WorkingHours::default(),
        &busy,
        long_ago(),
        length(60),
        &ZoneTable,
    )
    .unwrap();
    assert_eq!(free, vec![slot(local(1, 10, 30), local(1, 18, 0))]);
}

#[test]
fn rien_dans_le_passe() {
    let free = free_slots(
        &window(2),
        &WorkingHours::default(),
        &[],
        local(1, 17, 10),
        length(60),
        &ZoneTable,
    )
    .unwrap();
    assert_eq!(free, vec![slot(local(2, 9, 0), local(2, 18, 0))]);
    let late = free_slots(
        &window(1),
        &WorkingHours::default(),
        &[],
        local(1, 16, 10),
        length(60),
        &ZoneTable,
    )
    .unwrap();
    assert_eq!(late, vec![slot(local(1, 16, 30), local(1, 18, 0))]);
}

#[test]
fn fin_de_semaine_ignoree() {
    // Du lundi 1er au dimanche 7 juin 2026 : cinq jours ouvrés.
    let free = free_slots(
        &window(7),
        &WorkingHours::default(),
        &[],
        long_ago(),
        length(30),
        &ZoneTable,
    )
    .unwrap();
    let days: Vec<Instant> = free.iter().map(|s| s.start()).collect();
    assert_eq!(
        days,
        vec![
            local(1, 9, 0),
            local(2, 9, 0),
            local(3, 9, 0),
            local(4, 9, 0),
            local(5, 9, 0)
        ]
    );
}

#[test]
fn journee_occupee_sans_moment_libre() {
    let busy = [slot(local(1, 0, 0), local(2, 0, 0))];
    let free = free_slots(
        &window(1),
        &WorkingHours::default(),
        &busy,
        long_ago(),
        length(30),
        &ZoneTable,
    )
    .unwrap();
    assert!(free.is_empty());
}

#[test]
fn nombre_de_moments_libres_borne() {
    // Une demi-heure libre sur deux, tous les jours, 24 heures sur 24.
    let hours =
        WorkingHours::new(Time::MIDNIGHT, Time::new(23, 59, 0).unwrap(), [true; 7]).unwrap();
    let busy: Vec<TimeSlot> = (0..31 * 24)
        .map(|h| {
            let start = local(1, 0, 30).checked_add(h * HOUR).unwrap();
            slot(start, start.checked_add(30 * MINUTE).unwrap())
        })
        .collect();
    let free = free_slots(
        &window(31),
        &hours,
        &busy,
        long_ago(),
        length(30),
        &ZoneTable,
    )
    .unwrap();
    assert_eq!(free.len(), MAX_FREE_SLOTS);
}

#[test]
fn creneaux_proposes_au_debut_de_chaque_moment_libre() {
    let free = [
        slot(local(1, 9, 0), local(1, 9, 30)),
        slot(local(1, 10, 0), local(1, 12, 0)),
        slot(local(2, 9, 0), local(2, 18, 0)),
    ];
    assert_eq!(
        suggest_slots(&free, length(60), 5),
        vec![
            slot(local(1, 10, 0), local(1, 11, 0)),
            slot(local(2, 9, 0), local(2, 10, 0)),
        ]
    );
    assert_eq!(suggest_slots(&free, length(60), 1).len(), 1);
}

#[test]
fn nombre_de_creneaux_borne() {
    let free: Vec<TimeSlot> = (1..=20)
        .map(|d| slot(local(d, 9, 0), local(d, 18, 0)))
        .collect();
    assert_eq!(suggest_slots(&free, length(30), 100).len(), MAX_SUGGESTIONS);
}

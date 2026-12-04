#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{Event, EventEnd, EventError, EventInput};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

/// Instant de référence : 2 juin 2025 à 8 h UTC (10 h à Paris).
fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(1_748_851_200 + seconds).unwrap()
}

fn calendar() -> CalendarId {
    CalendarId::new(3).unwrap()
}

fn relative(anchor: ReminderAnchor, offset_seconds: i64) -> Reminder {
    Reminder::new(ReminderTrigger::Relative {
        anchor,
        offset_seconds,
    })
    .unwrap()
}

fn meeting(uid: &str, reminders: Vec<Reminder>) -> EventInput {
    let mut input = EventInput::new(uid, paris(wall(day(2025, 6, 2), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.reminders = reminders;
    input
}

fn single(reminders: Vec<Reminder>) -> CalendarObject {
    CalendarObject::single(Event::new(meeting("r@norelly", reminders), &ZoneTable).unwrap())
        .unwrap()
}

fn occurrence(start: i64, end: i64) -> Occurrence {
    Occurrence {
        recurrence_id: None,
        start: at(start),
        end: at(end),
        source: OccurrenceSource::Master,
    }
}

fn series_occurrence(start: i64, source: OccurrenceSource) -> Occurrence {
    Occurrence {
        recurrence_id: Some(paris(wall(day(2025, 6, 2), 10, 0))),
        start: at(start),
        end: at(start + HOUR),
        source,
    }
}

fn key(start: i64) -> ReminderKey {
    ReminderKey {
        source: ReminderSource::Calendar(calendar()),
        uid: "r@norelly".to_owned(),
        occurrence_start: at(start),
    }
}

#[test]
fn rappel_borne_a_quatre_semaines() {
    let max = MAX_REMINDER_OFFSET_SECONDS;
    assert!(
        Reminder::new(ReminderTrigger::Relative {
            anchor: ReminderAnchor::Start,
            offset_seconds: -max,
        })
        .is_ok()
    );
    assert!(
        Reminder::new(ReminderTrigger::Relative {
            anchor: ReminderAnchor::End,
            offset_seconds: max,
        })
        .is_ok()
    );
    for offset_seconds in [-max - 1, max + 1] {
        assert_eq!(
            Reminder::new(ReminderTrigger::Relative {
                anchor: ReminderAnchor::Start,
                offset_seconds,
            }),
            Err(ReminderError::OffsetTooLarge)
        );
    }
    assert!(Reminder::new(ReminderTrigger::Absolute(at(0))).is_ok());
    assert_eq!(
        Reminder::before_start(10).unwrap().trigger(),
        ReminderTrigger::Relative {
            anchor: ReminderAnchor::Start,
            offset_seconds: -600,
        }
    );
    assert_eq!(
        Reminder::before_start(28 * 24 * 60 + 1),
        Err(ReminderError::OffsetTooLarge)
    );
}

#[test]
fn echeance_selon_le_declencheur() {
    let (start, end) = (at(0), at(HOUR));
    let before = relative(ReminderAnchor::Start, -10 * MINUTE);
    assert_eq!(before.fire_at(start, end, false), Some(at(-10 * MINUTE)));
    assert_eq!(before.fire_at(start, end, true), Some(at(-10 * MINUTE)));
    let after_end = relative(ReminderAnchor::End, 5 * MINUTE);
    assert_eq!(
        after_end.fire_at(start, end, false),
        Some(at(HOUR + 5 * MINUTE))
    );
    // Fin avant le début (durée nulle) : rapportée au début.
    assert_eq!(after_end.fire_at(start, start, false), Some(at(5 * MINUTE)));

    let fixed = Reminder::new(ReminderTrigger::Absolute(at(-2 * HOUR))).unwrap();
    assert_eq!(fixed.fire_at(start, end, false), Some(at(-2 * HOUR)));
    // Pas à chaque occurrence d'une série.
    assert_eq!(fixed.fire_at(start, end, true), None);
    // Trop loin de l'événement : ignoré.
    let far = Reminder::new(ReminderTrigger::Absolute(at(
        -MAX_REMINDER_OFFSET_SECONDS - 1
    )))
    .unwrap();
    assert_eq!(far.fire_at(start, end, false), None);
    // Hors des années représentables : aucune échéance.
    assert_eq!(
        relative(ReminderAnchor::Start, -HOUR).fire_at(Instant::MIN, Instant::MIN, false),
        None
    );
}

#[test]
fn evenement_borne_en_nombre_de_rappels() {
    let reminders = |n: usize| {
        (0..n)
            .map(|i| relative(ReminderAnchor::Start, -(i as i64) * MINUTE))
            .collect()
    };
    assert!(Event::new(meeting("a", reminders(MAX_REMINDERS_PER_EVENT)), &ZoneTable).is_ok());
    assert_eq!(
        Event::new(
            meeting("a", reminders(MAX_REMINDERS_PER_EVENT + 1)),
            &ZoneTable
        ),
        Err(EventError::TooManyReminders)
    );
    assert_eq!(
        Event::from_stored(meeting("a", reminders(MAX_REMINDERS_PER_EVENT + 1))),
        Err(EventError::TooManyReminders)
    );
}

#[test]
fn rappels_dus_un_par_occurrence() {
    let object = single(vec![
        relative(ReminderAnchor::Start, -SECONDS_PER_DAY),
        relative(ReminderAnchor::Start, -10 * MINUTE),
    ]);
    let occurrences = [occurrence(0, HOUR)];
    // Les deux échéances dans la fenêtre : la plus tardive seule.
    assert_eq!(
        due_reminders(
            calendar(),
            &object,
            &occurrences,
            at(-2 * SECONDS_PER_DAY),
            at(0)
        ),
        vec![DueReminder {
            key: key(0),
            fire_at: at(-10 * MINUTE),
        }]
    );
    // Fenêtre ]après, jusqu'à] : bornes exclue puis comprise.
    assert_eq!(
        due_reminders(calendar(), &object, &occurrences, at(-10 * MINUTE), at(0)),
        vec![]
    );
    assert_eq!(
        due_reminders(
            calendar(),
            &object,
            &occurrences,
            at(-SECONDS_PER_DAY - 1),
            at(-SECONDS_PER_DAY)
        ),
        vec![DueReminder {
            key: key(0),
            fire_at: at(-SECONDS_PER_DAY),
        }]
    );
    // Sans rappel : rien.
    assert_eq!(
        due_reminders(
            calendar(),
            &single(vec![]),
            &occurrences,
            at(-HOUR),
            at(HOUR)
        ),
        vec![]
    );
}

fn weekly(reminders: Vec<Reminder>, moved: Vec<Reminder>) -> CalendarObject {
    let mut master = meeting("r@norelly", reminders);
    master.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    let mut exception = meeting("r@norelly", moved);
    exception.recurrence_id = Some(paris(wall(day(2025, 6, 9), 10, 0)));
    exception.start = paris(wall(day(2025, 6, 10), 14, 0));
    exception.end = Some(EventEnd::At(paris(wall(day(2025, 6, 10), 15, 0))));
    CalendarObject::new(
        Some(Event::new(master, &ZoneTable).unwrap()),
        vec![Event::new(exception, &ZoneTable).unwrap()],
    )
    .unwrap()
}

#[test]
fn series_et_occurrences_modifiees() {
    let week = 7 * SECONDS_PER_DAY;
    let fixed = Reminder::new(ReminderTrigger::Absolute(at(-HOUR))).unwrap();
    let object = weekly(
        vec![relative(ReminderAnchor::Start, -15 * MINUTE), fixed],
        vec![relative(ReminderAnchor::Start, -5 * MINUTE)],
    );
    let occurrences = [
        series_occurrence(0, OccurrenceSource::Master),
        series_occurrence(week, OccurrenceSource::Override(0)),
        series_occurrence(2 * week, OccurrenceSource::Master),
    ];
    let due = due_reminders(
        calendar(),
        &object,
        &occurrences,
        at(-2 * HOUR),
        at(3 * week),
    );
    // Instant fixé ignoré pour la série ; l'occurrence modifiée a ses
    // propres rappels.
    assert_eq!(
        due,
        vec![
            DueReminder {
                key: key(0),
                fire_at: at(-15 * MINUTE),
            },
            DueReminder {
                key: key(week),
                fire_at: at(week - 5 * MINUTE),
            },
            DueReminder {
                key: key(2 * week),
                fire_at: at(2 * week - 15 * MINUTE),
            },
        ]
    );
    assert_eq!(
        next_reminder(&object, &occurrences, at(0)),
        Some(at(week - 5 * MINUTE))
    );
    assert_eq!(
        next_reminder(&object, &occurrences, at(-HOUR)),
        Some(at(-15 * MINUTE))
    );
    assert_eq!(next_reminder(&object, &occurrences, at(3 * week)), None);
    // Occurrence modifiée dont la série n'est pas là : ses rappels.
    let orphan = [series_occurrence(0, OccurrenceSource::Override(5))];
    assert_eq!(next_reminder(&object, &orphan, at(-HOUR)), None);
}

#[test]
fn periode_parcourue_elargie() {
    let range = reminder_scan_range(at(0), at(HOUR)).unwrap();
    assert_eq!(range.start(), at(-MAX_REMINDER_OFFSET_SECONDS));
    assert_eq!(range.end(), at(HOUR + MAX_REMINDER_OFFSET_SECONDS + 1));
    // Une semaine de rattrapage reste développable.
    assert!(reminder_scan_range(at(-MAX_MISSED_REMINDER_AGE_SECONDS), at(0)).is_ok());
    assert!(reminder_scan_range(at(0), at(400 * SECONDS_PER_DAY)).is_err());
}

#[test]
fn rattrapage_depuis_le_dernier_passage() {
    let now = at(0);
    assert_eq!(catch_up_from(None, now), now);
    assert_eq!(catch_up_from(Some(at(-HOUR)), now), at(-HOUR));
    // Pas plus d'une semaine en arrière.
    assert_eq!(
        catch_up_from(Some(at(-30 * SECONDS_PER_DAY)), now),
        at(-MAX_MISSED_REMINDER_AGE_SECONDS)
    );
    // Horloge revenue en arrière : rien de manqué.
    assert_eq!(catch_up_from(Some(at(HOUR)), now), now);
}

fn pending(start: i64, fire_at: i64, snoozed_until: Option<i64>) -> PendingReminder {
    PendingReminder {
        key: key(start),
        fire_at: at(fire_at),
        snoozed_until: snoozed_until.map(at),
    }
}

#[test]
fn report_et_reveil() {
    let reminder = pending(0, -10 * MINUTE, Some(5 * MINUTE));
    assert!(!reminder.is_active(at(0)));
    assert!(reminder.is_active(at(5 * MINUTE)));
    assert!(pending(0, -10 * MINUTE, None).is_active(at(0)));
    assert!(reminder.woke_between(at(0), at(5 * MINUTE)));
    assert!(!reminder.woke_between(at(5 * MINUTE), at(HOUR)));
    assert!(!pending(0, 0, None).woke_between(at(-HOUR), at(HOUR)));

    assert_eq!(
        SnoozeDelay::minutes(0),
        Err(ReminderError::SnoozeOutOfRange)
    );
    assert_eq!(
        SnoozeDelay::minutes(MAX_SNOOZE_MINUTES + 1),
        Err(ReminderError::SnoozeOutOfRange)
    );
    assert_eq!(
        SnoozeDelay::minutes(10).unwrap().until(at(0)),
        at(10 * MINUTE)
    );
    assert!(SnoozeDelay::minutes(MAX_SNOOZE_MINUTES).is_ok());
}

#[test]
fn presentation_sans_avalanche() {
    let now = at(0);
    let list = vec![
        pending(HOUR, -HOUR, None),
        // Reporté, pas encore échu.
        pending(2 * HOUR, -2 * HOUR, Some(HOUR)),
        // Report échu.
        pending(3 * HOUR, -3 * HOUR, Some(-MINUTE)),
        // Trop ancien.
        pending(4 * HOUR, -MAX_MISSED_REMINDER_AGE_SECONDS - 1, None),
        // Doublon de la même occurrence : le plus tardif gardé.
        pending(HOUR, -2 * HOUR, None),
    ];
    assert_eq!(
        presented(list, now),
        PresentedReminders {
            reminders: vec![
                pending(HOUR, -HOUR, None),
                pending(3 * HOUR, -3 * HOUR, Some(-MINUTE))
            ],
            omitted: 0,
        }
    );

    let many: Vec<PendingReminder> = (0..MAX_PRESENTED_REMINDERS as i64 + 7)
        .map(|i| pending(i * HOUR, -i * MINUTE, None))
        .collect();
    let shown = presented(many, now);
    assert_eq!(shown.reminders.len(), MAX_PRESENTED_REMINDERS);
    assert_eq!(shown.omitted, 7);
    // Les plus récents d'abord.
    assert_eq!(shown.reminders[0], pending(0, 0, None));
    assert_eq!(
        shown.reminders[MAX_PRESENTED_REMINDERS - 1].fire_at,
        at(-(MAX_PRESENTED_REMINDERS as i64 - 1) * MINUTE)
    );
}

#[test]
fn prochain_reveil() {
    let now = at(0);
    let horizon = at(REMINDER_LOOKAHEAD_SECONDS);
    assert_eq!(next_wake(now, []), horizon);
    assert_eq!(next_wake(now, [at(-MINUTE), at(0)]), horizon);
    assert_eq!(
        next_wake(now, [at(2 * HOUR), at(HOUR), at(-HOUR)]),
        at(HOUR)
    );
    assert_eq!(
        next_wake(now, [at(2 * REMINDER_LOOKAHEAD_SECONDS)]),
        horizon
    );
}

#[test]
fn notifications_separees_jusqu_au_plafond() {
    assert_eq!(reminder_notifications(Vec::<u8>::new()), vec![]);
    let three: Vec<u8> = (1..=3).collect();
    assert_eq!(
        reminder_notifications(three),
        vec![
            ReminderNotification::Single(1),
            ReminderNotification::Single(2),
            ReminderNotification::Single(3),
        ]
    );
}

#[test]
fn au_dela_du_plafond_une_seule_notification() {
    let four: Vec<u8> = (1..=4).collect();
    assert_eq!(
        reminder_notifications(four),
        vec![ReminderNotification::Group { first: 1, count: 4 }]
    );
    let many: Vec<usize> = (0..MAX_PRESENTED_REMINDERS * 4).collect();
    assert_eq!(
        reminder_notifications(many),
        vec![ReminderNotification::Group {
            first: 0,
            count: MAX_PRESENTED_REMINDERS * 4
        }]
    );
}

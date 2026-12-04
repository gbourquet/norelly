//! Rappels d'un événement (`VALARM` `ACTION:DISPLAY`, RFC 5545 § 3.6.6)
//! et leurs échéances (ADR-018). Les rappels d'une tâche suivent les mêmes
//! règles ([`crate::tasks::agenda`]) : un passage les cherche avec ceux des
//! événements, ils sont présentés, reportés et ignorés de même.
//!
//! Un rappel se déclenche à un décalage du début ou de la fin de chaque
//! occurrence, ou à un instant fixé. Le domaine calcule, pour des
//! occurrences fournies (séries comprises, développées par le port
//! [`crate::ports::RecurrenceExpander`]), les rappels dus entre deux
//! instants et la prochaine échéance ; il décide ce qui est présenté
//! (rappels manqués regroupés, plafonnés, trop anciens écartés) et la fin
//! d'un report. L'instant courant est toujours reçu en paramètre.
//!
//! Les rappels ne sonnent que si Norelly tourne : au lancement, ceux
//! manqués depuis le dernier passage sont présentés ensemble, une entrée
//! par occurrence, sans avalanche de notifications.

use super::agenda::CalendarId;
use super::expansion::{ExpansionRange, ExpansionRangeError, Occurrence, OccurrenceSource};
use super::object::CalendarObject;
use super::time::{Instant, SECONDS_PER_DAY};
use crate::tasks::page::TaskId;

/// Rappels au plus par événement.
pub const MAX_REMINDERS_PER_EVENT: usize = 10;
/// Décalage maximal d'un rappel par rapport à son événement (quatre
/// semaines), en secondes.
pub const MAX_REMINDER_OFFSET_SECONDS: i64 = 28 * SECONDS_PER_DAY;
/// Âge au-delà duquel un rappel manqué n'est plus présenté (une semaine),
/// en secondes.
pub const MAX_MISSED_REMINDER_AGE_SECONDS: i64 = 7 * SECONDS_PER_DAY;
/// Rappels présentés au plus à la fois ; les plus anciens au-delà sont
/// comptés, pas listés.
pub const MAX_PRESENTED_REMINDERS: usize = 50;
/// Horizon de la recherche de la prochaine échéance (un jour), en
/// secondes : sans échéance d'ici là, le planificateur se réveille à
/// l'horizon pour chercher de nouveau.
pub const REMINDER_LOOKAHEAD_SECONDS: i64 = SECONDS_PER_DAY;
/// Report maximal d'un rappel (une semaine), en minutes.
pub const MAX_SNOOZE_MINUTES: u32 = 7 * 24 * 60;
/// Notifications séparées au plus pour des rappels arrivés ensemble ; au
/// delà, une seule notification les regroupe.
pub const MAX_SEPARATE_NOTIFICATIONS: usize = 3;

/// Ce à quoi un décalage se rapporte (`RELATED`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ReminderAnchor {
    /// Début de l'occurrence (valeur par défaut).
    #[default]
    Start,
    /// Fin de l'occurrence.
    End,
}

/// Déclencheur d'un rappel (`TRIGGER`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReminderTrigger {
    /// Décalage en secondes du début ou de la fin : négatif avant, positif
    /// après.
    Relative {
        anchor: ReminderAnchor,
        offset_seconds: i64,
    },
    /// Instant fixé (`VALUE=DATE-TIME`, UTC).
    Absolute(Instant),
}

/// Rappel refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReminderError {
    #[error("décalage d'un rappel de plus de {MAX_REMINDER_OFFSET_SECONDS} secondes")]
    OffsetTooLarge,
    #[error("report hors de 1 à {MAX_SNOOZE_MINUTES} minutes")]
    SnoozeOutOfRange,
}

/// Rappel validé d'un événement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reminder(ReminderTrigger);

impl Reminder {
    /// Rappel validé : un décalage d'au plus
    /// [`MAX_REMINDER_OFFSET_SECONDS`], avant ou après.
    pub fn new(trigger: ReminderTrigger) -> Result<Self, ReminderError> {
        if let ReminderTrigger::Relative { offset_seconds, .. } = trigger
            && offset_seconds.abs() > MAX_REMINDER_OFFSET_SECONDS
        {
            return Err(ReminderError::OffsetTooLarge);
        }
        Ok(Self(trigger))
    }

    /// Rappel `minutes` minutes avant le début.
    pub fn before_start(minutes: u32) -> Result<Self, ReminderError> {
        Self::new(ReminderTrigger::Relative {
            anchor: ReminderAnchor::Start,
            offset_seconds: -i64::from(minutes) * 60,
        })
    }

    #[must_use]
    pub const fn trigger(&self) -> ReminderTrigger {
        self.0
    }

    /// Échéance du rappel pour une occurrence de `start` à `end`. Un
    /// instant fixé ne vaut que pour un événement qui ne se répète pas
    /// (ou une occurrence modifiée) : pas pour chaque occurrence d'une
    /// série (`in_series`). Un instant fixé à plus de
    /// [`MAX_REMINDER_OFFSET_SECONDS`] du début est ignoré (il ne serait
    /// pas retrouvé par la recherche des échéances).
    #[must_use]
    pub fn fire_at(&self, start: Instant, end: Instant, in_series: bool) -> Option<Instant> {
        match self.0 {
            ReminderTrigger::Relative {
                anchor,
                offset_seconds,
            } => {
                let base = match anchor {
                    ReminderAnchor::Start => start,
                    ReminderAnchor::End => end.max(start),
                };
                base.checked_add(offset_seconds)
            }
            ReminderTrigger::Absolute(at) => {
                let far =
                    (at.unix_seconds() - start.unix_seconds()).abs() > MAX_REMINDER_OFFSET_SECONDS;
                (!in_series && !far).then_some(at)
            }
        }
    }
}

/// Ce qui porte un rappel : un événement d'un agenda, ou une tâche
/// ([`crate::tasks::agenda`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReminderSource {
    /// Événement de cet agenda.
    Calendar(CalendarId),
    /// Cette tâche.
    Task(TaskId),
}

/// Une occurrence d'un événement, ou l'échéance d'une tâche, désignée pour
/// ses rappels : ce qui la porte, son `UID` et son début (l'échéance d'une
/// tâche).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReminderKey {
    pub source: ReminderSource,
    pub uid: String,
    pub occurrence_start: Instant,
}

/// Rappel dû pour une occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReminder {
    pub key: ReminderKey,
    pub fire_at: Instant,
}

/// Échéances des rappels d'une occurrence de `object`, celles de
/// l'événement qui la porte (la série, ou l'occurrence modifiée).
fn occurrence_fire_times<'a>(
    object: &'a CalendarObject,
    occurrence: &'a Occurrence,
) -> impl Iterator<Item = Instant> + 'a {
    let (event, in_series) = match occurrence.source {
        OccurrenceSource::Master => (object.master(), occurrence.recurrence_id.is_some()),
        OccurrenceSource::Override(rank) => (object.overrides().get(rank), false),
    };
    event
        .into_iter()
        .flat_map(|event| event.input().reminders.iter())
        .filter_map(move |reminder| reminder.fire_at(occurrence.start, occurrence.end, in_series))
}

/// Rappels de `object` (agenda `calendar`) dus dans `]after, until]` pour
/// ses `occurrences` : une entrée par occurrence, la plus tardive de ses
/// échéances (le rappel « 10 minutes avant » remplace celui « la
/// veille »).
#[must_use]
pub fn due_reminders(
    calendar: CalendarId,
    object: &CalendarObject,
    occurrences: &[Occurrence],
    after: Instant,
    until: Instant,
) -> Vec<DueReminder> {
    occurrences
        .iter()
        .filter_map(|occurrence| {
            let fire_at = occurrence_fire_times(object, occurrence)
                .filter(|at| *at > after && *at <= until)
                .max()?;
            Some(DueReminder {
                key: ReminderKey {
                    source: ReminderSource::Calendar(calendar),
                    uid: object.uid().to_owned(),
                    occurrence_start: occurrence.start,
                },
                fire_at,
            })
        })
        .collect()
}

/// Prochaine échéance d'un rappel de `object` après `after` pour ses
/// `occurrences`.
#[must_use]
pub fn next_reminder(
    object: &CalendarObject,
    occurrences: &[Occurrence],
    after: Instant,
) -> Option<Instant> {
    occurrences
        .iter()
        .flat_map(|occurrence| occurrence_fire_times(object, occurrence))
        .filter(|at| *at > after)
        .min()
}

/// Période à développer pour trouver les rappels dus dans `]after,
/// until]` : élargie de [`MAX_REMINDER_OFFSET_SECONDS`] de chaque côté,
/// puisqu'un rappel précède ou suit son occurrence d'au plus autant.
pub fn reminder_scan_range(
    after: Instant,
    until: Instant,
) -> Result<ExpansionRange, ExpansionRangeError> {
    let margin = MAX_REMINDER_OFFSET_SECONDS;
    let start = Instant::saturating_from_unix_seconds(after.unix_seconds().saturating_sub(margin));
    let end = Instant::saturating_from_unix_seconds(
        until
            .unix_seconds()
            .saturating_add(margin)
            .saturating_add(1),
    );
    ExpansionRange::new(start, end)
}

/// Début du rattrapage des rappels à l'instant `now` : le dernier passage
/// (`watermark`), sans remonter plus de
/// [`MAX_MISSED_REMINDER_AGE_SECONDS`] ; au premier lancement (aucun
/// passage) ou si l'horloge est revenue en arrière, `now` : rien de
/// manqué.
#[must_use]
pub fn catch_up_from(watermark: Option<Instant>, now: Instant) -> Instant {
    let oldest = oldest_presented(now);
    match watermark {
        Some(mark) if mark <= now => mark.max(oldest),
        _ => now,
    }
}

/// Instant le plus ancien d'un rappel encore présenté à l'instant `now`.
#[must_use]
pub fn oldest_presented(now: Instant) -> Instant {
    Instant::saturating_from_unix_seconds(
        now.unix_seconds()
            .saturating_sub(MAX_MISSED_REMINDER_AGE_SECONDS),
    )
}

/// Rappel dû, enregistré tant qu'il n'est pas acquitté : présenté, ou
/// reporté jusqu'à `snoozed_until`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReminder {
    pub key: ReminderKey,
    pub fire_at: Instant,
    pub snoozed_until: Option<Instant>,
}

impl PendingReminder {
    /// À présenter à l'instant `now` : pas reporté, ou report échu.
    #[must_use]
    pub fn is_active(&self, now: Instant) -> bool {
        self.snoozed_until.is_none_or(|until| until <= now)
    }

    /// Le report a pris fin dans `]after, until]` : le rappel sonne de
    /// nouveau.
    #[must_use]
    pub fn woke_between(&self, after: Instant, until: Instant) -> bool {
        self.snoozed_until
            .is_some_and(|at| at > after && at <= until)
    }
}

/// Rappels présentés à l'utilisateur, et ceux comptés sans être listés.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresentedReminders {
    /// Les plus récents d'abord.
    pub reminders: Vec<PendingReminder>,
    /// Rappels actifs au-delà de [`MAX_PRESENTED_REMINDERS`].
    pub omitted: usize,
}

/// Rappels à présenter à l'instant `now` : actifs, pas plus vieux que
/// [`MAX_MISSED_REMINDER_AGE_SECONDS`], une entrée par occurrence (la plus
/// tardive), les plus récents d'abord, au plus
/// [`MAX_PRESENTED_REMINDERS`].
#[must_use]
pub fn presented(pending: Vec<PendingReminder>, now: Instant) -> PresentedReminders {
    let oldest = oldest_presented(now);
    let mut active: Vec<PendingReminder> = pending
        .into_iter()
        .filter(|p| p.is_active(now) && p.fire_at >= oldest)
        .collect();
    active.sort_by(|a, b| b.fire_at.cmp(&a.fire_at).then_with(|| a.key.cmp(&b.key)));
    let mut unique: Vec<PendingReminder> = Vec::with_capacity(active.len());
    for reminder in active {
        if unique.iter().all(|kept| kept.key != reminder.key) {
            unique.push(reminder);
        }
    }
    let omitted = unique.len().saturating_sub(MAX_PRESENTED_REMINDERS);
    unique.truncate(MAX_PRESENTED_REMINDERS);
    PresentedReminders {
        reminders: unique,
        omitted,
    }
}

/// Report d'un rappel, de 1 à [`MAX_SNOOZE_MINUTES`] minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnoozeDelay(u32);

impl SnoozeDelay {
    pub fn minutes(minutes: u32) -> Result<Self, ReminderError> {
        if (1..=MAX_SNOOZE_MINUTES).contains(&minutes) {
            Ok(Self(minutes))
        } else {
            Err(ReminderError::SnoozeOutOfRange)
        }
    }

    /// Fin du report demandé à l'instant `now`.
    #[must_use]
    pub fn until(self, now: Instant) -> Instant {
        Instant::saturating_from_unix_seconds(
            now.unix_seconds().saturating_add(i64::from(self.0) * 60),
        )
    }
}

/// Prochain réveil du planificateur à l'instant `now` : la plus proche
/// des échéances `candidates` après `now` (rappels, fins de report), au
/// plus tard à l'horizon [`REMINDER_LOOKAHEAD_SECONDS`].
#[must_use]
pub fn next_wake(now: Instant, candidates: impl IntoIterator<Item = Instant>) -> Instant {
    let horizon = Instant::saturating_from_unix_seconds(
        now.unix_seconds()
            .saturating_add(REMINDER_LOOKAHEAD_SECONDS),
    );
    candidates
        .into_iter()
        .filter(|at| *at > now)
        .fold(horizon, Instant::min)
}

/// Une notification de rappels arrivés ensemble.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReminderNotification<T> {
    /// Un rappel, notifié seul.
    Single(T),
    /// Plusieurs rappels regroupés : le premier, et leur nombre total.
    Group { first: T, count: usize },
}

/// Notifications des rappels `fresh` arrivés ensemble (dans l'ordre
/// reçu) : une par rappel jusqu'à [`MAX_SEPARATE_NOTIFICATIONS`], une
/// seule au-delà, pour éviter une avalanche ; aucune s'il n'y en a pas.
#[must_use]
pub fn reminder_notifications<T>(fresh: Vec<T>) -> Vec<ReminderNotification<T>> {
    let count = fresh.len();
    if count <= MAX_SEPARATE_NOTIFICATIONS {
        return fresh
            .into_iter()
            .map(ReminderNotification::Single)
            .collect();
    }
    fresh
        .into_iter()
        .next()
        .map(|first| ReminderNotification::Group { first, count })
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests;

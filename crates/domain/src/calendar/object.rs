//! Objet d'agenda : un événement, ou une série et ses occurrences
//! modifiées, qui partagent le même `UID` (la ressource d'un serveur
//! CalDAV, RFC 4791 § 4.1).

use std::collections::HashSet;

use super::event::{Event, EventTime};

/// Occurrences modifiées (`RECURRENCE-ID`) au plus par série.
pub const MAX_OVERRIDES: usize = 1000;

/// Objet refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalendarObjectError {
    #[error("objet sans événement")]
    Empty,
    #[error("événements de UID différents")]
    UidMismatch,
    #[error("événement principal avec RECURRENCE-ID")]
    MasterIsOverride,
    #[error("occurrence modifiée sans RECURRENCE-ID")]
    OverrideWithoutRecurrenceId,
    #[error("deux occurrences modifiées pour la même date")]
    DuplicateOverride,
    #[error("plus de {MAX_OVERRIDES} occurrences modifiées")]
    TooManyOverrides,
    #[error("occurrence modifiée d'une autre forme que la série")]
    OverrideKindMismatch,
}

/// Un événement, ou une série avec ses occurrences modifiées. Une
/// occurrence modifiée peut venir sans sa série (invitation à une seule
/// occurrence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarObject {
    master: Option<Event>,
    overrides: Vec<Event>,
}

impl CalendarObject {
    /// Objet validé : au moins un événement, tous du même `UID` ;
    /// l'événement principal sans `RECURRENCE-ID`, chaque occurrence
    /// modifiée avec le sien, de la forme du début de la série, sans
    /// doublon, au plus [`MAX_OVERRIDES`].
    pub fn new(master: Option<Event>, overrides: Vec<Event>) -> Result<Self, CalendarObjectError> {
        let Some(first) = master.as_ref().or(overrides.first()) else {
            return Err(CalendarObjectError::Empty);
        };
        let uid = first.uid();
        if master.as_ref().is_some_and(|m| m.recurrence_id().is_some()) {
            return Err(CalendarObjectError::MasterIsOverride);
        }
        if overrides.len() > MAX_OVERRIDES {
            return Err(CalendarObjectError::TooManyOverrides);
        }
        let mut seen = HashSet::<&EventTime>::new();
        for event in &overrides {
            if event.uid() != uid {
                return Err(CalendarObjectError::UidMismatch);
            }
            let Some(original) = event.recurrence_id() else {
                return Err(CalendarObjectError::OverrideWithoutRecurrenceId);
            };
            if master
                .as_ref()
                .is_some_and(|m| m.start().kind() != original.kind())
            {
                return Err(CalendarObjectError::OverrideKindMismatch);
            }
            if !seen.insert(original) {
                return Err(CalendarObjectError::DuplicateOverride);
            }
        }
        Ok(Self { master, overrides })
    }

    /// Un événement seul.
    pub fn single(event: Event) -> Result<Self, CalendarObjectError> {
        Self::new(Some(event), Vec::new())
    }

    /// `UID` commun.
    #[must_use]
    pub fn uid(&self) -> &str {
        self.master
            .iter()
            .chain(&self.overrides)
            .next()
            .map_or("", Event::uid)
    }

    #[must_use]
    pub const fn master(&self) -> Option<&Event> {
        self.master.as_ref()
    }

    #[must_use]
    pub fn overrides(&self) -> &[Event] {
        &self.overrides
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::EventInput;
    use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
    use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};

    fn series() -> Event {
        let mut input = EventInput::new("serie@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
        input.rule =
            Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
        Event::new(input, &ZoneTable).unwrap()
    }

    fn moved(uid: &str, original: EventTime) -> Event {
        let mut input = EventInput::new(uid, paris(wall(day(2025, 6, 10), 14, 0)));
        input.recurrence_id = Some(original);
        Event::new(input, &ZoneTable).unwrap()
    }

    #[test]
    fn serie_et_occurrences_modifiees() {
        let original = paris(wall(day(2025, 6, 9), 10, 0));
        let object =
            CalendarObject::new(Some(series()), vec![moved("serie@norelly", original)]).unwrap();
        assert_eq!(object.uid(), "serie@norelly");
        assert_eq!(object.overrides().len(), 1);
        assert!(object.master().is_some());
        // Occurrence seule, sans sa série.
        let alone = CalendarObject::new(
            None,
            vec![moved("serie@norelly", paris(wall(day(2025, 6, 9), 10, 0)))],
        )
        .unwrap();
        assert_eq!(alone.uid(), "serie@norelly");
        assert!(CalendarObject::single(series()).is_ok());
    }

    #[test]
    fn objets_refuses() {
        let original = || paris(wall(day(2025, 6, 9), 10, 0));
        assert_eq!(
            CalendarObject::new(None, vec![]),
            Err(CalendarObjectError::Empty)
        );
        assert_eq!(
            CalendarObject::new(Some(series()), vec![moved("autre@norelly", original())]),
            Err(CalendarObjectError::UidMismatch)
        );
        assert_eq!(
            CalendarObject::new(Some(moved("serie@norelly", original())), vec![]),
            Err(CalendarObjectError::MasterIsOverride)
        );
        assert_eq!(
            CalendarObject::new(Some(series()), vec![series()]),
            Err(CalendarObjectError::OverrideWithoutRecurrenceId)
        );
        assert_eq!(
            CalendarObject::new(
                Some(series()),
                vec![
                    moved("serie@norelly", original()),
                    moved("serie@norelly", original())
                ]
            ),
            Err(CalendarObjectError::DuplicateOverride)
        );
        let utc = EventTime::Utc(wall(day(2025, 6, 9), 8, 0));
        assert!(CalendarObject::new(Some(series()), vec![moved("serie@norelly", utc)]).is_ok());

        let mut all_day = EventInput::new("serie@norelly", EventTime::Date(day(2025, 6, 9)));
        all_day.recurrence_id = Some(EventTime::Date(day(2025, 6, 9)));
        let all_day = Event::new(all_day, &ZoneTable).unwrap();
        assert_eq!(
            CalendarObject::new(Some(series()), vec![all_day]),
            Err(CalendarObjectError::OverrideKindMismatch)
        );

        let many: Vec<Event> = (0..=MAX_OVERRIDES)
            .map(|i| {
                let local = wall(day(2025, 6, 9), 10, 0)
                    .add_seconds(i64::try_from(i).unwrap() * 604_800)
                    .unwrap();
                moved("serie@norelly", paris(local))
            })
            .collect();
        assert_eq!(
            CalendarObject::new(Some(series()), many),
            Err(CalendarObjectError::TooManyOverrides)
        );
    }
}

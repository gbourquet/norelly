//! Cas d'usage : recherche dans l'agenda ([`SearchEvents`]).
//!
//! Les règles (requête, ordre des résultats, périodes parcourues,
//! curseur) sont dans `norelly_domain::calendar::search` ; le calcul des
//! occurrences passe par le port [`RecurrenceExpander`].

use norelly_domain::calendar::expansion::{ExpansionError, Occurrence, OccurrenceLimit};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::search::{
    EventQuery, EventSearchCursor, EventSearchKey, EventSearchPageSize, EventSearchStart,
    EventTiming, MAX_EVENT_SEARCH_MATCHES, past_windows, search_page, upcoming_windows,
};
use norelly_domain::calendar::time::{Instant, TimeZoneId};
use norelly_domain::ports::{CalendarSearchIndex, RecurrenceExpander, StoreError};

use super::{Period, PeriodOccurrence};

/// Une page de résultats : une occurrence par objet trouvé, dans l'ordre
/// des résultats, et où reprendre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventSearchPage {
    /// Objets trouvés et occurrences rendues ; les objets impossibles à
    /// développer ne sont signalés qu'à la première page.
    pub period: Period,
    /// `None` : plus de résultat.
    pub next: Option<EventSearchCursor>,
}

/// Cas d'usage : les événements des agendas affichés qui correspondent à
/// une requête, passés et à venir ; une série n'apparaît qu'une fois, avec
/// sa prochaine occurrence (ou sa dernière si elle est finie).
#[derive(Debug)]
pub struct SearchEvents<'a, I, X> {
    pub index: &'a I,
    pub expander: &'a X,
}

impl<I: CalendarSearchIndex, X: RecurrenceExpander> SearchEvents<'_, I, X> {
    /// Page qui commence à `start`, d'au plus `limit` résultats ; une date
    /// seule et une heure flottante sont lues dans `zone` (le fuseau de
    /// l'utilisateur).
    pub async fn execute(
        &self,
        query: &EventQuery,
        start: EventSearchStart,
        limit: EventSearchPageSize,
        zone: &TimeZoneId,
    ) -> Result<EventSearchPage, StoreError> {
        if query.is_empty() {
            return Ok(EventSearchPage::default());
        }
        let now = start.now();
        let objects = self
            .index
            .search_events(query, now, MAX_EVENT_SEARCH_MATCHES)
            .await?;
        let mut found: Vec<PeriodOccurrence> = Vec::with_capacity(objects.len());
        let mut failed = Vec::new();
        for (rank, entry) in objects.iter().enumerate() {
            match representative(self.expander, &entry.object, now, zone) {
                Ok(Some(occurrence)) => found.push(PeriodOccurrence {
                    object: rank,
                    occurrence,
                }),
                // Aucune occurrence dans les périodes parcourues.
                Ok(None) => {}
                Err(_) => failed.push(rank),
            }
        }
        let keys: Vec<EventSearchKey> = found
            .iter()
            .map(|item| {
                let entry = &objects[item.object];
                EventSearchKey::new(
                    item.occurrence.start,
                    item.occurrence.end,
                    now,
                    entry.calendar,
                    entry.object.uid(),
                )
            })
            .collect();
        let slice = search_page(&keys, &start, limit);
        let occurrences = slice
            .ranks
            .into_iter()
            .map(|rank| found[rank].clone())
            .collect();
        let first_page = matches!(start, EventSearchStart::First(_));
        Ok(EventSearchPage {
            period: Period {
                objects,
                occurrences,
                truncated: Vec::new(),
                failed: if first_page { failed } else { Vec::new() },
            },
            next: slice.next,
        })
    }
}

/// Occurrence qui représente `object` parmi les résultats : la première
/// à venir (en cours comprise), sinon la dernière passée, cherchées par
/// périodes bornées ; `None` s'il n'y en a dans aucune.
fn representative(
    expander: &impl RecurrenceExpander,
    object: &CalendarObject,
    now: Instant,
    zone: &TimeZoneId,
) -> Result<Option<Occurrence>, ExpansionError> {
    let span = object.span();
    for window in upcoming_windows(span, now) {
        // Une occurrence qui recoupe une période commencée à `now` ou
        // après n'est pas finie : la première suffit.
        let first = OccurrenceLimit::new(1).unwrap_or(OccurrenceLimit::MAX);
        let expansion = expander.expand(object, window, first, zone)?;
        if let Some(next) = expansion
            .occurrences
            .into_iter()
            .find(|o| EventTiming::of(o.start, o.end, now) == EventTiming::Upcoming)
        {
            return Ok(Some(next));
        }
    }
    for window in past_windows(span, now) {
        let expansion = expander.expand(object, window, OccurrenceLimit::MAX, zone)?;
        if let Some(last) = expansion
            .occurrences
            .into_iter()
            .filter(|o| EventTiming::of(o.start, o.end, now) == EventTiming::Past)
            .max_by_key(|o| (o.start, o.end))
        {
            return Ok(Some(last));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests;

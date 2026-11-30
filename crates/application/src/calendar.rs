//! Cas d'usage de l'agenda (ADR-018) : lecture d'une période
//! ([`ReadPeriod`]) et agendas principaux créés d'office
//! ([`EnsurePrimaryCalendars`]).
//!
//! Les règles (plage d'un objet, bornes du développement, agendas
//! principaux) sont dans `norelly_domain::calendar`.

use norelly_domain::account::{Account, AccountId};
use norelly_domain::calendar::agenda::{
    CalendarName, CalendarOwner, StoredCalendar, missing_primary_owners, primary_calendar,
};
use norelly_domain::calendar::expansion::{ExpansionRange, Occurrence, OccurrenceLimit};
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::ports::{
    AccountRepository, AccountStoreError, CalendarEntry, CalendarQuery, CalendarStore,
    CalendarStoreError, RecurrenceExpander, StoreError,
};

/// Une occurrence de la période, avec l'objet qui la porte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodOccurrence {
    /// Rang de l'objet dans [`Period::objects`].
    pub object: usize,
    pub occurrence: Occurrence,
}

/// Une période de l'agenda : les objets lus et leurs occurrences.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Period {
    pub objects: Vec<CalendarEntry>,
    /// Occurrences de la période, par début, puis fin, agenda et `UID`.
    pub occurrences: Vec<PeriodOccurrence>,
    /// Objets dont des occurrences ont été écartées par la borne
    /// (rangs dans [`Self::objects`]).
    pub truncated: Vec<usize>,
    /// Objets impossibles à développer (fuseau inconnu, série refusée),
    /// sans occurrence (rangs dans [`Self::objects`]).
    pub failed: Vec<usize>,
}

/// Cas d'usage : occurrences d'une période (vue semaine, mois) des
/// agendas affichés.
#[derive(Debug)]
pub struct ReadPeriod<'a, Q, X> {
    pub query: &'a Q,
    pub expander: &'a X,
}

impl<Q: CalendarQuery, X: RecurrenceExpander> ReadPeriod<'_, Q, X> {
    /// Objets de la période, puis leurs occurrences. Une date seule et
    /// une heure flottante sont lues dans `floating_zone` (le fuseau de
    /// l'utilisateur).
    pub async fn execute(
        &self,
        range: ExpansionRange,
        floating_zone: &TimeZoneId,
    ) -> Result<Period, StoreError> {
        let objects = self.query.objects_in(range).await?;
        let mut period = Period::default();
        for (rank, entry) in objects.iter().enumerate() {
            match self
                .expander
                .expand(&entry.object, range, OccurrenceLimit::MAX, floating_zone)
            {
                Ok(expansion) => {
                    if expansion.truncated {
                        period.truncated.push(rank);
                    }
                    period
                        .occurrences
                        .extend(expansion.occurrences.into_iter().map(|occurrence| {
                            PeriodOccurrence {
                                object: rank,
                                occurrence,
                            }
                        }));
                }
                Err(_) => period.failed.push(rank),
            }
        }
        period.occurrences.sort_by(|a, b| {
            let key = |o: &PeriodOccurrence| {
                let entry = &objects[o.object];
                (
                    o.occurrence.start,
                    o.occurrence.end,
                    entry.calendar,
                    entry.object.uid(),
                )
            };
            key(a).cmp(&key(b))
        });
        period.objects = objects;
        Ok(period)
    }
}

/// Noms des agendas principaux, choisis par l'interface dans la langue de
/// l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryCalendarNames {
    /// « Sur cet ordinateur ».
    pub this_computer: CalendarName,
    /// Agenda principal d'un compte.
    pub account: CalendarName,
}

/// Échec de la création des agendas principaux.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarFailure {
    #[error(transparent)]
    Accounts(#[from] AccountStoreError),
    #[error(transparent)]
    Store(#[from] CalendarStoreError),
}

impl From<StoreError> for CalendarFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

/// Cas d'usage : crée l'agenda principal de cet ordinateur et de chaque
/// compte qui n'en a pas. Sans effet s'ils existent déjà : à lancer au
/// démarrage et après l'ajout d'un compte.
#[derive(Debug)]
pub struct EnsurePrimaryCalendars<'a, A, S> {
    pub accounts: &'a A,
    pub store: &'a S,
}

impl<A: AccountRepository, S: CalendarStore + CalendarQuery> EnsurePrimaryCalendars<'_, A, S> {
    /// Agendas créés.
    pub async fn execute(
        &self,
        names: &PrimaryCalendarNames,
    ) -> Result<Vec<StoredCalendar>, CalendarFailure> {
        let accounts: Vec<AccountId> = self
            .accounts
            .list()
            .await?
            .iter()
            .map(Account::id)
            .collect();
        let existing: Vec<StoredCalendar> = self
            .store
            .calendars()
            .await?
            .into_iter()
            .map(|summary| summary.stored)
            .collect();
        let mut created = Vec::new();
        for owner in missing_primary_owners(&accounts, &existing) {
            let name = match owner {
                CalendarOwner::ThisComputer => names.this_computer.clone(),
                CalendarOwner::Account(_) => names.account.clone(),
            };
            match self
                .store
                .create_calendar(&primary_calendar(owner, name), true)
                .await
            {
                Ok(stored) => created.push(stored),
                // Créé entre-temps (deux lancements simultanés).
                Err(CalendarStoreError::DuplicatePrimary) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(created)
    }
}

#[cfg(test)]
mod tests;

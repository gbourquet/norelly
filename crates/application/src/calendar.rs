//! Cas d'usage de l'agenda (ADR-018) : lecture d'une période
//! ([`ReadPeriod`]), du planning par pages ([`ReadPlanning`]) et agendas
//! principaux créés d'office ([`EnsurePrimaryCalendars`]) ; événements
//! simples dans [`events`] ; import d'un agenda dans [`import`], fichier
//! d'agenda joint à un mail dans [`attachment`] ; export d'un agenda et
//! événement envoyé par mail dans [`export`] ; rappels et leur
//! planificateur dans [`reminders`] ; abonnements aux agendas publiés par
//! lien et leur planificateur dans [`subscriptions`] ; disponibilités
//! d'une réunion et créneaux proposés dans [`availability`].
//!
//! Les règles (plage d'un objet, bornes du développement, coût d'un calcul
//! et budget d'un passage, pagination du planning, agendas principaux)
//! sont dans `norelly_domain::calendar`. Le calcul des occurrences, borné
//! par le budget du passage, se fait hors du runtime async
//! ([`off_runtime`]).

pub mod attachment;
pub mod availability;
pub mod counter;
pub mod events;
pub mod export;
pub mod from_mail;
pub mod imip;
pub mod import;
pub mod invitations;
pub mod notices;
pub mod online;
pub mod proposal;
pub mod reminders;
pub mod reply;
pub mod scheduling;
pub mod search;
pub mod sharing;
pub mod subscriptions;

use norelly_domain::account::{Account, AccountId};
use norelly_domain::calendar::agenda::{
    Calendar, CalendarError, CalendarId, CalendarName, CalendarOwner, StoredCalendar,
    check_name_free, missing_primary_owners, primary_calendar,
};
use norelly_domain::calendar::cost::{ExpansionBudget, expansion_cost};
use norelly_domain::calendar::expansion::{ExpansionRange, Occurrence, OccurrenceLimit};
use norelly_domain::calendar::period::{PeriodError, local_days};
use norelly_domain::calendar::planning::{
    OccurrenceKey, PlanningCursor, PlanningPageSize, PlanningScan, PlanningStart,
};
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    AccountRepository, AccountStoreError, CalendarEntry, CalendarQuery, CalendarStore,
    CalendarStoreError, CalendarSummary, RecurrenceExpander, StoreError, TimeZones,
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
    /// Objets impossibles à développer (fuseau inconnu, série refusée,
    /// calcul hors du budget du passage), sans occurrence (rangs dans
    /// [`Self::objects`]).
    pub failed: Vec<usize>,
}

/// Cas d'usage : occurrences d'une période (vue semaine, mois) des
/// agendas affichés.
#[derive(Debug)]
pub struct ReadPeriod<'a, Q, X> {
    pub query: &'a Q,
    pub expander: &'a X,
}

impl<Q: CalendarQuery, X: RecurrenceExpander + Clone + 'static> ReadPeriod<'_, Q, X> {
    /// Objets de la période, puis leurs occurrences, dans le budget d'un
    /// passage. Une date seule et une heure flottante sont lues dans
    /// `floating_zone` (le fuseau de l'utilisateur).
    pub async fn execute(
        &self,
        range: ExpansionRange,
        floating_zone: &TimeZoneId,
    ) -> Result<Period, StoreError> {
        self.execute_within(range, floating_zone, &mut ExpansionBudget::default())
            .await
    }

    /// [`Self::execute`] dans ce qui reste de `budget` : les objets les
    /// moins coûteux d'abord, les autres en échec sans calcul.
    async fn execute_within(
        &self,
        range: ExpansionRange,
        floating_zone: &TimeZoneId,
        budget: &mut ExpansionBudget,
    ) -> Result<Period, StoreError> {
        let objects = self.query.objects_in(range).await?;
        let costs: Vec<u64> = objects
            .iter()
            .map(|entry| expansion_cost(&entry.object, range))
            .collect();
        let chosen = budget.select(&costs);
        let zone = floating_zone.clone();
        let (objects, expansions) = off_runtime(self.expander, move |expander| {
            let expansions: Vec<_> = objects
                .iter()
                .zip(chosen)
                .map(|(entry, chosen)| {
                    chosen
                        .then(|| {
                            expander
                                .expand(&entry.object, range, OccurrenceLimit::MAX, &zone)
                                .ok()
                        })
                        .flatten()
                })
                .collect();
            (objects, expansions)
        })
        .await?;
        let mut period = Period::default();
        for (rank, expansion) in expansions.into_iter().enumerate() {
            match expansion {
                Some(expansion) => {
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
                None => period.failed.push(rank),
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

/// Une page du planning : ses occurrences, dans l'ordre du planning, et
/// où reprendre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanningPage {
    /// Objets lus et occurrences gardées ; un objet en échec n'y est
    /// signalé qu'une fois.
    pub period: Period,
    /// `None` : le planning est fini.
    pub next: Option<PlanningCursor>,
}

/// Échec de la lecture du planning.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanningFailure {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Period(#[from] PeriodError),
}

/// Cas d'usage : une page du planning (prochaines occurrences des agendas
/// affichés), lue par fenêtres successives comme des périodes
/// ([`ReadPeriod`]) ; le parcours et le curseur suivent
/// [`PlanningScan`].
#[derive(Debug)]
pub struct ReadPlanning<'a, Q, X, Z> {
    pub query: &'a Q,
    pub expander: &'a X,
    pub zones: &'a Z,
}

impl<Q: CalendarQuery, X: RecurrenceExpander + Clone + 'static, Z: TimeZones>
    ReadPlanning<'_, Q, X, Z>
{
    /// Page qui commence à `start`, d'au plus `limit` occurrences, jours
    /// lus de minuit à minuit dans le fuseau `zone` de l'utilisateur ; ses
    /// fenêtres se partagent le budget d'un passage.
    pub async fn execute(
        &self,
        start: PlanningStart,
        limit: PlanningPageSize,
        zone: &TimeZoneId,
    ) -> Result<PlanningPage, PlanningFailure> {
        let mut scan = PlanningScan::new(start, limit);
        let mut page = Period::default();
        let mut budget = ExpansionBudget::default();
        let read = ReadPeriod {
            query: self.query,
            expander: self.expander,
        };
        while let Some((first, end)) = scan.next_window() {
            let range = match local_days(first, end, zone, self.zones) {
                Ok(range) => range,
                Err(PeriodError::OutOfRange) => {
                    scan.end();
                    break;
                }
                Err(error) => return Err(error.into()),
            };
            let window = read.execute_within(range, zone, &mut budget).await?;
            let keys: Vec<OccurrenceKey> = window
                .occurrences
                .iter()
                .map(|item| {
                    let entry = &window.objects[item.object];
                    OccurrenceKey::new(
                        item.occurrence.start,
                        item.occurrence.end,
                        entry.calendar,
                        entry.object.uid(),
                        item.occurrence.recurrence_id.as_ref(),
                    )
                })
                .collect();
            let offset = page.objects.len();
            for rank in scan.take(range.start(), &keys) {
                let item = &window.occurrences[rank];
                page.occurrences.push(PeriodOccurrence {
                    object: offset + item.object,
                    occurrence: item.occurrence.clone(),
                });
            }
            page.truncated
                .extend(window.truncated.iter().map(|rank| offset + rank));
            page.objects.extend(window.objects);
            // Une série en échec l'est dans chaque fenêtre : signalée une
            // fois.
            for rank in window.failed {
                let entry = &page.objects[offset + rank];
                let known = page.failed.iter().any(|&seen| {
                    let other = &page.objects[seen];
                    other.calendar == entry.calendar && other.object.uid() == entry.object.uid()
                });
                if !known {
                    page.failed.push(offset + rank);
                }
            }
        }
        Ok(PlanningPage {
            period: page,
            next: scan.next_cursor(),
        })
    }
}

/// Calcul `work` des occurrences hors du runtime async
/// (`spawn_blocking`) : synchrone, il dure jusqu'au budget d'un passage
/// (environ 0,1 s). Une panique du calcul devient une erreur.
pub(crate) async fn off_runtime<X, T>(
    expander: &X,
    work: impl FnOnce(&X) -> T + Send + 'static,
) -> Result<T, StoreError>
where
    X: RecurrenceExpander + Clone + 'static,
    T: Send + 'static,
{
    let expander = expander.clone();
    tokio::task::spawn_blocking(move || work(&expander))
        .await
        .map_err(|error| StoreError(format!("calcul des occurrences interrompu : {error}")))
}

/// Lecture trop longue : abandonnée (elle ne peut pas être interrompue et
/// finit seule hors du runtime).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReadTimedOut;

/// Lecture `work` d'un contenu venu de l'extérieur (texte iCalendar),
/// hors du runtime async (`spawn_blocking`) et en au plus `timeout` :
/// `Ok(None)` si la lecture a paniqué (le contenu est alors traité comme
/// illisible), [`ReadTimedOut`] au-delà du délai, pour que l'appelant
/// borne le nombre de lectures abandonnées qui tournent encore. `what`
/// nomme la lecture dans le journal.
pub(crate) async fn read_off_runtime<T: Send + 'static>(
    timeout: std::time::Duration,
    what: &'static str,
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Result<Option<T>, ReadTimedOut> {
    match tokio::time::timeout(timeout, tokio::task::spawn_blocking(work)).await {
        Ok(Ok(found)) => Ok(found),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, what, "lecture interrompue");
            Ok(None)
        }
        Err(_) => {
            tracing::warn!(what, "lecture trop longue : contenu laissé de côté");
            Err(ReadTimedOut)
        }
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
    /// Agenda refusé par le domaine (nom déjà pris chez le propriétaire).
    #[error(transparent)]
    Calendar(#[from] CalendarError),
    /// Le compte propriétaire n'existe pas (ou plus).
    #[error("compte propriétaire inconnu")]
    UnknownOwner,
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

/// Agenda `id` de la liste, avec son nombre d'objets ; `UnknownCalendar`
/// s'il n'y est pas.
async fn find<S: CalendarQuery>(
    store: &S,
    id: CalendarId,
) -> Result<CalendarSummary, CalendarFailure> {
    store
        .calendars()
        .await?
        .into_iter()
        .find(|summary| summary.stored.id == id)
        .ok_or(CalendarFailure::Store(CalendarStoreError::UnknownCalendar))
}

/// Agendas enregistrés, sans leur nombre d'objets.
async fn all_stored<S: CalendarQuery>(store: &S) -> Result<Vec<StoredCalendar>, CalendarFailure> {
    Ok(store
        .calendars()
        .await?
        .into_iter()
        .map(|summary| summary.stored)
        .collect())
}

/// Cas d'usage : nouvel agenda d'un propriétaire, affiché, qui n'est pas
/// son principal. Le nom doit être libre chez ce propriétaire
/// ([`check_name_free`]) et le compte doit exister.
#[derive(Debug)]
pub struct CreateCalendar<'a, A, S> {
    pub accounts: &'a A,
    pub store: &'a S,
}

impl<A: AccountRepository, S: CalendarStore + CalendarQuery> CreateCalendar<'_, A, S> {
    pub async fn execute(
        &self,
        owner: CalendarOwner,
        name: CalendarName,
        color: LabelColor,
    ) -> Result<StoredCalendar, CalendarFailure> {
        if let CalendarOwner::Account(account) = owner
            && self.accounts.get(account).await?.is_none()
        {
            return Err(CalendarFailure::UnknownOwner);
        }
        check_name_free(&name, owner, &all_stored(self.store).await?, None)?;
        let calendar = Calendar {
            name,
            color,
            visible: true,
            owner,
        };
        Ok(self.store.create_calendar(&calendar, false).await?)
    }
}

/// Cas d'usage : changer un agenda existant (nom, couleur, affichage) ou
/// le supprimer avec ses événements.
#[derive(Debug)]
pub struct ManageCalendar<'a, S> {
    pub store: &'a S,
}

impl<S: CalendarStore + CalendarQuery> ManageCalendar<'_, S> {
    /// Renomme l'agenda ; le nom doit rester libre chez son propriétaire.
    pub async fn rename(&self, id: CalendarId, name: CalendarName) -> Result<(), CalendarFailure> {
        let existing = all_stored(self.store).await?;
        let owner = existing
            .iter()
            .find(|stored| stored.id == id)
            .map(|stored| stored.calendar.owner)
            .ok_or(CalendarFailure::Store(CalendarStoreError::UnknownCalendar))?;
        check_name_free(&name, owner, &existing, Some(id))?;
        Ok(self.store.rename_calendar(id, &name).await?)
    }

    pub async fn set_color(
        &self,
        id: CalendarId,
        color: LabelColor,
    ) -> Result<(), CalendarFailure> {
        Ok(self.store.set_calendar_color(id, color).await?)
    }

    /// Affiche ou masque l'agenda.
    pub async fn set_visible(&self, id: CalendarId, visible: bool) -> Result<(), CalendarFailure> {
        Ok(self.store.set_calendar_visible(id, visible).await?)
    }

    /// Nombre d'événements (objets) de l'agenda : ce que sa suppression
    /// ferait disparaître.
    pub async fn object_count(&self, id: CalendarId) -> Result<usize, CalendarFailure> {
        Ok(find(self.store, id).await?.objects)
    }

    /// Supprime l'agenda et ses événements ; renvoie leur nombre. Un
    /// agenda principal ne se supprime pas
    /// ([`StoredCalendar::can_be_deleted`]).
    pub async fn delete(&self, id: CalendarId) -> Result<usize, CalendarFailure> {
        if !find(self.store, id).await?.stored.can_be_deleted() {
            return Err(CalendarStoreError::PrimaryCalendar.into());
        }
        Ok(self.store.delete_calendar(id).await?)
    }
}

#[cfg(test)]
mod tests;

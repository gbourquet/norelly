//! Abonnements aux agendas publiés par lien : s'abonner, rafraîchir un
//! abonnement ou ceux qui sont dus, se désabonner ; planificateur tokio
//! du rafraîchissement ([`run_subscription_scheduler`]).
//!
//! Les règles (adresse du flux, nom par défaut, un abonnement par
//! adresse, échéances, objets gardés d'un flux, cause d'un échec) sont
//! dans `norelly_domain::calendar::subscription`. Un rafraîchissement
//! raté garde la dernière version reçue. L'instant courant est reçu en
//! paramètre (une fonction pour le planificateur), jamais lu ici ; le
//! décodage d'un flux (calcul synchrone, jusqu'à 10 Mo) se fait hors du
//! runtime async.

use std::sync::Arc;
use std::time::Duration;

use norelly_domain::calendar::agenda::{
    Calendar, CalendarError, CalendarId, CalendarOwner, StoredCalendar, check_name_free,
};
use norelly_domain::calendar::codec::{CalendarCodecError, DecodedCalendar};
use norelly_domain::calendar::subscription::{
    FeedFailure, FeedUrl, FeedValidators, Subscription, SubscriptionError, check_not_subscribed,
    feed_objects, next_refresh_at, subscription_name,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarCodec, CalendarFeedFetcher, CalendarQuery, CalendarStore, CalendarStoreError,
    CalendarSubscriptionStore, FeedError, FeedFetch, StoreError,
};
use tokio::sync::Notify;

/// Échec d'un cas d'usage d'abonnement.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SubscriptionFailure {
    /// Nom refusé, ou déjà pris « Sur cet ordinateur ».
    #[error(transparent)]
    Calendar(#[from] CalendarError),
    /// Déjà abonné à cette adresse.
    #[error(transparent)]
    Subscription(#[from] SubscriptionError),
    /// Flux impossible à récupérer.
    #[error(transparent)]
    Feed(#[from] FeedError),
    /// Flux reçu mais illisible.
    #[error(transparent)]
    Codec(#[from] CalendarCodecError),
    #[error(transparent)]
    Store(#[from] CalendarStoreError),
}

impl From<StoreError> for SubscriptionFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

impl SubscriptionFailure {
    /// Cause gardée d'un échec du flux ; `None` pour un échec local.
    #[must_use]
    pub fn feed_failure(&self) -> Option<FeedFailure> {
        match self {
            Self::Feed(error) => Some(error.failure()),
            Self::Codec(error) => Some((*error).into()),
            _ => None,
        }
    }
}

/// Issue d'un rafraîchissement réussi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// Le contenu de l'agenda a été remplacé par le flux.
    Updated,
    /// Flux inchangé depuis le dernier rafraîchissement.
    Unchanged,
}

/// Abonnements : stockage, récupération des flux, décodage iCalendar.
#[derive(Debug)]
pub struct Subscriptions<S, F, C> {
    pub store: S,
    pub fetcher: F,
    pub codec: C,
}

impl<S, F, C> Subscriptions<S, F, C>
where
    S: CalendarStore + CalendarQuery + CalendarSubscriptionStore,
    F: CalendarFeedFetcher,
    C: CalendarCodec + Clone + 'static,
{
    /// Objets d'un flux, décodés hors du runtime async.
    async fn decode(&self, body: Vec<u8>) -> Result<DecodedCalendar, SubscriptionFailure> {
        let codec = self.codec.clone();
        tokio::task::spawn_blocking(move || codec.decode(&body))
            .await
            .map_err(|e| StoreError(format!("lecture du flux interrompue : {e}")))?
            .map_err(SubscriptionFailure::from)
    }

    /// S'abonne au flux `url` à l'instant `now` : nouvel agenda « Sur cet
    /// ordinateur », affiché, nommé `name` (sans saisie : l'hôte du flux)
    /// et de couleur `color`, rempli par le flux. Le flux est lu d'abord :
    /// injoignable ou illisible, rien n'est créé.
    pub async fn subscribe(
        &self,
        url: FeedUrl,
        name: &str,
        color: LabelColor,
        now: Instant,
    ) -> Result<StoredCalendar, SubscriptionFailure> {
        check_not_subscribed(&url, &self.store.subscriptions().await?)?;
        let name = subscription_name(name, &url)?;
        let existing: Vec<StoredCalendar> = self
            .store
            .calendars()
            .await?
            .into_iter()
            .map(|summary| summary.stored)
            .collect();
        check_name_free(&name, CalendarOwner::ThisComputer, &existing, None)?;
        let fetched = self.fetcher.fetch(&url, &FeedValidators::default()).await?;
        let (objects, validators) = match fetched {
            FeedFetch::Fetched { body, validators } => {
                (feed_objects(self.decode(body).await?), validators)
            }
            // Sans validateur envoyé, un serveur n'a pas de raison de
            // répondre « inchangé » : flux vide.
            FeedFetch::NotModified => (Vec::new(), FeedValidators::default()),
        };
        let calendar = Calendar {
            name,
            color,
            visible: true,
            owner: CalendarOwner::ThisComputer,
        };
        let stored = self.store.create_subscription(&calendar, &url).await?;
        self.store
            .replace_feed(stored.id, &objects, &validators, now)
            .await?;
        Ok(stored)
    }

    /// Rafraîchit l'abonnement `subscription` à l'instant `now`. Un échec
    /// est enregistré (sa cause, l'essai) et la dernière version reçue
    /// gardée.
    async fn refresh_one(
        &self,
        subscription: &Subscription,
        now: Instant,
    ) -> Result<RefreshOutcome, SubscriptionFailure> {
        let calendar = subscription.calendar;
        let outcome = match self
            .fetcher
            .fetch(&subscription.url, &subscription.validators)
            .await
        {
            Ok(FeedFetch::NotModified) => {
                self.store.record_feed_unchanged(calendar, now).await?;
                return Ok(RefreshOutcome::Unchanged);
            }
            Ok(FeedFetch::Fetched { body, validators }) => self
                .decode(body)
                .await
                .map(|decoded| (feed_objects(decoded), validators)),
            Err(error) => Err(error.into()),
        };
        match outcome {
            Ok((objects, validators)) => {
                self.store
                    .replace_feed(calendar, &objects, &validators, now)
                    .await?;
                Ok(RefreshOutcome::Updated)
            }
            Err(failure) => {
                if let Some(cause) = failure.feed_failure() {
                    self.store.record_feed_failure(calendar, cause, now).await?;
                }
                Err(failure)
            }
        }
    }

    /// Rafraîchit maintenant l'agenda abonné `calendar` (à l'instant
    /// `now`) ; `NotSubscribed` pour un agenda qui n'est pas abonné.
    pub async fn refresh(
        &self,
        calendar: CalendarId,
        now: Instant,
    ) -> Result<RefreshOutcome, SubscriptionFailure> {
        let subscription = self
            .store
            .subscriptions()
            .await?
            .into_iter()
            .find(|s| s.calendar == calendar)
            .ok_or(CalendarStoreError::NotSubscribed)?;
        self.refresh_one(&subscription, now).await
    }

    /// Rafraîchit les abonnements dus à l'instant `now`
    /// ([`Subscription::refresh_due`]), un par un ; rend l'issue de
    /// chacun.
    pub async fn refresh_due(
        &self,
        now: Instant,
    ) -> Result<Vec<(CalendarId, Result<RefreshOutcome, SubscriptionFailure>)>, StoreError> {
        let mut done = Vec::new();
        for subscription in self.store.subscriptions().await? {
            if subscription.refresh_due(now) {
                let outcome = self.refresh_one(&subscription, now).await;
                done.push((subscription.calendar, outcome));
            }
        }
        Ok(done)
    }

    /// Prochain rafraîchissement dû après l'instant `now` ; `None` sans
    /// abonnement.
    pub async fn next_wake(&self, now: Instant) -> Result<Option<Instant>, StoreError> {
        Ok(next_refresh_at(&self.store.subscriptions().await?, now))
    }

    /// Se désabonne : l'agenda abonné `calendar` et ses événements sont
    /// supprimés ; renvoie leur nombre. `NotSubscribed` pour un agenda
    /// qui n'est pas abonné (il se supprime autrement).
    pub async fn unsubscribe(&self, calendar: CalendarId) -> Result<usize, SubscriptionFailure> {
        let subscribed = self
            .store
            .subscriptions()
            .await?
            .iter()
            .any(|s| s.calendar == calendar);
        if !subscribed {
            return Err(CalendarStoreError::NotSubscribed.into());
        }
        Ok(self.store.delete_calendar(calendar).await?)
    }
}

/// Attente maximale entre deux regards sur l'horloge : une mise en veille
/// ou une horloge changée est rattrapée au plus tard après ce délai.
pub const MAX_SUBSCRIPTION_SLEEP: Duration = Duration::from_secs(300);
/// Pause minimale entre deux passages : un abonnement qu'un passage n'a
/// pas pu enregistrer (base indisponible) n'est pas réessayé en boucle.
pub const MIN_SUBSCRIPTION_PAUSE: Duration = Duration::from_secs(60);

/// Réveil du planificateur quand les abonnements changent.
#[derive(Debug, Default)]
pub struct SubscriptionControl {
    changed: Notify,
}

impl SubscriptionControl {
    /// Un abonnement a été ajouté ou rafraîchi : l'échéance est relue.
    pub fn changed(&self) {
        self.changed.notify_one();
    }
}

/// Planificateur du rafraîchissement des abonnements, sans fin : à chaque
/// réveil, les abonnements dus sont rafraîchis
/// ([`Subscriptions::refresh_due`]) et les agendas mis à jour passés à
/// `emit` ; puis attente de la prochaine échéance, au moins
/// [`MIN_SUBSCRIPTION_PAUSE`], par tranches d'au plus
/// [`MAX_SUBSCRIPTION_SLEEP`], interrompue quand les abonnements changent
/// ([`SubscriptionControl::changed`]). Un échec est journalisé par sa
/// seule cause, jamais avec l'adresse du flux.
pub async fn run_subscription_scheduler<S, F, C>(
    subscriptions: Arc<Subscriptions<S, F, C>>,
    control: Arc<SubscriptionControl>,
    now: impl Fn() -> Instant + Send,
    mut emit: impl FnMut(Vec<CalendarId>) + Send,
) where
    S: CalendarStore + CalendarQuery + CalendarSubscriptionStore,
    F: CalendarFeedFetcher,
    C: CalendarCodec + Clone + 'static,
{
    let seconds = |d: Duration| i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
    loop {
        let start = now();
        match subscriptions.refresh_due(start).await {
            Ok(done) => {
                let mut updated = Vec::new();
                for (calendar, outcome) in done {
                    match outcome {
                        Ok(RefreshOutcome::Updated) => updated.push(calendar),
                        Ok(RefreshOutcome::Unchanged) => {}
                        Err(e) => tracing::info!(
                            calendar = calendar.get(),
                            error = %e,
                            "abonnement : rafraîchissement impossible"
                        ),
                    }
                }
                if !updated.is_empty() {
                    emit(updated);
                }
            }
            Err(e) => tracing::warn!(error = %e, "abonnements : lecture impossible"),
        }
        let earliest = start
            .unix_seconds()
            .saturating_add(seconds(MIN_SUBSCRIPTION_PAUSE));
        let wake = match subscriptions.next_wake(now()).await {
            Ok(Some(at)) => at.unix_seconds().max(earliest),
            Ok(None) | Err(_) => start
                .unix_seconds()
                .saturating_add(seconds(MAX_SUBSCRIPTION_SLEEP)),
        };
        loop {
            let remaining = wake.saturating_sub(now().unix_seconds());
            if remaining <= 0 {
                break;
            }
            let pause = Duration::from_secs(remaining.unsigned_abs()).min(MAX_SUBSCRIPTION_SLEEP);
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = control.changed.notified() => break,
            }
        }
    }
}

#[cfg(test)]
mod tests;

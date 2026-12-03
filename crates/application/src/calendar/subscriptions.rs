//! Abonnements aux agendas publiés par lien : s'abonner, rafraîchir un
//! abonnement ou ceux qui sont dus, se désabonner, effacer du trousseau
//! les liens des abonnements supprimés ; planificateur tokio du
//! rafraîchissement ([`run_subscription_scheduler`]).
//!
//! Les règles (adresse du flux, nom par défaut, échéances, objets gardés
//! d'un flux, cause d'un échec) sont dans
//! `norelly_domain::calendar::subscription`. Un rafraîchissement raté
//! garde la dernière version reçue. L'instant courant est reçu en
//! paramètre (une fonction pour le planificateur), jamais lu ici ; le
//! décodage d'un flux (calcul synchrone, jusqu'à 10 Mo) se fait hors du
//! runtime async.
//!
//! Le lien d'un abonnement (adresse complète, souvent un jeton d'accès)
//! est un secret : rangé au trousseau sous la clé de son agenda
//! ([`SecretKey::for_calendar_feed`]), relu à chaque rafraîchissement,
//! jamais écrit dans le stockage (qui n'en garde que l'origine et une
//! empreinte). Il est effacé au désabonnement ; un agenda abonné supprimé
//! autrement (ou un effacement raté) laisse son lien à effacer, ce que
//! fait [`Subscriptions::forget_links`], appelé aussi au démarrage du
//! planificateur.

use std::sync::Arc;
use std::time::Duration;

use norelly_domain::calendar::agenda::{
    Calendar, CalendarError, CalendarId, CalendarOwner, StoredCalendar, check_name_free,
};
use norelly_domain::calendar::codec::{CalendarCodecError, DecodedCalendar};
use norelly_domain::calendar::subscription::{
    FeedFailure, FeedUrl, FeedValidators, Subscription, SubscriptionError, feed_objects,
    next_refresh_at, subscription_name,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarCodec, CalendarFeedFetcher, CalendarQuery, CalendarStore, CalendarStoreError,
    CalendarSubscriptionStore, FeedError, FeedFetch, SecretKey, SecretStore, SecretStoreError,
    StoreError,
};
use tokio::sync::{Mutex, Notify};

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
    /// Trousseau indisponible : le lien n'a pu y être rangé, lu ou effacé.
    #[error(transparent)]
    Keyring(#[from] SecretStoreError),
    /// Le lien de l'abonnement manque au trousseau, ou n'y est plus une
    /// adresse de flux valide.
    #[error("lien de l'abonnement introuvable dans le trousseau")]
    LinkUnavailable,
    #[error(transparent)]
    Store(CalendarStoreError),
}

impl From<CalendarStoreError> for SubscriptionFailure {
    fn from(error: CalendarStoreError) -> Self {
        match error {
            CalendarStoreError::AlreadySubscribed => {
                Self::Subscription(SubscriptionError::AlreadySubscribed)
            }
            error => Self::Store(error),
        }
    }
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
            Self::Keyring(_) | Self::LinkUnavailable => Some(FeedFailure::LinkUnavailable),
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

/// Abonnements : stockage, récupération des flux, décodage iCalendar,
/// trousseau des liens.
#[derive(Debug)]
pub struct Subscriptions<S, F, C, K> {
    pub store: S,
    pub fetcher: F,
    pub codec: C,
    /// Trousseau où sont rangés les liens.
    pub links: K,
    /// Sérialise l'enregistrement d'un lien et l'effacement des liens à
    /// oublier : un agenda qui reprend l'identifiant d'un agenda supprimé
    /// ne voit pas son lien effacé à sa place.
    links_guard: Mutex<()>,
}

impl<S, F, C, K> Subscriptions<S, F, C, K> {
    #[must_use]
    pub fn new(store: S, fetcher: F, codec: C, links: K) -> Self {
        Self {
            store,
            fetcher,
            codec,
            links,
            links_guard: Mutex::new(()),
        }
    }
}

impl<S, F, C, K> Subscriptions<S, F, C, K>
where
    S: CalendarStore + CalendarQuery + CalendarSubscriptionStore,
    F: CalendarFeedFetcher,
    C: CalendarCodec + Clone + 'static,
    K: SecretStore,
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
    /// et de couleur `color`, rempli par le flux ; le lien est rangé au
    /// trousseau. Le flux est lu d'abord : injoignable ou illisible, rien
    /// n'est créé ; le trousseau indisponible, non plus.
    pub async fn subscribe(
        &self,
        url: FeedUrl,
        name: &str,
        color: LabelColor,
        now: Instant,
    ) -> Result<StoredCalendar, SubscriptionFailure> {
        if self.store.is_subscribed_to(&url).await? {
            return Err(SubscriptionError::AlreadySubscribed.into());
        }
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
        let stored = {
            let _guard = self.links_guard.lock().await;
            let stored = self.store.create_subscription(&calendar, &url).await?;
            let key = SecretKey::for_calendar_feed(stored.id);
            if let Err(e) = self.links.set(&key, &url.expose()).await {
                // Rien n'a été rangé : rien à effacer.
                self.store.delete_calendar(stored.id).await?;
                self.store.feed_link_forgotten(stored.id).await?;
                return Err(e.into());
            }
            stored
        };
        self.store
            .replace_feed(stored.id, &objects, &validators, now)
            .await?;
        Ok(stored)
    }

    /// Lien de l'abonnement de `calendar`, relu du trousseau.
    async fn link(&self, calendar: CalendarId) -> Result<FeedUrl, SubscriptionFailure> {
        let secret = self
            .links
            .get(&SecretKey::for_calendar_feed(calendar))
            .await?
            .ok_or(SubscriptionFailure::LinkUnavailable)?;
        FeedUrl::parse(secret.expose()).map_err(|_| SubscriptionFailure::LinkUnavailable)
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
        let fetched = match self.link(calendar).await {
            Ok(url) => self
                .fetcher
                .fetch(&url, &subscription.validators)
                .await
                .map_err(SubscriptionFailure::from),
            Err(failure) => Err(failure),
        };
        let outcome = match fetched {
            Ok(FeedFetch::NotModified) => {
                self.store.record_feed_unchanged(calendar, now).await?;
                return Ok(RefreshOutcome::Unchanged);
            }
            Ok(FeedFetch::Fetched { body, validators }) => self
                .decode(body)
                .await
                .map(|decoded| (feed_objects(decoded), validators)),
            Err(failure) => Err(failure),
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
    /// supprimés, son lien effacé du trousseau ; renvoie le nombre
    /// d'événements. `NotSubscribed` pour un agenda qui n'est pas abonné
    /// (il se supprime autrement). Le trousseau indisponible, l'agenda est
    /// supprimé quand même et l'erreur rendue : son lien sera effacé plus
    /// tard ([`Self::forget_links`]).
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
        let removed = self.store.delete_calendar(calendar).await?;
        self.forget_links().await?;
        Ok(removed)
    }

    /// Efface du trousseau les liens des agendas abonnés supprimés (par
    /// un désabonnement ou une suppression ordinaire de l'agenda) ; rend
    /// leur nombre. Un lien que le trousseau refuse d'effacer reste en
    /// attente pour la fois suivante, et la première erreur est rendue.
    pub async fn forget_links(&self) -> Result<usize, SubscriptionFailure> {
        let _guard = self.links_guard.lock().await;
        let mut erased = 0;
        let mut first_error = None;
        for calendar in self.store.forgotten_feed_links().await? {
            match self
                .links
                .delete(&SecretKey::for_calendar_feed(calendar))
                .await
            {
                Ok(()) => {
                    self.store.feed_link_forgotten(calendar).await?;
                    erased += 1;
                }
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) => Err(e.into()),
            None => Ok(erased),
        }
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

/// Planificateur du rafraîchissement des abonnements, sans fin : au
/// démarrage, les liens des abonnements supprimés sont effacés du
/// trousseau ([`Subscriptions::forget_links`]) ; à chaque réveil, les
/// abonnements dus sont rafraîchis ([`Subscriptions::refresh_due`]) et
/// les agendas mis à jour passés à `emit` ; puis attente de la prochaine
/// échéance, au moins [`MIN_SUBSCRIPTION_PAUSE`], par tranches d'au plus
/// [`MAX_SUBSCRIPTION_SLEEP`], interrompue quand les abonnements changent
/// ([`SubscriptionControl::changed`]). Un échec est journalisé par sa
/// seule cause, jamais avec l'adresse du flux.
pub async fn run_subscription_scheduler<S, F, C, K>(
    subscriptions: Arc<Subscriptions<S, F, C, K>>,
    control: Arc<SubscriptionControl>,
    now: impl Fn() -> Instant + Send,
    mut emit: impl FnMut(Vec<CalendarId>) + Send,
) where
    S: CalendarStore + CalendarQuery + CalendarSubscriptionStore,
    F: CalendarFeedFetcher,
    C: CalendarCodec + Clone + 'static,
    K: SecretStore,
{
    let seconds = |d: Duration| i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
    if let Err(e) = subscriptions.forget_links().await {
        tracing::warn!(error = %e, "abonnements : liens supprimés non effacés du trousseau");
    }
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

//! Abonnements aux agendas publiés par lien : s'abonner, rafraîchir
//! maintenant, se désabonner ; démarrage du planificateur du
//! rafraîchissement, qui émet [`CalendarSubscriptionEventDto`] quand un
//! agenda abonné a changé.
//!
//! Le lien reçu de l'interface est revalidé par le domaine
//! (`FeedUrl::parse` : `webcal://` traduit en `https://`, jamais en
//! clair), comme le nom (`subscription_name`) et la couleur
//! (`LabelColor::parse`). L'adresse complète du flux (souvent un jeton)
//! est rangée au trousseau par le cas d'usage ; elle ne repart jamais vers
//! l'interface ni dans un journal : seul son hôte est montré. Les refus
//! deviennent des codes (ADR-011).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use norelly_application::calendar::subscriptions::{
    RefreshOutcome, SubscriptionControl, SubscriptionFailure, Subscriptions,
    run_subscription_scheduler,
};
use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::agenda::{CalendarError, CalendarId};
use norelly_domain::calendar::subscription::{
    FeedFailure, FeedUrl, Subscription, SubscriptionError,
};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarFeedFetcher, CalendarStoreError, CalendarSubscriptionStore, FeedError, FeedFetch,
};
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_webdav::CalendarFeedClient;
use tauri::State;

use super::reminders::system_now;
use super::{calendar_dto, count};
use crate::ipc::{
    CalendarDto, CalendarFeedFailureDto, CalendarSubscriptionDto, CalendarSubscriptionEventDto,
    ErrorCodeDto, FieldDto, IpcError, id32,
};
use crate::state::{AppState, FeedLinks};

/// Client des flux : HTTPS, ou la raison de son absence (TLS
/// indisponible), rendue comme un serveur injoignable.
#[derive(Debug)]
pub enum AppFeedFetcher {
    Https(CalendarFeedClient),
    Unavailable(String),
}

impl CalendarFeedFetcher for AppFeedFetcher {
    async fn fetch(
        &self,
        url: &FeedUrl,
        validators: &norelly_domain::calendar::subscription::FeedValidators,
    ) -> Result<FeedFetch, FeedError> {
        match self {
            Self::Https(client) => client.fetch(url, validators).await,
            Self::Unavailable(reason) => Err(FeedError::Network(reason.clone())),
        }
    }
}

/// Abonnements de l'application : stockage SQLite, client HTTPS des
/// flux, décodage iCalendar réel, trousseau des liens.
pub type AppSubscriptions =
    Subscriptions<SqliteCalendarStore, AppFeedFetcher, ICalendarCodec, FeedLinks>;

/// Abonnements et pilotage de leur planificateur.
#[derive(Debug)]
pub struct SubscriptionServices {
    subscriptions: Arc<AppSubscriptions>,
    pub control: Arc<SubscriptionControl>,
    started: AtomicBool,
}

impl SubscriptionServices {
    #[must_use]
    pub fn new(
        store: SqliteCalendarStore,
        client: Result<CalendarFeedClient, String>,
        secrets: FeedLinks,
    ) -> Self {
        let fetcher = match client {
            Ok(client) => AppFeedFetcher::Https(client),
            Err(reason) => AppFeedFetcher::Unavailable(reason),
        };
        Self {
            subscriptions: Arc::new(Subscriptions::new(store, fetcher, ICalendarCodec, secrets)),
            control: Arc::new(SubscriptionControl::default()),
            started: AtomicBool::new(false),
        }
    }

    fn get(&self) -> &Arc<AppSubscriptions> {
        &self.subscriptions
    }

    /// Lance, sans l'attendre, l'effacement du trousseau des liens des
    /// abonnements supprimés (après un désabonnement ou la suppression
    /// d'un agenda) : une invite de déverrouillage du trousseau ne retient
    /// pas la réponse à l'interface. Lancée pendant un autre effacement,
    /// elle lui est confiée (une passe de plus) et se termine aussitôt. Un
    /// échec est journalisé ; le lien reste à effacer, au plus tard au
    /// prochain démarrage. Arrêtée en route, la tâche reprend au démarrage
    /// suivant.
    pub fn forget_links_later(&self) -> tauri::async_runtime::JoinHandle<()> {
        let subscriptions = Arc::clone(&self.subscriptions);
        tauri::async_runtime::spawn(async move { subscriptions.forget_links_reported().await })
    }

    /// Lance le planificateur du rafraîchissement (une fois) ; les
    /// agendas mis à jour passent par `emit`.
    pub fn start(&self, emit: impl FnMut(Vec<CalendarId>) + Send + 'static) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        tauri::async_runtime::spawn(run_subscription_scheduler(
            Arc::clone(&self.subscriptions),
            Arc::clone(&self.control),
            system_now,
            emit,
        ));
    }
}

/// Événement d'agendas abonnés mis à jour en arrière-plan.
pub(crate) fn event_dto(calendars: &[CalendarId]) -> CalendarSubscriptionEventDto {
    CalendarSubscriptionEventDto {
        calendars: calendars
            .iter()
            .filter_map(|id| id32(id.get()).ok())
            .collect(),
    }
}

fn failure_dto(failure: FeedFailure) -> CalendarFeedFailureDto {
    match failure {
        FeedFailure::Unreachable => CalendarFeedFailureDto::Unreachable,
        FeedFailure::Timeout => CalendarFeedFailureDto::Timeout,
        FeedFailure::Certificate => CalendarFeedFailureDto::Certificate,
        FeedFailure::NotFound => CalendarFeedFailureDto::NotFound,
        FeedFailure::Unauthorized => CalendarFeedFailureDto::Unauthorized,
        FeedFailure::Server => CalendarFeedFailureDto::Server,
        FeedFailure::TooLarge => CalendarFeedFailureDto::TooLarge,
        FeedFailure::Redirect => CalendarFeedFailureDto::Redirect,
        FeedFailure::NotICalendar => CalendarFeedFailureDto::NotIcalendar,
        FeedFailure::TooManyEvents => CalendarFeedFailureDto::TooManyEvents,
        FeedFailure::LinkUnavailable => CalendarFeedFailureDto::LinkUnavailable,
    }
}

/// Abonnement pour l'interface : l'hôte du flux, jamais son adresse
/// complète.
pub(crate) fn subscription_dto(subscription: &Subscription) -> CalendarSubscriptionDto {
    CalendarSubscriptionDto {
        host: subscription.origin.authority(),
        last_success: subscription.last_success.map(|at| at.to_utc().to_string()),
        failure: subscription.failure.map(failure_dto),
    }
}

/// Récupération refusée, en code ; le détail brut ne contient jamais
/// l'adresse du flux.
fn feed_error(e: FeedError) -> IpcError {
    match e {
        FeedError::Certificate(detail) => {
            IpcError::new(ErrorCodeDto::CalendarFeedCertificate).with_detail(detail)
        }
        FeedError::Network(detail) => {
            IpcError::new(ErrorCodeDto::CalendarFeedUnreachable).with_detail(detail)
        }
        FeedError::Timeout | FeedError::Redirect => {
            IpcError::new(ErrorCodeDto::CalendarFeedUnreachable)
        }
        FeedError::NotFound => IpcError::new(ErrorCodeDto::CalendarFeedNotFound),
        FeedError::Unauthorized => IpcError::new(ErrorCodeDto::CalendarFeedRefused),
        FeedError::Server(code) => {
            IpcError::new(ErrorCodeDto::CalendarFeedServerError).with_detail(code)
        }
        FeedError::TooLarge => IpcError::new(ErrorCodeDto::CalendarFeedInvalid),
    }
}

/// Échec d'un abonnement, en code.
fn subscription_error(e: SubscriptionFailure) -> IpcError {
    match e {
        SubscriptionFailure::Calendar(CalendarError::NameTaken) => IpcError {
            field: Some(FieldDto::CalendarName),
            ..IpcError::new(ErrorCodeDto::CalendarExists)
        },
        SubscriptionFailure::Calendar(_) => IpcError::invalid(FieldDto::CalendarName),
        SubscriptionFailure::Subscription(SubscriptionError::AlreadySubscribed) => IpcError {
            field: Some(FieldDto::CalendarFeedUrl),
            ..IpcError::new(ErrorCodeDto::CalendarAlreadySubscribed)
        },
        SubscriptionFailure::Feed(e) => feed_error(e),
        SubscriptionFailure::Codec(_) => IpcError::new(ErrorCodeDto::CalendarFeedInvalid),
        SubscriptionFailure::Keyring(e) => {
            IpcError::new(ErrorCodeDto::SecretStore).with_detail(e.to_string())
        }
        SubscriptionFailure::LinkUnavailable => IpcError::new(ErrorCodeDto::SecretStore),
        SubscriptionFailure::Store(
            CalendarStoreError::NotSubscribed | CalendarStoreError::UnknownCalendar,
        ) => IpcError::not_found(FieldDto::Calendar),
        SubscriptionFailure::Store(e) => IpcError::storage(e),
    }
}

fn calendar_id(raw: u32) -> Result<CalendarId, IpcError> {
    CalendarId::new(i64::from(raw)).ok_or_else(|| IpcError::not_found(FieldDto::Calendar))
}

/// S'abonne à l'agenda publié au lien `url` (`webcal://` ou `https://`) :
/// nouvel agenda « Sur cet ordinateur », en lecture seule, nommé `name`
/// (vide : l'hôte du lien), de couleur `#rrggbb` `color`, rempli tout de
/// suite ; un lien injoignable ou illisible ne crée rien. Raté parce que
/// le trousseau a refusé le lien (hors verrouillage ou indisponibilité),
/// l'effacement des liens est relancé ensuite, sans attendre.
#[tauri::command]
#[specta::specta]
pub async fn subscribe_calendar(
    state: State<'_, AppState>,
    url: String,
    name: String,
    color: String,
) -> Result<CalendarDto, IpcError> {
    let url = FeedUrl::parse(&url).map_err(|_| IpcError::invalid(FieldDto::CalendarFeedUrl))?;
    let color =
        LabelColor::parse(&color).ok_or_else(|| IpcError::invalid(FieldDto::CalendarColor))?;
    let services = &state.subscriptions;
    let subscriptions = services.get();
    let stored = match subscriptions
        .subscribe(url, &name, color, system_now())
        .await
    {
        Ok(stored) => stored,
        Err(failure) => {
            // Lien peut-être rangé en partie, laissé à effacer.
            if failure.relaunches_forgetting() {
                services.forget_links_later();
            }
            return Err(subscription_error(failure));
        }
    };
    state.reminders.changed();
    services.control.changed();
    let mut dto = calendar_dto(&stored)?;
    // Agenda abonné : en lecture seule.
    dto.read_only = true;
    dto.subscription = subscriptions
        .store
        .subscriptions()
        .await
        .map_err(IpcError::storage)?
        .iter()
        .find(|s| s.calendar == stored.id)
        .map(subscription_dto);
    Ok(dto)
}

/// Rafraîchit maintenant l'agenda abonné `id` ; `true` si son contenu a
/// changé. Un échec garde la dernière version reçue.
#[tauri::command]
#[specta::specta]
pub async fn refresh_calendar_subscription(
    state: State<'_, AppState>,
    id: u32,
) -> Result<bool, IpcError> {
    let id = calendar_id(id)?;
    let services = &state.subscriptions;
    let outcome = services
        .get()
        .refresh(id, system_now())
        .await
        .map_err(subscription_error)?;
    services.control.changed();
    let updated = outcome == RefreshOutcome::Updated;
    if updated {
        state.reminders.changed();
    }
    Ok(updated)
}

/// Se désabonne de l'agenda abonné `id` : il disparaît avec ses
/// événements ; renvoie leur nombre. Son lien est effacé du trousseau
/// ensuite, sans attendre.
#[tauri::command]
#[specta::specta]
pub async fn unsubscribe_calendar(state: State<'_, AppState>, id: u32) -> Result<u32, IpcError> {
    let id = calendar_id(id)?;
    let n = state
        .subscriptions
        .get()
        .unsubscribe(id)
        .await
        .map_err(subscription_error)?;
    state.subscriptions.forget_links_later();
    state.reminders.changed();
    count(n)
}

#[cfg(test)]
mod tests;

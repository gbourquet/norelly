//! Abonnements aux agendas publiés par lien : s'abonner, rafraîchir
//! maintenant, se désabonner ; démarrage du planificateur du
//! rafraîchissement, qui émet [`CalendarSubscriptionEventDto`] quand un
//! agenda abonné a changé.
//!
//! Le lien reçu de l'interface est revalidé par le domaine
//! (`FeedUrl::parse` : `webcal://` traduit en `https://`, jamais en
//! clair), comme le nom (`subscription_name`) et la couleur
//! (`LabelColor::parse`). L'adresse complète du flux (souvent un jeton)
//! ne repart jamais vers l'interface ni dans un journal : seul son hôte
//! est montré. Les refus deviennent des codes (ADR-011).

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
use norelly_domain::ports::{CalendarStoreError, CalendarSubscriptionStore, FeedError};
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_webdav::CalendarFeedClient;
use tauri::State;

use super::reminders::system_now;
use super::{calendar_dto, count};
use crate::ipc::{
    CalendarDto, CalendarFeedFailureDto, CalendarSubscriptionDto, CalendarSubscriptionEventDto,
    ErrorCodeDto, FieldDto, IpcError, id32,
};
use crate::state::AppState;

/// Abonnements de l'application : stockage SQLite, client HTTPS des
/// flux, décodage iCalendar réel.
pub type AppSubscriptions = Subscriptions<SqliteCalendarStore, CalendarFeedClient, ICalendarCodec>;

/// Abonnements et pilotage de leur planificateur.
#[derive(Debug)]
pub struct SubscriptionServices {
    /// Abonnements, ou la raison de l'absence du client HTTPS (TLS
    /// indisponible).
    subscriptions: Result<Arc<AppSubscriptions>, String>,
    pub control: Arc<SubscriptionControl>,
    started: AtomicBool,
}

impl SubscriptionServices {
    #[must_use]
    pub fn new(store: SqliteCalendarStore, client: Result<CalendarFeedClient, String>) -> Self {
        Self {
            subscriptions: client.map(|fetcher| {
                Arc::new(Subscriptions {
                    store,
                    fetcher,
                    codec: ICalendarCodec,
                })
            }),
            control: Arc::new(SubscriptionControl::default()),
            started: AtomicBool::new(false),
        }
    }

    fn get(&self) -> Result<&Arc<AppSubscriptions>, IpcError> {
        self.subscriptions
            .as_ref()
            .map_err(|e| IpcError::new(ErrorCodeDto::CalendarFeedUnreachable).with_detail(e))
    }

    /// Lance le planificateur du rafraîchissement (une fois) ; les
    /// agendas mis à jour passent par `emit`.
    pub fn start(&self, emit: impl FnMut(Vec<CalendarId>) + Send + 'static) {
        let Ok(subscriptions) = &self.subscriptions else {
            return;
        };
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        tauri::async_runtime::spawn(run_subscription_scheduler(
            Arc::clone(subscriptions),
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
    }
}

/// Abonnement pour l'interface : l'hôte du flux, jamais son adresse
/// complète.
pub(crate) fn subscription_dto(subscription: &Subscription) -> CalendarSubscriptionDto {
    let origin = subscription.url.origin();
    CalendarSubscriptionDto {
        host: origin
            .strip_prefix("https://")
            .unwrap_or(&origin)
            .to_owned(),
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
/// suite ; un lien injoignable ou illisible ne crée rien.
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
    let subscriptions = services.get()?;
    let stored = subscriptions
        .subscribe(url, &name, color, system_now())
        .await
        .map_err(subscription_error)?;
    state.reminders.changed();
    services.control.changed();
    let mut dto = calendar_dto(&stored)?;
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
        .get()?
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
/// événements ; renvoie leur nombre.
#[tauri::command]
#[specta::specta]
pub async fn unsubscribe_calendar(state: State<'_, AppState>, id: u32) -> Result<u32, IpcError> {
    let id = calendar_id(id)?;
    let n = state
        .subscriptions
        .get()?
        .unsubscribe(id)
        .await
        .map_err(subscription_error)?;
    state.reminders.changed();
    count(n)
}

#[cfg(test)]
mod tests;

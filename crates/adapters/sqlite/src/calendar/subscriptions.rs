//! Abonnements aux agendas publiés par lien : `CalendarSubscriptionStore`.
//!
//! Un abonnement est une ligne de `calendar_subscriptions` liée à son
//! agenda. Le rafraîchissement remplace tout le contenu de l'agenda dans
//! une transaction : objets précédents supprimés, objets du flux écrits,
//! validateurs et instants à jour. L'adresse du flux (jeton compris)
//! n'est jamais journalisée : une ligne illisible est signalée par son
//! seul identifiant.

use norelly_domain::calendar::agenda::{Calendar, CalendarId, StoredCalendar};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::subscription::{FeedFailure, FeedUrl, FeedValidators, Subscription};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{CalendarStoreError, CalendarSubscriptionStore, StoreError};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{ObjectRow, SqliteCalendarStore, owner_column, skip_corrupted};
use crate::contact_lists::tolerant;
use crate::store_error;

/// L'agenda `calendar` est abonné : ses objets ne s'écrivent que par
/// le rafraîchissement.
pub(super) fn is_subscribed(c: &Connection, calendar: CalendarId) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM calendar_subscriptions WHERE calendar_id = ?1",
        [calendar.get()],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

/// Abonnement d'une ligne, revalidé par le domaine ; `None` (et signalé
/// une fois) si elle est illisible.
fn read_subscription(r: &Row<'_>) -> rusqlite::Result<Option<Subscription>> {
    let id: i64 = r.get(0)?;
    let fields = (
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, Option<String>>(2))?,
        tolerant(r.get::<_, Option<String>>(3))?,
        tolerant(r.get::<_, Option<i64>>(4))?,
        tolerant(r.get::<_, Option<i64>>(5))?,
        tolerant(r.get::<_, Option<String>>(6))?,
    );
    let (Some(url), Some(etag), Some(modified), Some(attempt), Some(success), Some(failure)) =
        fields
    else {
        skip_corrupted("calendar_subscriptions", id, &"type de colonne");
        return Ok(None);
    };
    let instant = |seconds: Option<i64>| seconds.and_then(|s| Instant::from_unix_seconds(s).ok());
    let (Some(calendar), Ok(url)) = (CalendarId::new(id), FeedUrl::parse(&url)) else {
        skip_corrupted("calendar_subscriptions", id, &"agenda ou adresse");
        return Ok(None);
    };
    Ok(Some(Subscription {
        calendar,
        url,
        validators: FeedValidators::new(etag.as_deref(), modified.as_deref()),
        last_attempt: instant(attempt),
        last_success: instant(success),
        failure: failure.as_deref().and_then(FeedFailure::from_code),
    }))
}

impl SqliteCalendarStore {
    /// Met à jour la ligne d'abonnement de `calendar` par `sql` (`?1` :
    /// l'agenda, `?2` : l'instant, `?3` : le code d'échec) ;
    /// `NotSubscribed` sans abonnement.
    async fn update_subscription(
        &self,
        calendar: CalendarId,
        sql: &'static str,
        at: Instant,
        failure: Option<FeedFailure>,
    ) -> Result<(), CalendarStoreError> {
        let changed = self
            .db
            .run(move |c| {
                c.execute(
                    sql,
                    params![
                        calendar.get(),
                        at.unix_seconds(),
                        failure.map(FeedFailure::code)
                    ],
                )
                .map_err(store_error)
            })
            .await?;
        if changed == 0 {
            return Err(CalendarStoreError::NotSubscribed);
        }
        Ok(())
    }
}

impl CalendarSubscriptionStore for SqliteCalendarStore {
    async fn create_subscription(
        &self,
        calendar: &Calendar,
        url: &FeedUrl,
    ) -> Result<StoredCalendar, CalendarStoreError> {
        let calendar = calendar.clone();
        let url = url.expose();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                tx.execute(
                    "INSERT INTO calendars (account_id, name, color, visible, is_primary) \
                     VALUES (?1, ?2, ?3, ?4, 0)",
                    params![
                        owner_column(calendar.owner),
                        calendar.name.as_str(),
                        calendar.color.to_hex(),
                        calendar.visible,
                    ],
                )
                .map_err(store_error)?;
                let raw = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO calendar_subscriptions (calendar_id, url) VALUES (?1, ?2)",
                    params![raw, url],
                )
                .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                let id = CalendarId::new(raw)
                    .ok_or_else(|| StoreError(format!("identifiant d'agenda {raw}")))?;
                Ok(StoredCalendar {
                    id,
                    calendar,
                    primary: false,
                })
            })
            .await
            .map_err(CalendarStoreError::from)
    }

    async fn subscriptions(&self) -> Result<Vec<Subscription>, StoreError> {
        self.db
            .read(|c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT calendar_id, url, etag, last_modified, last_attempt, \
                         last_success, failure \
                         FROM calendar_subscriptions ORDER BY calendar_id",
                    )
                    .map_err(store_error)?;
                let rows = stmt.query_map([], read_subscription).map_err(store_error)?;
                let mut listed = Vec::new();
                for row in rows {
                    listed.extend(row.map_err(store_error)?);
                }
                Ok(listed)
            })
            .await
    }

    async fn replace_feed(
        &self,
        calendar: CalendarId,
        objects: &[CalendarObject],
        validators: &FeedValidators,
        at: Instant,
    ) -> Result<(), CalendarStoreError> {
        let rows = objects
            .iter()
            .map(ObjectRow::of)
            .collect::<Result<Vec<_>, _>>()?;
        let etag = validators.etag().map(str::to_owned);
        let modified = validators.last_modified().map(str::to_owned);
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !is_subscribed(&tx, calendar)? {
                    return Ok(Err(CalendarStoreError::NotSubscribed));
                }
                tx.execute(
                    "DELETE FROM calendar_objects WHERE calendar_id = ?1",
                    [calendar.get()],
                )
                .map_err(store_error)?;
                for row in &rows {
                    tx.execute(
                        "INSERT INTO calendar_objects \
                         (calendar_id, uid, span_start, span_end, long_span) \
                         VALUES (?1, ?2, 0, NULL, 1)",
                        params![calendar.get(), row.uid],
                    )
                    .map_err(store_error)?;
                    let id = tx.last_insert_rowid();
                    row.write(&tx, id)?;
                }
                tx.execute(
                    "UPDATE calendar_subscriptions SET etag = ?2, last_modified = ?3, \
                     last_attempt = ?4, last_success = ?4, failure = NULL \
                     WHERE calendar_id = ?1",
                    params![calendar.get(), etag, modified, at.unix_seconds()],
                )
                .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }

    async fn record_feed_unchanged(
        &self,
        calendar: CalendarId,
        at: Instant,
    ) -> Result<(), CalendarStoreError> {
        self.update_subscription(
            calendar,
            "UPDATE calendar_subscriptions SET last_attempt = ?2, last_success = ?2, \
             failure = ?3 WHERE calendar_id = ?1",
            at,
            None,
        )
        .await
    }

    async fn record_feed_failure(
        &self,
        calendar: CalendarId,
        failure: FeedFailure,
        at: Instant,
    ) -> Result<(), CalendarStoreError> {
        self.update_subscription(
            calendar,
            "UPDATE calendar_subscriptions SET last_attempt = ?2, failure = ?3 \
             WHERE calendar_id = ?1",
            at,
            Some(failure),
        )
        .await
    }
}

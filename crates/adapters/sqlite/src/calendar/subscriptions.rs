//! Abonnements aux agendas publiés par lien : `CalendarSubscriptionStore`.
//!
//! Un abonnement est une ligne de `calendar_subscriptions` liée à son
//! agenda. Le rafraîchissement remplace tout le contenu de l'agenda dans
//! une transaction : objets précédents supprimés, objets du flux écrits,
//! validateurs et instants à jour.
//!
//! L'adresse du flux (souvent un jeton d'accès) n'entre jamais dans la
//! base : elle est rangée au trousseau par le cas d'usage. La ligne n'en
//! garde que l'origine (`https://hôte[:port]`, pour l'affichage) et une
//! empreinte SHA-256 de l'adresse mise en forme ([`feed_fingerprint`]),
//! unique : un même lien ne s'abonne qu'une fois, même par deux demandes
//! simultanées. Le lien est rangé au trousseau sous l'identifiant de la
//! ligne (`id`, `AUTOINCREMENT` : jamais repris, au contraire de celui de
//! l'agenda). Supprimer un abonnement, par quelque chemin que ce soit,
//! inscrit cet identifiant dans `calendar_feed_links_to_forget`
//! (déclencheur) : son lien reste à effacer du trousseau. Une ligne
//! illisible est signalée par son seul identifiant.

use std::fmt::Write as _;

use norelly_domain::calendar::agenda::{Calendar, CalendarId, StoredCalendar};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::subscription::{
    FeedFailure, FeedLinkId, FeedOrigin, FeedUrl, FeedValidators, Subscription,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{CalendarStoreError, CalendarSubscriptionStore, StoreError};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};

use super::{ObjectRow, SqliteCalendarStore, owner_column, skip_corrupted};
use crate::contact_lists::tolerant;
use crate::store_error;

/// Empreinte d'une adresse de flux : SHA-256, en hexadécimal minuscule, de
/// l'adresse mise en forme par le domaine ([`FeedUrl::parse`] : les
/// écritures d'un même lien ont la même). Elle reconnaît un lien déjà
/// abonné sans le garder.
pub(crate) fn feed_fingerprint(url: &FeedUrl) -> String {
    let digest = Sha256::digest(url.expose().expose().as_bytes());
    digest.iter().fold(String::with_capacity(64), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

/// Violation de l'index unique des empreintes : déjà abonné.
fn is_unique_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(e, _) if e.code == ErrorCode::ConstraintViolation
    )
}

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
    let link: i64 = r.get(7)?;
    let fields = (
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, Option<String>>(2))?,
        tolerant(r.get::<_, Option<String>>(3))?,
        tolerant(r.get::<_, Option<i64>>(4))?,
        tolerant(r.get::<_, Option<i64>>(5))?,
        tolerant(r.get::<_, Option<String>>(6))?,
    );
    let (Some(origin), Some(etag), Some(modified), Some(attempt), Some(success), Some(failure)) =
        fields
    else {
        skip_corrupted("calendar_subscriptions", id, &"type de colonne");
        return Ok(None);
    };
    let instant = |seconds: Option<i64>| seconds.and_then(|s| Instant::from_unix_seconds(s).ok());
    let (Some(calendar), Some(link), Some(origin)) = (
        CalendarId::new(id),
        FeedLinkId::new(link),
        FeedOrigin::parse(&origin),
    ) else {
        skip_corrupted("calendar_subscriptions", id, &"agenda, lien ou origine");
        return Ok(None);
    };
    Ok(Some(Subscription {
        calendar,
        link,
        origin,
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
    ) -> Result<(StoredCalendar, FeedLinkId), CalendarStoreError> {
        let calendar = calendar.clone();
        let origin = url.origin().to_string();
        let fingerprint = feed_fingerprint(url);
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
                if let Err(e) = tx.execute(
                    "INSERT INTO calendar_subscriptions (calendar_id, origin, fingerprint) \
                     VALUES (?1, ?2, ?3)",
                    params![raw, origin, fingerprint],
                ) {
                    // La transaction abandonnée retire aussi l'agenda.
                    return Ok(Err(if is_unique_violation(&e) {
                        CalendarStoreError::AlreadySubscribed
                    } else {
                        CalendarStoreError::Store(store_error(e))
                    }));
                }
                // Identifiant du lien : jamais repris (AUTOINCREMENT), même
                // quand l'agenda reprend celui d'un agenda supprimé.
                let raw_link = tx.last_insert_rowid();
                tx.commit().map_err(store_error)?;
                let id = CalendarId::new(raw)
                    .ok_or_else(|| StoreError(format!("identifiant d'agenda {raw}")))?;
                let link = FeedLinkId::new(raw_link)
                    .ok_or_else(|| StoreError(format!("identifiant de lien {raw_link}")))?;
                Ok(Ok((
                    StoredCalendar {
                        id,
                        calendar,
                        primary: false,
                    },
                    link,
                )))
            })
            .await?
    }

    async fn is_subscribed_to(&self, url: &FeedUrl) -> Result<bool, StoreError> {
        let fingerprint = feed_fingerprint(url);
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT 1 FROM calendar_subscriptions WHERE fingerprint = ?1",
                    [fingerprint],
                    |_| Ok(()),
                )
                .optional()
                .map(|found| found.is_some())
                .map_err(store_error)
            })
            .await
    }

    async fn subscriptions(&self) -> Result<Vec<Subscription>, StoreError> {
        self.db
            .read(|c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT calendar_id, origin, etag, last_modified, last_attempt, \
                         last_success, failure, id \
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

    async fn forgotten_feed_links(&self) -> Result<Vec<FeedLinkId>, StoreError> {
        self.db
            .read(|c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT f.link_id FROM calendar_feed_links_to_forget f \
                         WHERE NOT EXISTS (SELECT 1 FROM calendar_subscriptions s \
                         WHERE s.id = f.link_id) \
                         ORDER BY f.link_id",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, i64>(0))
                    .map_err(store_error)?;
                let mut listed = Vec::new();
                for row in rows {
                    listed.extend(FeedLinkId::new(row.map_err(store_error)?));
                }
                Ok(listed)
            })
            .await
    }

    async fn feed_link_forgotten(&self, link: FeedLinkId) -> Result<(), StoreError> {
        self.db
            .run(move |c| {
                c.execute(
                    "DELETE FROM calendar_feed_links_to_forget WHERE link_id = ?1",
                    [link.get()],
                )
                .map(|_| ())
                .map_err(store_error)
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

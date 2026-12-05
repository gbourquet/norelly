//! Agenda en ligne par CalDAV (ADR-019) : `CalendarSyncStore`.
//!
//! Tables de la migration 37 : `caldav_accounts` (réglages et dernière
//! synchronisation d'un compte), `caldav_calendars` (agendas reliés),
//! `caldav_resources` (ressources connues du serveur). La révision et la
//! date de modification d'un objet sont posées par déclencheur à chaque
//! écriture, quel que soit le chemin ; la suppression d'un objet relié
//! date sa ressource (déclencheur). Le mot de passe n'est jamais ici.
//!
//! Les reprises du serveur ([`CalendarSyncStore::pull`],
//! [`CalendarSyncStore::remove_pulled`]) écrivent l'objet et sa ressource
//! dans une même transaction, à condition que l'objet n'ait pas changé
//! ici depuis la lecture (révision attendue) : une modification faite
//! entre-temps n'est jamais écrasée.

use std::collections::HashMap;

use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::event::{MAX_EVENT_UID_CHARS, MAX_OPAQUE_PROPERTIES_BYTES};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::remote::{
    CTag, CalendarSyncReport, CollectionState, DavUrl, DavUsername, ETag, Href, LinkTarget,
    LocalObject, LocalObjects, PlannedLink, RemoteCalendarLink, RemoteCalendarSettings,
    RemoteResource, RemoteService, ResourceLink, ResourceState, SyncFailure, SyncToken,
};
use norelly_domain::ports::{
    CalendarSyncRecord, CalendarSyncStore, CalendarSyncStoreError, StoreError,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::{
    EventRow, ObjectRow, SqliteCalendarStore, build, event_rows, insert_object,
    max_event_data_bytes, object_id, owner_column, skip_corrupted,
};
use crate::contact_lists::tolerant;
use crate::store_error;

/// Lignes d'événements des objets de l'agenda `?1`, colonnes bornées :
/// JSON à `?2` octets, propriétés inconnues à `?3`, `UID` à `?4` ; une
/// colonne au-delà n'est pas chargée (`octet_length` compte les octets
/// sans lire le contenu) et rend la ligne illisible.
const LOCAL_EVENTS: &str = "SELECT o.id, o.calendar_id, \
         CASE WHEN octet_length(o.uid) <= ?4 THEN o.uid END, e.position, \
         CASE WHEN octet_length(e.data) <= ?2 THEN e.data END, \
         CASE WHEN octet_length(e.extra) <= ?3 THEN e.extra END, \
         octet_length(e.data) > ?2 \
     FROM calendar_objects o \
     JOIN calendar_events e ON e.object_id = o.id \
     WHERE o.calendar_id = ?1 \
     ORDER BY o.id, e.position";

/// Octets au plus des propriétés inconnues d'un événement
/// ([`MAX_OPAQUE_PROPERTIES_BYTES`]).
fn max_extra_bytes() -> i64 {
    i64::try_from(MAX_OPAQUE_PROPERTIES_BYTES).unwrap_or(i64::MAX)
}

/// Octets au plus d'un `UID` que le domaine accepte :
/// [`MAX_EVENT_UID_CHARS`] caractères de quatre octets.
fn max_uid_bytes() -> i64 {
    i64::try_from(4 * MAX_EVENT_UID_CHARS).unwrap_or(i64::MAX)
}

/// Objets relus de lignes d'événements triées par objet puis position,
/// par identifiant ; un objet dont une ligne est illisible ou refusée est
/// écarté (journalisé).
fn assemble_by_object(rows: Vec<(i64, Option<EventRow>)>) -> HashMap<i64, CalendarObject> {
    let mut objects = HashMap::new();
    let mut rows = rows.into_iter().peekable();
    while let Some((object, first)) = rows.next() {
        let mut group = vec![first];
        while let Some((_, next)) = rows.next_if(|(id, _)| *id == object) {
            group.push(next);
        }
        match build(group) {
            Ok(entry) => {
                objects.insert(object, entry.object);
            }
            Err(defect) => skip_corrupted("calendar_objects", object, &defect),
        }
    }
    objects
}

/// L'agenda `calendar` est relié à un agenda du serveur en lecture seule.
pub(super) fn is_remote_read_only(
    c: &Connection,
    calendar: CalendarId,
) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM caldav_calendars WHERE calendar_id = ?1 AND writable = 0",
        [calendar.get()],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

fn is_linked(c: &Connection, calendar: CalendarId) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM caldav_calendars WHERE calendar_id = ?1",
        [calendar.get()],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

/// Révision de l'objet `uid` de `calendar` et son identifiant, s'il existe.
fn revision(
    c: &Connection,
    calendar: CalendarId,
    uid: &str,
) -> Result<Option<(i64, i64)>, StoreError> {
    c.query_row(
        "SELECT id, revision FROM calendar_objects WHERE calendar_id = ?1 AND uid = ?2",
        params![calendar.get(), uid],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(store_error)
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn uncount(n: i64) -> usize {
    usize::try_from(n).unwrap_or(0)
}

/// Relie la ressource `link` (objet `object` ou aucun) : une ressource
/// reliée remplace celle qui l'était au même objet.
fn upsert_resource(
    tx: &Transaction<'_>,
    calendar: CalendarId,
    link: &ResourceLink,
    object: Option<i64>,
) -> Result<(), StoreError> {
    if let Some(object) = object {
        tx.execute(
            "DELETE FROM caldav_resources \
             WHERE calendar_id = ?1 AND object_id = ?2 AND href <> ?3",
            params![calendar.get(), object, link.href.as_str()],
        )
        .map_err(store_error)?;
    }
    let deleted_at = match link.state {
        ResourceState::Deleted { at } => Some(at),
        ResourceState::Linked | ResourceState::Ignored => None,
    };
    tx.execute(
        "INSERT INTO caldav_resources \
         (calendar_id, href, etag, uid, object_id, deleted_at, synced_revision) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (calendar_id, href) DO UPDATE SET etag = excluded.etag, \
         uid = excluded.uid, object_id = excluded.object_id, \
         deleted_at = excluded.deleted_at, synced_revision = excluded.synced_revision",
        params![
            calendar.get(),
            link.href.as_str(),
            link.etag.as_str(),
            link.uid,
            object,
            deleted_at,
            link.synced_revision
        ],
    )
    .map_err(store_error)?;
    Ok(())
}

/// Agenda relié d'une ligne (`calendar_id`, `url`, `writable`,
/// `supports_sync`, `sync_token`, `ctag`, `linked_at`), revalidé ; `None`
/// (et signalé) s'il est illisible.
fn read_link(r: &Row<'_>) -> rusqlite::Result<Option<RemoteCalendarLink>> {
    let id: i64 = r.get(0)?;
    let fields = (
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, bool>(2))?,
        tolerant(r.get::<_, bool>(3))?,
        tolerant(r.get::<_, Option<String>>(4))?,
        tolerant(r.get::<_, Option<String>>(5))?,
        tolerant(r.get::<_, i64>(6))?,
    );
    let link = match fields {
        (
            Some(url),
            Some(writable),
            Some(supports_sync),
            Some(token),
            Some(ctag),
            Some(linked_at),
        ) => CalendarId::new(id)
            .zip(DavUrl::parse(&url).ok())
            .map(|(calendar, url)| RemoteCalendarLink {
                calendar,
                url,
                writable,
                supports_sync,
                state: CollectionState {
                    ctag: ctag.as_deref().and_then(CTag::parse),
                    sync_token: token.as_deref().and_then(SyncToken::parse),
                },
                linked_at,
            }),
        _ => None,
    };
    if link.is_none() {
        skip_corrupted("caldav_calendars", id, &"agenda relié illisible");
    }
    Ok(link)
}

/// Ressource d'une ligne (`rowid`, `href`, `etag`, `uid`, `object_id`,
/// `deleted_at`, `synced_revision`) ; `None` (et signalée) si illisible.
fn read_resource(r: &Row<'_>) -> rusqlite::Result<Option<ResourceLink>> {
    let row: i64 = r.get(0)?;
    let fields = (
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, String>(2))?,
        tolerant(r.get::<_, Option<String>>(3))?,
        tolerant(r.get::<_, Option<i64>>(4))?,
        tolerant(r.get::<_, Option<i64>>(5))?,
        tolerant(r.get::<_, i64>(6))?,
    );
    let link = match fields {
        (Some(href), Some(etag), Some(uid), Some(object), Some(deleted), Some(synced)) => {
            Href::parse(&href)
                .ok()
                .zip(ETag::parse(&etag))
                .map(|(href, etag)| ResourceLink {
                    href,
                    etag,
                    uid,
                    state: match (object, deleted) {
                        (Some(_), _) => ResourceState::Linked,
                        (None, Some(at)) => ResourceState::Deleted { at },
                        (None, None) => ResourceState::Ignored,
                    },
                    synced_revision: synced,
                })
        }
        _ => None,
    };
    if link.is_none() {
        skip_corrupted("caldav_resources", row, &"ressource illisible");
    }
    Ok(link)
}

impl CalendarSyncStore for SqliteCalendarStore {
    async fn linked_accounts(&self) -> Result<Vec<AccountId>, StoreError> {
        self.db
            .read(|c| {
                let mut stmt = c
                    .prepare_cached("SELECT account_id FROM caldav_accounts ORDER BY account_id")
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, i64>(0))
                    .map_err(store_error)?;
                let ids: Vec<i64> = rows.collect::<Result<_, _>>().map_err(store_error)?;
                Ok(ids
                    .into_iter()
                    .filter_map(|id| AccountId::new(id).ok())
                    .collect())
            })
            .await
    }

    async fn settings(
        &self,
        account: AccountId,
    ) -> Result<Option<RemoteCalendarSettings>, StoreError> {
        let row = self
            .db
            .read(move |c| {
                c.query_row(
                    "SELECT service, server, username FROM caldav_accounts WHERE account_id = ?1",
                    [account.get()],
                    |r| {
                        Ok((
                            tolerant(r.get::<_, String>(0))?,
                            tolerant(r.get::<_, String>(1))?,
                            tolerant(r.get::<_, String>(2))?,
                        ))
                    },
                )
                .optional()
                .map_err(store_error)
            })
            .await?;
        let Some(fields) = row else {
            return Ok(None);
        };
        let settings = match fields {
            (Some(service), Some(server), Some(username)) => RemoteService::parse(&service)
                .zip(DavUrl::parse(&server).ok())
                .zip(DavUsername::parse(&username).ok())
                .map(|((service, server), username)| {
                    RemoteCalendarSettings::new(service, server, username)
                }),
            _ => None,
        };
        settings
            .map(Some)
            .ok_or_else(|| StoreError("réglages de l'agenda en ligne illisibles".into()))
    }

    async fn link(
        &self,
        account: AccountId,
        settings: &RemoteCalendarSettings,
        links: &[PlannedLink],
    ) -> Result<Vec<RemoteCalendarLink>, CalendarSyncStoreError> {
        let settings = settings.clone();
        let links = links.to_vec();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let linked = tx
                    .query_row(
                        "SELECT 1 FROM caldav_accounts WHERE account_id = ?1",
                        [account.get()],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(store_error)?;
                if linked.is_some() {
                    return Ok(Err(CalendarSyncStoreError::AlreadyLinked));
                }
                let primary: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM calendars WHERE account_id = ?1 AND is_primary = 1",
                        [account.get()],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(store_error)?;
                let Some(primary) = primary.and_then(CalendarId::new) else {
                    return Ok(Err(CalendarSyncStoreError::UnknownAccount));
                };
                tx.execute(
                    "INSERT INTO caldav_accounts (account_id, service, server, username) \
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        account.get(),
                        settings.service().as_str(),
                        settings.server().to_string(),
                        settings.username().as_str()
                    ],
                )
                .map_err(store_error)?;
                let mut out = Vec::with_capacity(links.len());
                for planned in &links {
                    let calendar = match &planned.target {
                        LinkTarget::Primary => primary,
                        LinkTarget::New(calendar) => {
                            tx.execute(
                                "INSERT INTO calendars \
                                 (account_id, name, color, visible, is_primary) \
                                 VALUES (?1, ?2, ?3, ?4, 0)",
                                params![
                                    owner_column(calendar.owner),
                                    calendar.name.as_str(),
                                    calendar.color.to_hex(),
                                    calendar.visible
                                ],
                            )
                            .map_err(store_error)?;
                            let raw = tx.last_insert_rowid();
                            CalendarId::new(raw)
                                .ok_or_else(|| StoreError(format!("identifiant d'agenda {raw}")))?
                        }
                    };
                    let url = planned.remote.url.collection();
                    let linked_at: i64 = tx
                        .query_row(
                            "INSERT INTO caldav_calendars \
                             (calendar_id, account_id, url, writable, supports_sync, linked_at) \
                             VALUES (?1, ?2, ?3, ?4, ?5, unixepoch()) RETURNING linked_at",
                            params![
                                calendar.get(),
                                account.get(),
                                url.to_string(),
                                planned.remote.writable,
                                planned.remote.supports_sync
                            ],
                            |r| r.get(0),
                        )
                        .map_err(store_error)?;
                    out.push(RemoteCalendarLink {
                        calendar,
                        url,
                        writable: planned.remote.writable,
                        supports_sync: planned.remote.supports_sync,
                        state: CollectionState::default(),
                        linked_at,
                    });
                }
                tx.commit().map_err(store_error)?;
                Ok(Ok(out))
            })
            .await?
    }

    async fn unlink(&self, account: AccountId) -> Result<(), StoreError> {
        self.db
            .run(move |c| {
                // Agendas et ressources reliés suivent (ON DELETE CASCADE).
                c.execute(
                    "DELETE FROM caldav_accounts WHERE account_id = ?1",
                    [account.get()],
                )
                .map_err(store_error)?;
                Ok(())
            })
            .await
    }

    async fn remote_calendars(
        &self,
        account: AccountId,
    ) -> Result<Vec<RemoteCalendarLink>, StoreError> {
        self.db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT calendar_id, url, writable, supports_sync, sync_token, ctag, \
                         linked_at FROM caldav_calendars WHERE account_id = ?1 ORDER BY calendar_id",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([account.get()], read_link)
                    .map_err(store_error)?;
                let links: Vec<Option<RemoteCalendarLink>> =
                    rows.collect::<Result<_, _>>().map_err(store_error)?;
                Ok(links.into_iter().flatten().collect())
            })
            .await
    }

    async fn save_collection_state(
        &self,
        calendar: CalendarId,
        collection: &CollectionState,
    ) -> Result<(), CalendarSyncStoreError> {
        let ctag = collection.ctag.as_ref().map(|t| t.as_str().to_owned());
        let token = collection
            .sync_token
            .as_ref()
            .map(|t| t.as_str().to_owned());
        let changed = self
            .db
            .run(move |c| {
                c.execute(
                    "UPDATE caldav_calendars SET ctag = ?2, sync_token = ?3 \
                     WHERE calendar_id = ?1",
                    params![calendar.get(), ctag, token],
                )
                .map_err(store_error)
            })
            .await?;
        if changed == 0 {
            return Err(CalendarSyncStoreError::NotLinked);
        }
        Ok(())
    }

    async fn resources(&self, calendar: CalendarId) -> Result<Vec<ResourceLink>, StoreError> {
        self.db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT rowid, href, etag, uid, object_id, deleted_at, synced_revision \
                         FROM caldav_resources WHERE calendar_id = ?1 ORDER BY href",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([calendar.get()], read_resource)
                    .map_err(store_error)?;
                let links: Vec<Option<ResourceLink>> =
                    rows.collect::<Result<_, _>>().map_err(store_error)?;
                Ok(links.into_iter().flatten().collect())
            })
            .await
    }

    async fn local_objects(&self, calendar: CalendarId) -> Result<LocalObjects, StoreError> {
        let (rows, objects) = self
            .db
            .read(move |c| {
                let rows = event_rows(
                    c,
                    LOCAL_EVENTS,
                    params![
                        calendar.get(),
                        max_event_data_bytes(),
                        max_extra_bytes(),
                        max_uid_bytes()
                    ],
                )?;
                let mut stmt = c
                    .prepare_cached(
                        "SELECT id, CASE WHEN octet_length(uid) <= ?2 THEN uid END, \
                         revision, modified_at FROM calendar_objects \
                         WHERE calendar_id = ?1 ORDER BY id",
                    )
                    .map_err(store_error)?;
                let objects = stmt
                    .query_map(params![calendar.get(), max_uid_bytes()], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            tolerant(r.get::<_, String>(1))?,
                            tolerant(r.get::<_, i64>(2))?.unwrap_or(0),
                            tolerant(r.get::<_, i64>(3))?.unwrap_or(0),
                        ))
                    })
                    .map_err(store_error)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(store_error)?;
                Ok((rows, objects))
            })
            .await?;
        let mut built = assemble_by_object(rows);
        let mut local = LocalObjects::readable(Vec::new());
        for (id, uid, revision, modified_at) in objects {
            match (built.remove(&id), uid) {
                (Some(object), _) => local.objects.push(LocalObject {
                    object,
                    revision,
                    modified_at,
                }),
                (None, Some(uid)) => local.unreadable.push(uid),
                (None, None) => local.unnamed = true,
            }
        }
        Ok(local)
    }

    async fn pull(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
        expected: Option<i64>,
        resource: &RemoteResource,
    ) -> Result<bool, CalendarSyncStoreError> {
        let row = ObjectRow::of(object)?;
        let resource = resource.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !is_linked(&tx, calendar)? {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let current = revision(&tx, calendar, &row.uid)?;
                if current.map(|(_, r)| r) != expected {
                    return Ok(Ok(false));
                }
                let id = match current {
                    Some((id, _)) => id,
                    None => insert_object(&tx, calendar, &row.uid)?,
                };
                row.write(&tx, id)?;
                let synced = revision(&tx, calendar, &row.uid)?.map_or(0, |(_, r)| r);
                upsert_resource(
                    &tx,
                    calendar,
                    &ResourceLink {
                        href: resource.href,
                        etag: resource.etag,
                        uid: Some(row.uid.clone()),
                        state: ResourceState::Linked,
                        synced_revision: synced,
                    },
                    Some(id),
                )?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(true))
            })
            .await?
    }

    async fn remove_pulled(
        &self,
        calendar: CalendarId,
        uid: &str,
        expected: i64,
        href: &Href,
    ) -> Result<bool, CalendarSyncStoreError> {
        let uid = uid.to_owned();
        let href = href.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !is_linked(&tx, calendar)? {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let Some((id, current)) = revision(&tx, calendar, &uid)? else {
                    return Ok(Ok(false));
                };
                if current != expected {
                    return Ok(Ok(false));
                }
                // La ressource d'abord : la suppression de l'objet ne la
                // date pas (elle est supprimée sur le serveur).
                tx.execute(
                    "DELETE FROM caldav_resources WHERE calendar_id = ?1 AND href = ?2",
                    params![calendar.get(), href.as_str()],
                )
                .map_err(store_error)?;
                tx.execute("DELETE FROM calendar_objects WHERE id = ?1", [id])
                    .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(true))
            })
            .await?
    }

    async fn save_resource(
        &self,
        calendar: CalendarId,
        link: &ResourceLink,
    ) -> Result<(), CalendarSyncStoreError> {
        let mut link = link.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !is_linked(&tx, calendar)? {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let object = match (&link.state, &link.uid) {
                    (ResourceState::Linked, Some(uid)) => object_id(&tx, calendar, uid)?,
                    _ => None,
                };
                if link.state == ResourceState::Linked && object.is_none() {
                    // Objet absent : la ressource n'est reliée à rien.
                    link.state = ResourceState::Ignored;
                }
                upsert_resource(&tx, calendar, &link, object)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }

    async fn forget_resource(&self, calendar: CalendarId, href: &Href) -> Result<(), StoreError> {
        let href = href.clone();
        self.db
            .run(move |c| {
                c.execute(
                    "DELETE FROM caldav_resources WHERE calendar_id = ?1 AND href = ?2",
                    params![calendar.get(), href.as_str()],
                )
                .map_err(store_error)?;
                Ok(())
            })
            .await
    }

    async fn record_sync(
        &self,
        account: AccountId,
        record: &CalendarSyncRecord,
    ) -> Result<(), StoreError> {
        let (report, failure) = match record.outcome {
            Ok(report) => (report, None),
            Err(failure) => (CalendarSyncReport::default(), Some(failure.as_str())),
        };
        let at = record.at;
        self.db
            .run(move |c| {
                c.execute(
                    "UPDATE caldav_accounts SET last_sync_at = ?2, pulled = ?3, pushed = ?4, \
                     skipped = ?5, failure = ?6 WHERE account_id = ?1",
                    params![
                        account.get(),
                        at,
                        count(report.pulled),
                        count(report.pushed),
                        count(report.skipped),
                        failure
                    ],
                )
                .map_err(store_error)?;
                Ok(())
            })
            .await
    }

    async fn last_sync(
        &self,
        account: AccountId,
    ) -> Result<Option<CalendarSyncRecord>, StoreError> {
        let row = self
            .db
            .read(move |c| {
                c.query_row(
                    "SELECT last_sync_at, pulled, pushed, skipped, failure FROM caldav_accounts \
                     WHERE account_id = ?1 AND last_sync_at IS NOT NULL",
                    [account.get()],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, Option<String>>(4)?,
                        ))
                    },
                )
                .optional()
                .map_err(store_error)
            })
            .await?;
        Ok(row.map(
            |(at, pulled, pushed, skipped, failure)| CalendarSyncRecord {
                at,
                outcome: match failure {
                    // Code inconnu (base d'une version plus récente) : réponse
                    // invalide.
                    Some(code) => Err(SyncFailure::parse(&code).unwrap_or(SyncFailure::Protocol)),
                    None => Ok(CalendarSyncReport {
                        pulled: uncount(pulled),
                        pushed: uncount(pushed),
                        skipped: uncount(skipped),
                    }),
                },
            },
        ))
    }
}

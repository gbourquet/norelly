//! Agenda (ADR-018) : `CalendarStore` et `CalendarQuery`.
//!
//! Un objet d'agenda (événement seul, ou série et ses occurrences
//! modifiées) est une ligne de `calendar_objects` et ses événements dans
//! `calendar_events` ([`record`] : JSON relu et revalidé par le domaine).
//! Les séries sont gardées comme règle et exceptions ; les occurrences
//! sont calculées à la lecture par le cas d'usage.
//!
//! Lecture par période : chaque objet garde la plage où peuvent tomber
//! ses occurrences ([`CalendarObject::span`]). Les plages courtes
//! (au plus [`LONG_SPAN_SECONDS`]) se cherchent par un intervalle étroit
//! de leur début, dans l'index ; les longues (séries, longs événements)
//! sont peu nombreuses et parcourues à part.
//!
//! Un agenda ou un objet illisible (base modifiée à la main) est écarté
//! de la lecture et signalé une fois dans le journal, sans son contenu ;
//! il se remplace et se supprime normalement.

pub(crate) mod record;
mod remote;
mod scheduling;
mod search;
mod sharing;
mod subscriptions;

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{
    Calendar, CalendarId, CalendarName, CalendarOwner, StoredCalendar,
};
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarEntry, CalendarQuery, CalendarStore, CalendarStoreError, CalendarSummary, StoreError,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::contact_lists::tolerant;
use crate::{Database, store_error};

/// Plage au-delà de laquelle un objet est « long » (colonne `long_span`),
/// en secondes : deux semaines. La changer demande une migration qui
/// recalcule la colonne.
const LONG_SPAN_SECONDS: i64 = 14 * 86_400;

/// Agendas et objets déjà signalés comme illisibles : chacun n'est
/// journalisé qu'une fois par lancement.
static REPORTED: Mutex<BTreeSet<(&'static str, i64)>> = Mutex::new(BTreeSet::new());

/// Ligne `id` de `table` écartée de la lecture. Seuls son identifiant et
/// la nature du défaut sont journalisés, jamais son contenu.
fn skip_corrupted(table: &'static str, id: i64, defect: &dyn std::fmt::Display) {
    let first = REPORTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert((table, id));
    if first {
        tracing::warn!(table, id, %defect, "ligne d'agenda illisible écartée");
    }
}

/// Stockage SQLite de l'agenda.
#[derive(Debug, Clone)]
pub struct SqliteCalendarStore {
    db: Database,
}

impl SqliteCalendarStore {
    #[must_use]
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

// ---------------------------------------------------------------------
// Écriture
// ---------------------------------------------------------------------

/// Objet prêt à écrire : plage et événements encodés.
struct ObjectRow {
    uid: String,
    span_start: i64,
    span_end: Option<i64>,
    long_span: bool,
    /// Position (0 : principal), JSON, propriétés inconnues.
    events: Vec<(i64, String, String)>,
}

impl ObjectRow {
    fn of(object: &CalendarObject) -> Result<Self, StoreError> {
        let span = object.span();
        let span_start = span.start.unix_seconds();
        let span_end = span.end.map(|end| end.unix_seconds());
        let long_span = span_end.is_none_or(|end| end - span_start > LONG_SPAN_SECONDS);
        let mut events = Vec::with_capacity(object.overrides().len() + 1);
        if let Some(master) = object.master() {
            events.push((
                0,
                record::encode(master)?,
                master.input().extra.as_str().to_owned(),
            ));
        }
        for (rank, event) in (1_i64..).zip(object.overrides()) {
            events.push((
                rank,
                record::encode(event)?,
                event.input().extra.as_str().to_owned(),
            ));
        }
        Ok(Self {
            uid: object.uid().to_owned(),
            span_start,
            span_end,
            long_span,
            events,
        })
    }

    /// Plage et événements de l'objet `id` (ses anciens événements
    /// remplacés).
    fn write(&self, tx: &Transaction<'_>, id: i64) -> Result<(), StoreError> {
        tx.execute(
            "UPDATE calendar_objects SET span_start = ?2, span_end = ?3, long_span = ?4 \
             WHERE id = ?1",
            params![id, self.span_start, self.span_end, self.long_span],
        )
        .map_err(store_error)?;
        tx.execute("DELETE FROM calendar_events WHERE object_id = ?1", [id])
            .map_err(store_error)?;
        let mut insert = tx
            .prepare_cached(
                "INSERT INTO calendar_events (object_id, position, data, extra) \
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .map_err(store_error)?;
        for (position, data, extra) in &self.events {
            insert
                .execute(params![id, position, data, extra])
                .map_err(store_error)?;
        }
        Ok(())
    }
}

fn calendar_exists(c: &Connection, id: CalendarId) -> Result<bool, StoreError> {
    c.query_row("SELECT 1 FROM calendars WHERE id = ?1", [id.get()], |_| {
        Ok(())
    })
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

fn object_id(c: &Connection, calendar: CalendarId, uid: &str) -> Result<Option<i64>, StoreError> {
    c.query_row(
        "SELECT id FROM calendar_objects WHERE calendar_id = ?1 AND uid = ?2",
        params![calendar.get(), uid],
        |r| r.get(0),
    )
    .optional()
    .map_err(store_error)
}

/// Ligne d'un nouvel objet `uid` de l'agenda `calendar`, sans
/// événement ni plage (à écrire ensuite par [`ObjectRow::write`]).
fn insert_object(tx: &Transaction<'_>, calendar: CalendarId, uid: &str) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO calendar_objects \
         (calendar_id, uid, span_start, span_end, long_span) \
         VALUES (?1, ?2, 0, NULL, 1)",
        params![calendar.get(), uid],
    )
    .map_err(store_error)?;
    Ok(tx.last_insert_rowid())
}

/// Les objets de `calendar` ne s'écrivent pas un par un : agenda abonné
/// (rafraîchi par son flux) ou relié à un agenda du serveur en lecture
/// seule (écrit par la synchronisation).
fn is_read_only(c: &Connection, calendar: CalendarId) -> Result<bool, StoreError> {
    Ok(subscriptions::is_subscribed(c, calendar)? || remote::is_remote_read_only(c, calendar)?)
}

fn owner_column(owner: CalendarOwner) -> Option<i64> {
    match owner {
        CalendarOwner::ThisComputer => None,
        CalendarOwner::Account(id) => Some(id.get()),
    }
}

impl SqliteCalendarStore {
    /// Met à jour une colonne de l'agenda `id` par `sql` (`?1` : l'agenda,
    /// `?2` : la valeur).
    async fn update_calendar(
        &self,
        id: CalendarId,
        sql: &'static str,
        value: rusqlite::types::Value,
    ) -> Result<(), CalendarStoreError> {
        let changed = self
            .db
            .run(move |c| {
                c.execute(sql, params![id.get(), value])
                    .map_err(store_error)
            })
            .await?;
        if changed == 0 {
            return Err(CalendarStoreError::UnknownCalendar);
        }
        Ok(())
    }
}

impl CalendarStore for SqliteCalendarStore {
    async fn create_calendar(
        &self,
        calendar: &Calendar,
        primary: bool,
    ) -> Result<StoredCalendar, CalendarStoreError> {
        let calendar = calendar.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let owner = owner_column(calendar.owner);
                if primary {
                    let taken = tx
                        .query_row(
                            "SELECT 1 FROM calendars \
                             WHERE is_primary = 1 AND coalesce(account_id, 0) = coalesce(?1, 0)",
                            [owner],
                            |_| Ok(()),
                        )
                        .optional()
                        .map_err(store_error)?;
                    if taken.is_some() {
                        return Ok(Err(CalendarStoreError::DuplicatePrimary));
                    }
                }
                tx.execute(
                    "INSERT INTO calendars (account_id, name, color, visible, is_primary) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        owner,
                        calendar.name.as_str(),
                        calendar.color.to_hex(),
                        calendar.visible,
                        primary
                    ],
                )
                .map_err(store_error)?;
                let raw = tx.last_insert_rowid();
                tx.commit().map_err(store_error)?;
                let id = CalendarId::new(raw)
                    .ok_or_else(|| StoreError(format!("identifiant d'agenda {raw}")))?;
                Ok(Ok(StoredCalendar {
                    id,
                    calendar,
                    primary,
                }))
            })
            .await?
    }

    async fn rename_calendar(
        &self,
        id: CalendarId,
        name: &CalendarName,
    ) -> Result<(), CalendarStoreError> {
        self.update_calendar(
            id,
            "UPDATE calendars SET name = ?2 WHERE id = ?1",
            name.as_str().to_owned().into(),
        )
        .await
    }

    async fn set_calendar_color(
        &self,
        id: CalendarId,
        color: LabelColor,
    ) -> Result<(), CalendarStoreError> {
        self.update_calendar(
            id,
            "UPDATE calendars SET color = ?2 WHERE id = ?1",
            color.to_hex().into(),
        )
        .await
    }

    async fn set_calendar_visible(
        &self,
        id: CalendarId,
        visible: bool,
    ) -> Result<(), CalendarStoreError> {
        self.update_calendar(
            id,
            "UPDATE calendars SET visible = ?2 WHERE id = ?1",
            i64::from(visible).into(),
        )
        .await
    }

    async fn delete_calendar(&self, id: CalendarId) -> Result<usize, CalendarStoreError> {
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let primary: Option<bool> = tx
                    .query_row(
                        "SELECT is_primary FROM calendars WHERE id = ?1",
                        [id.get()],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(store_error)?;
                match primary {
                    None => return Ok(Err(CalendarStoreError::UnknownCalendar)),
                    Some(true) => return Ok(Err(CalendarStoreError::PrimaryCalendar)),
                    Some(false) => {}
                }
                let objects = tx
                    .execute(
                        "DELETE FROM calendar_objects WHERE calendar_id = ?1",
                        [id.get()],
                    )
                    .map_err(store_error)?;
                tx.execute("DELETE FROM calendars WHERE id = ?1", [id.get()])
                    .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(objects))
            })
            .await?
    }

    async fn create_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> Result<(), CalendarStoreError> {
        let row = ObjectRow::of(object)?;
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !calendar_exists(&tx, calendar)? {
                    return Ok(Err(CalendarStoreError::UnknownCalendar));
                }
                if is_read_only(&tx, calendar)? {
                    return Ok(Err(CalendarStoreError::ReadOnlyCalendar));
                }
                if object_id(&tx, calendar, &row.uid)?.is_some() {
                    return Ok(Err(CalendarStoreError::DuplicateUid));
                }
                let id = insert_object(&tx, calendar, &row.uid)?;
                row.write(&tx, id)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }

    async fn replace_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> Result<(), CalendarStoreError> {
        let row = ObjectRow::of(object)?;
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if is_read_only(&tx, calendar)? {
                    return Ok(Err(CalendarStoreError::ReadOnlyCalendar));
                }
                let Some(id) = object_id(&tx, calendar, &row.uid)? else {
                    return Ok(Err(CalendarStoreError::UnknownObject));
                };
                row.write(&tx, id)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }

    async fn delete_object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> Result<bool, CalendarStoreError> {
        let uid = uid.to_owned();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if is_read_only(&tx, calendar)? {
                    return Ok(Err(CalendarStoreError::ReadOnlyCalendar));
                }
                let deleted = tx
                    .execute(
                        "DELETE FROM calendar_objects WHERE calendar_id = ?1 AND uid = ?2",
                        params![calendar.get(), uid],
                    )
                    .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(deleted > 0))
            })
            .await?
    }

    async fn import_objects(
        &self,
        calendar: CalendarId,
        create: &[CalendarObject],
        replace: &[CalendarObject],
    ) -> Result<(), CalendarStoreError> {
        let create = create
            .iter()
            .map(ObjectRow::of)
            .collect::<Result<Vec<_>, _>>()?;
        let replace = replace
            .iter()
            .map(ObjectRow::of)
            .collect::<Result<Vec<_>, _>>()?;
        self.db
            .run(move |c| {
                // Un refus abandonne la transaction : rien n'est écrit.
                let tx = c.transaction().map_err(store_error)?;
                if !calendar_exists(&tx, calendar)? {
                    return Ok(Err(CalendarStoreError::UnknownCalendar));
                }
                if is_read_only(&tx, calendar)? {
                    return Ok(Err(CalendarStoreError::ReadOnlyCalendar));
                }
                for row in &replace {
                    let Some(id) = object_id(&tx, calendar, &row.uid)? else {
                        return Ok(Err(CalendarStoreError::UnknownObject));
                    };
                    row.write(&tx, id)?;
                }
                for row in &create {
                    if object_id(&tx, calendar, &row.uid)?.is_some() {
                        return Ok(Err(CalendarStoreError::DuplicateUid));
                    }
                    let id = insert_object(&tx, calendar, &row.uid)?;
                    row.write(&tx, id)?;
                }
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }
}

// ---------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------

/// Colonnes d'un agenda, revalidées par le domaine.
fn read_calendar(r: &Row<'_>) -> rusqlite::Result<Option<CalendarSummary>> {
    let id: i64 = r.get(0)?;
    let fields = (
        tolerant(r.get::<_, Option<i64>>(1))?,
        tolerant(r.get::<_, String>(2))?,
        tolerant(r.get::<_, String>(3))?,
        tolerant(r.get::<_, bool>(4))?,
        tolerant(r.get::<_, bool>(5))?,
        r.get::<_, i64>(6)?,
    );
    let (Some(account), Some(name), Some(color), Some(visible), Some(primary), objects) = fields
    else {
        skip_corrupted("calendars", id, &"type de colonne");
        return Ok(None);
    };
    let owner = match account.map(AccountId::new).transpose() {
        Ok(None) => Some(CalendarOwner::ThisComputer),
        Ok(Some(account)) => Some(CalendarOwner::Account(account)),
        Err(_) => None,
    };
    let checked = (
        CalendarId::new(id),
        CalendarName::new(&name).ok(),
        LabelColor::parse(&color),
        owner,
    );
    let (Some(id), Some(name), Some(color), Some(owner)) = checked else {
        skip_corrupted("calendars", id, &"identifiant, nom, couleur ou compte");
        return Ok(None);
    };
    Ok(Some(CalendarSummary {
        stored: StoredCalendar {
            id,
            calendar: Calendar {
                name,
                color,
                visible,
                owner,
            },
            primary,
        },
        objects: usize::try_from(objects).unwrap_or(0),
    }))
}

/// Ligne d'événement (après l'identifiant de son objet) : agenda, `UID`,
/// position, JSON (ou son défaut), propriétés inconnues.
#[derive(Debug)]
struct EventRow {
    calendar: i64,
    uid: String,
    position: i64,
    data: Result<String, record::Defect>,
    extra: String,
}

impl EventRow {
    fn read(r: &Row<'_>) -> rusqlite::Result<(i64, Option<Self>)> {
        let object: i64 = r.get(0)?;
        // Ligne trop grosse : la colonne `data` vaut NULL (requête), rien
        // n'est copié ni analysé.
        let data = if tolerant(r.get::<_, bool>(6))? == Some(true) {
            Some(Err(record::Defect::TooLarge))
        } else {
            tolerant(r.get::<_, String>(4))?.map(Ok)
        };
        let fields = (
            tolerant(r.get(1))?,
            tolerant(r.get(2))?,
            tolerant(r.get(3))?,
            data,
            tolerant(r.get(5))?,
        );
        let row = match fields {
            (Some(calendar), Some(uid), Some(position), Some(data), Some(extra)) => Some(Self {
                calendar,
                uid,
                position,
                data,
                extra,
            }),
            _ => None,
        };
        Ok((object, row))
    }
}

/// Objets relus de lignes d'événements triées par objet puis position ;
/// un objet dont une ligne est illisible ou refusée est écarté.
fn assemble(rows: Vec<(i64, Option<EventRow>)>) -> Vec<CalendarEntry> {
    let mut entries = Vec::new();
    let mut rows = rows.into_iter().peekable();
    while let Some((object, first)) = rows.next() {
        let mut group = vec![first];
        while let Some((_, next)) = rows.next_if(|(id, _)| *id == object) {
            group.push(next);
        }
        match build(group) {
            Ok(entry) => entries.push(entry),
            Err(defect) => skip_corrupted("calendar_objects", object, &defect),
        }
    }
    entries
}

/// Objet d'un groupe de lignes non vide.
fn build(group: Vec<Option<EventRow>>) -> Result<CalendarEntry, String> {
    let rows: Vec<EventRow> = group
        .into_iter()
        .collect::<Option<_>>()
        .ok_or_else(|| "type de colonne".to_owned())?;
    let calendar = rows
        .first()
        .and_then(|row| CalendarId::new(row.calendar))
        .ok_or_else(|| "agenda".to_owned())?;
    let mut master = None;
    let mut overrides = Vec::with_capacity(rows.len());
    for row in rows {
        let event = row
            .data
            .and_then(|data| record::decode(&row.uid, &data, row.extra))
            .map_err(|e| e.to_string())?;
        if row.position == 0 {
            master = Some(event);
        } else {
            overrides.push(event);
        }
    }
    let object =
        CalendarObject::new(master, overrides).map_err(|e| format!("objet refusé : {e}"))?;
    Ok(CalendarEntry { calendar, object })
}

/// Lignes de l'objet `?2` de l'agenda `?1`, JSON borné à `?3` octets.
const OBJECT: &str = "SELECT o.id, o.calendar_id, o.uid, e.position, \
         CASE WHEN octet_length(e.data) <= ?3 THEN e.data END, e.extra, \
         octet_length(e.data) > ?3 \
     FROM calendar_objects o \
     JOIN calendar_events e ON e.object_id = o.id \
     WHERE o.calendar_id = ?1 AND o.uid = ?2 \
     ORDER BY e.position";

/// Lignes de l'objet d'identifiant `?1`, JSON borné à `?2` octets.
const OBJECT_BY_ID: &str = "SELECT o.id, o.calendar_id, o.uid, e.position, \
         CASE WHEN octet_length(e.data) <= ?2 THEN e.data END, e.extra, \
         octet_length(e.data) > ?2 \
     FROM calendar_objects o \
     JOIN calendar_events e ON e.object_id = o.id \
     WHERE o.id = ?1 \
     ORDER BY e.position";

/// Lignes de l'objet `uid` de l'agenda `calendar`.
fn object_rows(
    c: &Connection,
    calendar: CalendarId,
    uid: &str,
) -> Result<Vec<(i64, Option<EventRow>)>, StoreError> {
    event_rows(
        c,
        OBJECT,
        params![calendar.get(), uid, max_event_data_bytes()],
    )
}

/// Borne de [`record::MAX_EVENT_DATA_BYTES`], liée aux requêtes qui
/// lisent `calendar_events.data` : au-delà, la colonne n'est pas lue
/// (`octet_length` compte les octets sans charger le contenu) et la
/// ligne est marquée trop grosse (dernière colonne).
fn max_event_data_bytes() -> i64 {
    i64::try_from(record::MAX_EVENT_DATA_BYTES).unwrap_or(i64::MAX)
}

/// Lignes d'événements d'une requête (colonnes de [`EventRow`] : objet,
/// agenda, `UID`, position, JSON borné, propriétés inconnues, JSON trop
/// gros).
fn event_rows(
    c: &Connection,
    sql: &'static str,
    params: impl rusqlite::Params,
) -> Result<Vec<(i64, Option<EventRow>)>, StoreError> {
    let mut stmt = c.prepare_cached(sql).map_err(store_error)?;
    let rows = stmt
        .query_map(params, EventRow::read)
        .map_err(store_error)?;
    rows.collect::<Result<_, _>>().map_err(store_error)
}

impl CalendarQuery for SqliteCalendarStore {
    async fn calendar_objects(
        &self,
        calendar: CalendarId,
        limit: usize,
    ) -> Result<Vec<CalendarObject>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = self
            .db
            .read(move |c| {
                event_rows(
                    c,
                    "WITH found (id) AS ( \
                         SELECT id FROM calendar_objects WHERE calendar_id = ?1 \
                         ORDER BY id LIMIT ?2 \
                     ) \
                     SELECT o.id, o.calendar_id, o.uid, e.position, \
                         CASE WHEN octet_length(e.data) <= ?3 THEN e.data END, e.extra, \
                         octet_length(e.data) > ?3 \
                     FROM found \
                     JOIN calendar_objects o ON o.id = found.id \
                     JOIN calendar_events e ON e.object_id = o.id \
                     ORDER BY o.id, e.position",
                    params![calendar.get(), limit, max_event_data_bytes()],
                )
            })
            .await?;
        Ok(assemble(rows)
            .into_iter()
            .map(|entry| entry.object)
            .collect())
    }

    async fn calendars(&self) -> Result<Vec<CalendarSummary>, StoreError> {
        self.db
            .read(|c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT c.id, c.account_id, c.name, c.color, c.visible, c.is_primary, \
                         (SELECT count(*) FROM calendar_objects o WHERE o.calendar_id = c.id) \
                         FROM calendars c \
                         ORDER BY coalesce(c.account_id, 0), c.is_primary DESC, c.id",
                    )
                    .map_err(store_error)?;
                let rows = stmt.query_map([], read_calendar).map_err(store_error)?;
                let mut listed = Vec::new();
                for row in rows {
                    listed.extend(row.map_err(store_error)?);
                }
                Ok(listed)
            })
            .await
    }

    async fn objects_in(&self, range: ExpansionRange) -> Result<Vec<CalendarEntry>, StoreError> {
        let (start, end) = (range.start().unix_seconds(), range.end().unix_seconds());
        let rows = self
            .db
            .read(move |c| {
                event_rows(
                    c,
                    "WITH found (id) AS ( \
                         SELECT id FROM calendar_objects \
                         WHERE long_span = 0 AND span_start >= ?1 - ?3 AND span_start < ?2 \
                           AND span_end > ?1 \
                         UNION ALL \
                         SELECT id FROM calendar_objects \
                         WHERE long_span = 1 AND span_start < ?2 \
                           AND (span_end IS NULL OR span_end > ?1) \
                     ) \
                     SELECT o.id, o.calendar_id, o.uid, e.position, \
                         CASE WHEN octet_length(e.data) <= ?4 THEN e.data END, e.extra, \
                         octet_length(e.data) > ?4 \
                     FROM found \
                     JOIN calendar_objects o ON o.id = found.id \
                     JOIN calendars c ON c.id = o.calendar_id AND c.visible = 1 \
                     JOIN calendar_events e ON e.object_id = o.id \
                     ORDER BY o.id, e.position",
                    params![start, end, LONG_SPAN_SECONDS, max_event_data_bytes()],
                )
            })
            .await?;
        Ok(assemble(rows))
    }

    async fn object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> Result<Option<CalendarObject>, StoreError> {
        let uid = uid.to_owned();
        let rows = self
            .db
            .read(move |c| object_rows(c, calendar, &uid))
            .await?;
        Ok(assemble(rows).pop().map(|entry| entry.object))
    }

    async fn entries_with_uids(&self, uids: &[String]) -> Result<Vec<CalendarEntry>, StoreError> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let wanted: std::collections::HashSet<String> = uids.iter().cloned().collect();
        let rows = self
            .db
            .read(move |c| {
                // Les identifiants et UID seulement d'abord : le contenu
                // n'est lu que pour les objets cherchés.
                let mut stmt = c
                    .prepare_cached("SELECT id, uid FROM calendar_objects ORDER BY id")
                    .map_err(store_error)?;
                let ids = stmt
                    .query_map([], |r| {
                        Ok((r.get::<_, i64>(0)?, tolerant(r.get::<_, String>(1))?))
                    })
                    .map_err(store_error)?
                    .filter_map(|row| match row {
                        Ok((id, Some(uid))) if wanted.contains(&uid) => Some(Ok(id)),
                        Ok(_) => None,
                        Err(e) => Some(Err(store_error(e))),
                    })
                    .collect::<Result<Vec<i64>, StoreError>>()?;
                let mut rows = Vec::new();
                for id in ids {
                    rows.extend(event_rows(
                        c,
                        OBJECT_BY_ID,
                        params![id, max_event_data_bytes()],
                    )?);
                }
                Ok(rows)
            })
            .await?;
        Ok(assemble(rows))
    }

    async fn account_object(
        &self,
        account: AccountId,
        uid: &str,
    ) -> Result<Option<CalendarEntry>, StoreError> {
        let uid = uid.to_owned();
        let rows = self
            .db
            .read(move |c| {
                event_rows(
                    c,
                    "WITH found (id) AS ( \
                         SELECT o.id FROM calendars c \
                         JOIN calendar_objects o ON o.calendar_id = c.id AND o.uid = ?2 \
                         WHERE c.account_id = ?1 \
                         ORDER BY c.is_primary DESC, c.id LIMIT 1 \
                     ) \
                     SELECT o.id, o.calendar_id, o.uid, e.position, \
                         CASE WHEN octet_length(e.data) <= ?3 THEN e.data END, e.extra, \
                         octet_length(e.data) > ?3 \
                     FROM found \
                     JOIN calendar_objects o ON o.id = found.id \
                     JOIN calendar_events e ON e.object_id = o.id \
                     ORDER BY e.position",
                    params![account.get(), uid, max_event_data_bytes()],
                )
            })
            .await?;
        Ok(assemble(rows).pop())
    }
}

#[cfg(test)]
mod tests;

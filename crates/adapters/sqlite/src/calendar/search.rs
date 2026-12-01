//! Recherche dans l'agenda (ADR-003, ADR-018) : `CalendarSearchIndex`.
//!
//! Index FTS5 à contenu externe (`calendar_texts`, migration 31) : un
//! texte par événement (titre, lieu, description), tenu à jour par des
//! déclencheurs dans la transaction de chaque écriture.
//!
//! Traduction de la requête analysée par le domaine
//! ([`norelly_domain::calendar::search`]), comme pour le courrier : chaque
//! terme devient une chaîne FTS5 entre guillemets (guillemets du texte
//! doublés), en préfixe (`*`) sauf pour une phrase ou un mot d'une
//! lettre ; aucun mot de l'utilisateur ne peut être lu comme un opérateur
//! FTS5. L'expression et toutes les valeurs passent en paramètres liés.

use norelly_domain::calendar::search::{EventQuery, MAX_EVENT_SEARCH_MATCHES, SearchTerm};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{CalendarEntry, CalendarSearchIndex, StoreError};
use norelly_domain::search::tokens;
use rusqlite::{Connection, params};

use super::{EventRow, SqliteCalendarStore, assemble, event_rows, max_event_data_bytes};
use crate::search::SEARCH_BUDGET;
use crate::store_error;

/// Chaîne FTS5 d'un terme : `"texte" *`.
fn fts_term(term: &SearchTerm) -> String {
    let quoted = term.text.replace('"', "\"\"");
    // Préfixe d'une lettre : non indexé (`prefix = '2 3'`), coûteux ; le
    // mot est alors cherché tel quel.
    let short = tokens(&term.text)
        .last()
        .is_none_or(|w| w.chars().count() < 2);
    let prefix = if term.phrase || short { "" } else { " *" };
    format!("\"{quoted}\"{prefix}")
}

/// Objets trouvés, rangés : plages non finies à `?2` d'abord, par début
/// (ramené à `?2`), puis les autres par fin décroissante ; au plus `?3` ;
/// JSON borné à `?4` octets.
const SEARCH: &str = "WITH matched (id) AS ( \
         SELECT DISTINCT t.object_id FROM calendar_search \
         JOIN calendar_texts t ON t.id = calendar_search.rowid \
         WHERE calendar_search MATCH ?1 \
     ), \
     chosen (id, rank) AS ( \
         SELECT o.id, row_number() OVER ( \
             ORDER BY (o.span_end IS NOT NULL AND o.span_end <= ?2), \
                      CASE WHEN o.span_end IS NULL OR o.span_end > ?2 \
                           THEN max(o.span_start, ?2) ELSE -o.span_end END, \
                      o.calendar_id, o.uid) \
         FROM matched \
         JOIN calendar_objects o ON o.id = matched.id \
         JOIN calendars c ON c.id = o.calendar_id AND c.visible = 1 \
     ) \
     SELECT o.id, o.calendar_id, o.uid, e.position, \
         CASE WHEN octet_length(e.data) <= ?4 THEN e.data END, e.extra, \
         octet_length(e.data) > ?4 \
     FROM chosen \
     JOIN calendar_objects o ON o.id = chosen.id \
     JOIN calendar_events e ON e.object_id = o.id \
     WHERE chosen.rank <= ?3 \
     ORDER BY chosen.rank, e.position";

/// Lignes des objets trouvés, la recherche interrompue au-delà de
/// [`SEARCH_BUDGET`] (requête pathologique, très gros agenda).
fn search_rows(
    c: &mut Connection,
    expression: &str,
    now: i64,
    limit: i64,
) -> Result<Vec<(i64, Option<EventRow>)>, StoreError> {
    let deadline = std::time::Instant::now() + SEARCH_BUDGET;
    c.progress_handler(8, Some(move || std::time::Instant::now() >= deadline))
        .map_err(store_error)?;
    let rows = event_rows(
        c,
        SEARCH,
        params![expression, now, limit, max_event_data_bytes()],
    );
    c.progress_handler(0, None::<fn() -> bool>)
        .map_err(store_error)?;
    rows
}

impl CalendarSearchIndex for SqliteCalendarStore {
    async fn search_events(
        &self,
        query: &EventQuery,
        now: Instant,
        limit: usize,
    ) -> Result<Vec<CalendarEntry>, StoreError> {
        let limit = limit.min(MAX_EVENT_SEARCH_MATCHES);
        if query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let expression = query
            .terms()
            .iter()
            .map(fts_term)
            .collect::<Vec<_>>()
            .join(" AND ");
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let now = now.unix_seconds();
        let rows = self
            .db
            .read(move |c| search_rows(c, &expression, now, limit))
            .await?;
        Ok(assemble(rows))
    }
}

#[cfg(test)]
mod tests;

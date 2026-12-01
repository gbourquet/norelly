//! Recherche dans l'agenda : requête saisie, ordre des résultats, pages
//! lues par curseur (ADR-018).
//!
//! La requête ([`EventQuery::parse`]) est faite de mots, cherchés en
//! préfixe (`réu` trouve « Réunion »), et de phrases entre guillemets
//! (guillemet final facultatif) ; tous doivent se trouver dans le titre,
//! le lieu ou la description d'un même événement, sans tenir compte des
//! accents ni de la casse. Elle est bornée comme celle du courrier
//! ([`MAX_QUERY_CHARS`], [`MAX_CLAUSES`]) ; sa traduction dans la syntaxe
//! d'un moteur et l'échappement des termes relèvent de l'adaptateur qui
//! implémente [`crate::ports::CalendarSearchIndex`].
//!
//! Chaque objet trouvé (événement, ou série) donne un seul résultat : son
//! occurrence la plus proche à venir (en cours comprise), sinon la
//! dernière passée. Les résultats à venir viennent d'abord, du plus
//! proche au plus lointain, puis les passés, du plus récent au plus
//! ancien ([`EventSearchKey`]). L'occurrence d'une série est cherchée par
//! périodes bornées ([`upcoming_windows`], [`past_windows`]) : une série
//! sans occurrence dans ces périodes n'est pas rendue.

use std::cmp::Ordering;

use super::agenda::CalendarId;
use super::event::MAX_EVENT_UID_CHARS;
use super::expansion::ExpansionRange;
use super::object::ObjectSpan;
use super::time::{Instant, SECONDS_PER_DAY};
use crate::search::{MAX_CLAUSES, MAX_QUERY_CHARS, QueryError, tokens};

/// Objets trouvés au plus par recherche, toutes pages comprises.
pub const MAX_EVENT_SEARCH_MATCHES: usize = 500;
/// Résultats au plus par page.
pub const MAX_EVENT_SEARCH_PAGE: usize = 100;
/// Jours d'une période développée pour trouver l'occurrence d'une série.
pub const EVENT_SEARCH_WINDOW_DAYS: i64 = 366;
/// Périodes parcourues au plus vers l'avenir, puis autant vers le passé
/// (cinq ans de chaque côté).
pub const EVENT_SEARCH_WINDOWS: usize = 5;
/// Longueur maximale d'un curseur reçu, en octets.
pub const MAX_EVENT_SEARCH_CURSOR_LEN: usize = 4 * MAX_EVENT_UID_CHARS + 128;

/// Terme cherché : un mot (en préfixe) ou une phrase (`phrase` vrai : mots
/// consécutifs). Le texte contient au moins un mot.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SearchTerm {
    pub text: String,
    pub phrase: bool,
}

/// Requête analysée : tous ses termes doivent être trouvés.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct EventQuery {
    terms: Vec<SearchTerm>,
}

impl EventQuery {
    /// Analyse une requête saisie : mots et phrases entre guillemets ; un
    /// terme sans lettre ni chiffre est ignoré.
    ///
    /// # Errors
    /// [`QueryError::TooLong`] au-delà de [`MAX_QUERY_CHARS`] caractères,
    /// [`QueryError::TooManyClauses`] au-delà de [`MAX_CLAUSES`] termes.
    pub fn parse(input: &str) -> Result<Self, QueryError> {
        if input.chars().count() > MAX_QUERY_CHARS {
            return Err(QueryError::TooLong);
        }
        let mut terms = Vec::new();
        let mut rest = input;
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            let (text, phrase, after) = match rest.strip_prefix('"') {
                Some(quoted) => match quoted.split_once('"') {
                    Some((text, after)) => (text, true, after),
                    None => (quoted, true, ""),
                },
                None => {
                    let end = rest
                        .find(|c: char| c.is_whitespace() || c == '"')
                        .unwrap_or(rest.len());
                    let (word, after) = rest.split_at(end);
                    (word, false, after)
                }
            };
            rest = after;
            let text = text.trim();
            if tokens(text).is_empty() {
                continue;
            }
            if terms.len() == MAX_CLAUSES {
                return Err(QueryError::TooManyClauses);
            }
            terms.push(SearchTerm {
                text: text.to_owned(),
                phrase,
            });
        }
        Ok(Self { terms })
    }

    /// Termes, dans l'ordre de saisie.
    #[must_use]
    pub fn terms(&self) -> &[SearchTerm] {
        &self.terms
    }

    /// Vrai si la requête ne cherche rien (elle ne trouve alors rien).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
}

/// Taille d'une page de résultats, ramenée de 1 à
/// [`MAX_EVENT_SEARCH_PAGE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSearchPageSize(usize);

impl EventSearchPageSize {
    #[must_use]
    pub fn new(requested: u32) -> Self {
        let requested = usize::try_from(requested).unwrap_or(MAX_EVENT_SEARCH_PAGE);
        Self(requested.clamp(1, MAX_EVENT_SEARCH_PAGE))
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// Une occurrence à venir (ou en cours), ou passée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventTiming {
    Upcoming,
    Past,
}

impl EventTiming {
    /// L'occurrence de `start` à `end` est-elle à venir à l'instant `now` ?
    /// Oui si elle n'est pas finie (une occurrence de durée nulle : si elle
    /// n'a pas commencé).
    #[must_use]
    pub fn of(start: Instant, end: Instant, now: Instant) -> Self {
        if end > now || start >= now {
            Self::Upcoming
        } else {
            Self::Past
        }
    }
}

/// Clé d'ordre d'un résultat : à venir d'abord, par début croissant, puis
/// passés, par début décroissant ; ensuite agenda et `UID`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EventSearchKey {
    pub timing: EventTiming,
    pub start: Instant,
    pub calendar: CalendarId,
    pub uid: String,
}

impl EventSearchKey {
    /// Clé de l'occurrence de `start` à `end` de l'objet `uid` de l'agenda
    /// `calendar`, à l'instant `now`.
    #[must_use]
    pub fn new(
        start: Instant,
        end: Instant,
        now: Instant,
        calendar: CalendarId,
        uid: &str,
    ) -> Self {
        Self {
            timing: EventTiming::of(start, end, now),
            start,
            calendar,
            uid: uid.to_owned(),
        }
    }
}

impl Ord for EventSearchKey {
    fn cmp(&self, other: &Self) -> Ordering {
        let by_start = match self.timing {
            EventTiming::Upcoming => self.start.cmp(&other.start),
            EventTiming::Past => other.start.cmp(&self.start),
        };
        self.timing
            .cmp(&other.timing)
            .then(by_start)
            .then_with(|| self.calendar.cmp(&other.calendar))
            .then_with(|| self.uid.cmp(&other.uid))
    }
}

impl PartialOrd for EventSearchKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Curseur refusé : rendu tel quel par l'interface, il ne doit pas avoir
/// été modifié.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("curseur de la recherche dans l'agenda invalide")]
pub struct EventSearchCursorError;

/// Position dans les résultats : l'instant de la première page (gardé
/// pour que l'ordre ne change pas d'une page à l'autre) et le dernier
/// résultat rendu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventSearchCursor {
    pub now: Instant,
    pub after: EventSearchKey,
}

impl EventSearchCursor {
    /// Curseur écrit par [`Self::encode`], revalidé : texte borné,
    /// instants, agenda et `UID` valides.
    pub fn parse(raw: &str) -> Result<Self, EventSearchCursorError> {
        if raw.len() > MAX_EVENT_SEARCH_CURSOR_LEN {
            return Err(EventSearchCursorError);
        }
        let mut fields = raw.splitn(5, ';');
        let instant = |field: Option<&str>| {
            field
                .and_then(|f| f.parse::<i64>().ok())
                .and_then(|s| Instant::from_unix_seconds(s).ok())
                .ok_or(EventSearchCursorError)
        };
        let now = instant(fields.next())?;
        let timing = match fields.next() {
            Some("u") => EventTiming::Upcoming,
            Some("p") => EventTiming::Past,
            _ => return Err(EventSearchCursorError),
        };
        let start = instant(fields.next())?;
        let calendar = fields
            .next()
            .and_then(|f| f.parse::<i64>().ok())
            .and_then(CalendarId::new)
            .ok_or(EventSearchCursorError)?;
        let uid = fields.next().ok_or(EventSearchCursorError)?;
        if uid.is_empty() || uid.chars().count() > MAX_EVENT_UID_CHARS {
            return Err(EventSearchCursorError);
        }
        Ok(Self {
            now,
            after: EventSearchKey {
                timing,
                start,
                calendar,
                uid: uid.to_owned(),
            },
        })
    }

    /// Texte du curseur, rendu à l'interface et relu par [`Self::parse`].
    #[must_use]
    pub fn encode(&self) -> String {
        let key = &self.after;
        format!(
            "{};{};{};{};{}",
            self.now.unix_seconds(),
            match key.timing {
                EventTiming::Upcoming => "u",
                EventTiming::Past => "p",
            },
            key.start.unix_seconds(),
            key.calendar.get(),
            key.uid,
        )
    }
}

/// Début d'une page de résultats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventSearchStart {
    /// Première page, à l'instant donné.
    First(Instant),
    /// Page suivante.
    After(EventSearchCursor),
}

impl EventSearchStart {
    /// Instant qui départage les résultats à venir et passés.
    #[must_use]
    pub const fn now(&self) -> Instant {
        match self {
            Self::First(now) => *now,
            Self::After(cursor) => cursor.now,
        }
    }
}

/// Une page : les rangs des résultats retenus, dans l'ordre, et où
/// reprendre (`None` : plus rien après).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventSearchSlice {
    pub ranks: Vec<usize>,
    pub next: Option<EventSearchCursor>,
}

/// Page de `keys` (dans un ordre quelconque) qui commence à `start` :
/// au plus `limit` résultats, dans l'ordre des clés, après le curseur.
#[must_use]
pub fn search_page(
    keys: &[EventSearchKey],
    start: &EventSearchStart,
    limit: EventSearchPageSize,
) -> EventSearchSlice {
    let mut ranks: Vec<usize> = (0..keys.len()).collect();
    ranks.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
    let mut kept: Vec<usize> = ranks
        .into_iter()
        .filter(|&rank| match start {
            EventSearchStart::First(_) => true,
            EventSearchStart::After(cursor) => keys[rank] > cursor.after,
        })
        .collect();
    let more = kept.len() > limit.get();
    kept.truncate(limit.get());
    let next = more
        .then(|| kept.last())
        .flatten()
        .map(|&last| EventSearchCursor {
            now: start.now(),
            after: keys[last].clone(),
        });
    EventSearchSlice { ranks: kept, next }
}

/// Périodes successives de [`EVENT_SEARCH_WINDOW_DAYS`] jours où chercher
/// la prochaine occurrence d'un objet de plage `span`, à partir de `now`
/// (ou du début de la plage s'il est plus tard), jusqu'à la fin de la
/// plage ; au plus [`EVENT_SEARCH_WINDOWS`]. Aucune si la plage est finie.
#[must_use]
pub fn upcoming_windows(span: ObjectSpan, now: Instant) -> Vec<ExpansionRange> {
    let mut windows = Vec::new();
    let mut from = span.start.max(now);
    for _ in 0..EVENT_SEARCH_WINDOWS {
        let limit = from
            .checked_add(EVENT_SEARCH_WINDOW_DAYS * SECONDS_PER_DAY)
            .unwrap_or(Instant::MAX);
        let to = span.end.map_or(limit, |end| end.min(limit));
        let Ok(window) = ExpansionRange::new(from, to) else {
            break;
        };
        windows.push(window);
        from = to;
    }
    windows
}

/// Périodes successives, en remontant le temps, où chercher la dernière
/// occurrence passée d'un objet de plage `span` : à partir de `now` (ou
/// de la fin de la plage si elle est plus tôt), jusqu'au début de la
/// plage ; au plus [`EVENT_SEARCH_WINDOWS`].
#[must_use]
pub fn past_windows(span: ObjectSpan, now: Instant) -> Vec<ExpansionRange> {
    let mut windows = Vec::new();
    let mut to = span.end.map_or(now, |end| end.min(now));
    for _ in 0..EVENT_SEARCH_WINDOWS {
        let limit = Instant::saturating_from_unix_seconds(
            to.unix_seconds() - EVENT_SEARCH_WINDOW_DAYS * SECONDS_PER_DAY,
        );
        let from = span.start.max(limit);
        let Ok(window) = ExpansionRange::new(from, to) else {
            break;
        };
        windows.push(window);
        to = from;
    }
    windows
}

#[cfg(test)]
mod tests;

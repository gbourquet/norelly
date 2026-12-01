//! Planning : les prochaines occurrences des agendas affichés, dans
//! l'ordre, lues par pages (pagination par curseur, ADR-018).
//!
//! Le planning est lu par fenêtres successives de
//! [`PLANNING_WINDOW_DAYS`] jours, chacune développée comme une période
//! (vue mois). Chaque occurrence appartient à une seule fenêtre : celle où
//! elle commence ; la première fenêtre de la première page prend aussi les
//! occurrences déjà commencées. Les occurrences sont rangées par
//! [`OccurrenceKey`], et une page reprend après la clé de la dernière
//! occurrence rendue, dans la fenêtre où elle se trouvait : rien n'est
//! perdu ni répété d'une page à l'autre.
//!
//! Une page parcourt au plus [`PLANNING_SCAN_DAYS`] jours. Une page qui ne
//! trouve rien sur toute cette durée termine le planning : pas d'autre
//! page, plutôt qu'une lecture sans fin d'années vides.

use super::agenda::CalendarId;
use super::event::{EventTime, MAX_EVENT_UID_CHARS};
use super::time::{Date, Instant};

/// Jours d'une fenêtre lue d'un coup (une vue mois).
pub const PLANNING_WINDOW_DAYS: i64 = 31;
/// Jours parcourus au plus par une page (douze fenêtres, un peu plus
/// d'un an).
pub const PLANNING_SCAN_DAYS: i64 = 12 * PLANNING_WINDOW_DAYS;
/// Occurrences au plus par page.
pub const MAX_PLANNING_PAGE: usize = 200;
/// Longueur maximale d'un curseur reçu, en octets.
pub const MAX_PLANNING_CURSOR_LEN: usize = 4 * MAX_EVENT_UID_CHARS + 128;
/// Longueur maximale de la clé de la date d'une occurrence dans sa série.
const MAX_RECURRENCE_KEY_LEN: usize = 32;

/// Taille d'une page du planning, ramenée de 1 à [`MAX_PLANNING_PAGE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanningPageSize(usize);

impl PlanningPageSize {
    #[must_use]
    pub fn new(requested: u32) -> Self {
        let requested = usize::try_from(requested).unwrap_or(MAX_PLANNING_PAGE);
        Self(requested.clamp(1, MAX_PLANNING_PAGE))
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// Clé d'ordre d'une occurrence dans le planning : début, fin, agenda,
/// `UID`, puis date dans la série (une occurrence modifiée déplacée sur
/// une autre de la même série reste distincte).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct OccurrenceKey {
    pub start: Instant,
    pub end: Instant,
    pub calendar: CalendarId,
    pub uid: String,
    /// Date de l'occurrence dans sa série, écrite sous la forme du début
    /// de la série (`AAAA-MM-JJ` ou `AAAA-MM-JJTHH:MM:SS`) : dans une même
    /// série, l'ordre du texte est celui des dates.
    pub recurrence: Option<String>,
}

impl OccurrenceKey {
    #[must_use]
    pub fn new(
        start: Instant,
        end: Instant,
        calendar: CalendarId,
        uid: &str,
        recurrence_id: Option<&EventTime>,
    ) -> Self {
        Self {
            start,
            end,
            calendar,
            uid: uid.to_owned(),
            recurrence: recurrence_id.map(|time| match time {
                EventTime::Date(date) => date.to_string(),
                EventTime::Floating(local)
                | EventTime::Utc(local)
                | EventTime::Zoned { local, .. } => local.to_string(),
            }),
        }
    }
}

/// Curseur refusé : rendu tel quel par l'interface, il ne doit pas avoir
/// été modifié.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("curseur du planning invalide")]
pub struct PlanningCursorError;

/// Position dans le planning : la fenêtre où reprendre (son premier jour)
/// et la dernière occurrence rendue (`None` : depuis le début de la
/// fenêtre).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanningCursor {
    pub window: Date,
    pub after: Option<OccurrenceKey>,
}

impl PlanningCursor {
    /// Curseur écrit par [`Self::encode`], revalidé : texte borné, date,
    /// instants, agenda et `UID` valides.
    pub fn parse(raw: &str) -> Result<Self, PlanningCursorError> {
        if raw.len() > MAX_PLANNING_CURSOR_LEN {
            return Err(PlanningCursorError);
        }
        let mut fields = raw.splitn(6, ';');
        let window = fields
            .next()
            .and_then(|f| f.parse::<i64>().ok())
            .and_then(Date::from_days_since_epoch)
            .ok_or(PlanningCursorError)?;
        let Some(start) = fields.next() else {
            return Ok(Self {
                window,
                after: None,
            });
        };
        let instant = |field: Option<&str>| {
            field
                .and_then(|f| f.parse::<i64>().ok())
                .and_then(|s| Instant::from_unix_seconds(s).ok())
                .ok_or(PlanningCursorError)
        };
        let start = instant(Some(start))?;
        let end = instant(fields.next())?;
        let calendar = fields
            .next()
            .and_then(|f| f.parse::<i64>().ok())
            .and_then(CalendarId::new)
            .ok_or(PlanningCursorError)?;
        let recurrence = match fields.next().ok_or(PlanningCursorError)? {
            "-" => None,
            field => {
                let key = field.strip_prefix('r').ok_or(PlanningCursorError)?;
                let allowed = |c: char| c.is_ascii_digit() || matches!(c, '-' | 'T' | ':');
                if key.is_empty() || key.len() > MAX_RECURRENCE_KEY_LEN || !key.chars().all(allowed)
                {
                    return Err(PlanningCursorError);
                }
                Some(key.to_owned())
            }
        };
        let uid = fields.next().ok_or(PlanningCursorError)?;
        if end < start || uid.is_empty() || uid.chars().count() > MAX_EVENT_UID_CHARS {
            return Err(PlanningCursorError);
        }
        Ok(Self {
            window,
            after: Some(OccurrenceKey {
                start,
                end,
                calendar,
                uid: uid.to_owned(),
                recurrence,
            }),
        })
    }

    /// Texte du curseur, rendu à l'interface et relu par [`Self::parse`].
    #[must_use]
    pub fn encode(&self) -> String {
        let window = self.window.days_since_epoch();
        match &self.after {
            None => window.to_string(),
            Some(key) => format!(
                "{window};{};{};{};{};{}",
                key.start.unix_seconds(),
                key.end.unix_seconds(),
                key.calendar.get(),
                key.recurrence
                    .as_ref()
                    .map_or_else(|| "-".to_owned(), |r| format!("r{r}")),
                key.uid,
            ),
        }
    }
}

/// Début d'une page du planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanningStart {
    /// Première page : à partir de ce jour, occurrences déjà commencées
    /// comprises.
    From(Date),
    /// Page suivante.
    After(PlanningCursor),
}

/// Occurrences admises dans la fenêtre en cours.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Lower {
    /// Toutes celles qui recoupent la fenêtre (première fenêtre de la
    /// première page).
    Overlapping,
    /// Celles qui commencent dans la fenêtre.
    WindowStart,
    /// Celles qui viennent après cette clé.
    Key(OccurrenceKey),
}

/// Parcours d'une page du planning, fenêtre par fenêtre : quelle fenêtre
/// lire, quelles occurrences de chaque fenêtre garder, où reprendre.
#[derive(Debug, Clone)]
pub struct PlanningScan {
    limit: PlanningPageSize,
    /// Premier jour de la prochaine fenêtre à lire.
    window: Date,
    lower: Lower,
    /// Jours déjà parcourus par cette page.
    scanned: i64,
    kept: usize,
    /// Fenêtre et clé de la dernière occurrence gardée.
    last: Option<(Date, OccurrenceKey)>,
    /// Plus de fenêtre possible (au-delà de l'an 9999).
    ended: bool,
}

impl PlanningScan {
    #[must_use]
    pub fn new(start: PlanningStart, limit: PlanningPageSize) -> Self {
        let (window, lower) = match start {
            PlanningStart::From(day) => (day, Lower::Overlapping),
            PlanningStart::After(cursor) => (
                cursor.window,
                cursor.after.map_or(Lower::WindowStart, Lower::Key),
            ),
        };
        Self {
            limit,
            window,
            lower,
            scanned: 0,
            kept: 0,
            last: None,
            ended: false,
        }
    }

    /// Prochaine fenêtre à lire, du jour `.0` (compris) au jour `.1`
    /// (exclu) ; `None` quand la page est pleine, que la durée parcourue
    /// est atteinte ou que le planning est fini.
    pub fn next_window(&mut self) -> Option<(Date, Date)> {
        if self.ended || self.kept >= self.limit.get() || self.scanned >= PLANNING_SCAN_DAYS {
            return None;
        }
        let Some(end) = self.window.add_days(PLANNING_WINDOW_DAYS) else {
            self.ended = true;
            return None;
        };
        Some((self.window, end))
    }

    /// Occurrences lues dans la fenêtre rendue par [`Self::next_window`],
    /// qui commence à l'instant `window_start` : `keys`, dans un ordre
    /// quelconque. Rend les rangs de celles qui entrent dans la page, dans
    /// l'ordre des clés, puis passe à la fenêtre suivante.
    pub fn take(&mut self, window_start: Instant, keys: &[OccurrenceKey]) -> Vec<usize> {
        let mut ranks: Vec<usize> = (0..keys.len()).collect();
        ranks.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
        let admitted = |key: &OccurrenceKey| match &self.lower {
            Lower::Overlapping => true,
            Lower::WindowStart => key.start >= window_start,
            Lower::Key(after) => key > after,
        };
        let room = self.limit.get().saturating_sub(self.kept);
        let kept: Vec<usize> = ranks
            .into_iter()
            .filter(|&rank| admitted(&keys[rank]))
            .take(room)
            .collect();
        self.kept += kept.len();
        if let Some(&last) = kept.last() {
            self.last = Some((self.window, keys[last].clone()));
        }
        if self.kept < self.limit.get() {
            self.scanned += PLANNING_WINDOW_DAYS;
            self.lower = Lower::WindowStart;
            match self.window.add_days(PLANNING_WINDOW_DAYS) {
                Some(next) => self.window = next,
                None => self.ended = true,
            }
        }
        kept
    }

    /// La fenêtre rendue par [`Self::next_window`] ne peut pas être lue
    /// (hors des années 1 à 9999 dans le fuseau) : le planning s'arrête.
    pub fn end(&mut self) {
        self.ended = true;
    }

    /// Où reprendre à la page suivante ; `None` : le planning est fini
    /// (au-delà de l'an 9999, ou rien sur toute la durée parcourue).
    #[must_use]
    pub fn next_cursor(&self) -> Option<PlanningCursor> {
        if self.kept >= self.limit.get() {
            return self.last.as_ref().map(|(window, key)| PlanningCursor {
                window: *window,
                after: Some(key.clone()),
            });
        }
        if self.ended || self.kept == 0 {
            return None;
        }
        Some(PlanningCursor {
            window: self.window,
            after: None,
        })
    }
}

#[cfg(test)]
mod tests;

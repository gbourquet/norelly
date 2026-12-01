//! Suite de contrat de la recherche dans l'agenda
//! ([`CalendarSearchIndex`], ADR-018), jouée contre le faux en mémoire
//! ([`InMemoryCalendarStore`]) et contre SQLite (FTS5).

use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::event::{Event, EventDuration, EventEnd, EventInput};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::RecurrenceRule;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd, RecurrenceRuleInput};
use norelly_domain::calendar::search::{EventQuery, MAX_EVENT_SEARCH_MATCHES, SearchTerm};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarEntry, CalendarQuery, CalendarSearchIndex, CalendarStore, CalendarStoreError,
    StoreError,
};
use norelly_domain::search::tokens;

use crate::calendar_contracts::FakeTimeZones;
use crate::calendar_store_contracts::{InMemoryCalendarStore, paris};

// ---------------------------------------------------------------------
// Faux en mémoire
// ---------------------------------------------------------------------

/// Le terme `term` se trouve-t-il dans les mots `words` d'un champ ? Ses
/// mots consécutifs, le dernier en préfixe pour un mot d'au moins deux
/// lettres (comme FTS5 avec `prefix`).
fn term_in(term: &SearchTerm, words: &[String]) -> bool {
    let wanted = tokens(&term.text);
    let Some((last, head)) = wanted.split_last() else {
        return false;
    };
    let prefix = !term.phrase && last.chars().count() >= 2;
    words.windows(wanted.len()).any(|window| {
        window[..head.len()] == *head && {
            let candidate = &window[head.len()];
            if prefix {
                candidate.starts_with(last.as_str())
            } else {
                candidate == last
            }
        }
    })
}

/// Un événement contient-il tous les termes (chacun dans l'un de ses
/// champs) ?
fn event_matches(event: &Event, query: &EventQuery) -> bool {
    let input = event.input();
    let fields = [
        tokens(&input.title),
        tokens(&input.location),
        tokens(&input.description),
    ];
    query
        .terms()
        .iter()
        .all(|term| fields.iter().any(|words| term_in(term, words)))
}

impl CalendarSearchIndex for InMemoryCalendarStore {
    async fn search_events(
        &self,
        query: &EventQuery,
        now: Instant,
        limit: usize,
    ) -> Result<Vec<CalendarEntry>, StoreError> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut found: Vec<CalendarEntry> = self
            .visible_entries()
            .into_iter()
            .filter(|entry| {
                let object = &entry.object;
                object
                    .master()
                    .into_iter()
                    .chain(object.overrides())
                    .any(|event| event_matches(event, query))
            })
            .collect();
        found.sort_by_key(|entry| {
            let span = entry.object.span();
            let finished = span.end.is_some_and(|end| end <= now);
            let rank = if finished {
                -span.end.map_or(0, Instant::unix_seconds)
            } else {
                span.start.max(now).unix_seconds()
            };
            (
                finished,
                rank,
                entry.calendar,
                entry.object.uid().to_owned(),
            )
        });
        found.truncate(limit.min(MAX_EVENT_SEARCH_MATCHES));
        Ok(found)
    }
}

// ---------------------------------------------------------------------
// Données d'essai
// ---------------------------------------------------------------------

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).unwrap_or_else(|_| panic!("date {year}-{month}-{day}"))
}

fn instant(day: Date, hour: u8) -> Instant {
    Instant::from_utc(DateTime::new(
        day,
        Time::new(hour, 0, 0).unwrap_or_else(|_| panic!("heure {hour}")),
    ))
}

fn hour() -> Option<EventEnd> {
    Some(EventEnd::Duration(
        EventDuration::new(0, 3600).unwrap_or_else(|e| panic!("durée : {e}")),
    ))
}

fn event(input: EventInput) -> Event {
    Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("événement refusé : {e}"))
}

fn object(master: Option<Event>, overrides: Vec<Event>) -> CalendarObject {
    CalendarObject::new(master, overrides).unwrap_or_else(|e| panic!("objet refusé : {e}"))
}

/// Événement d'une heure, le `day` à 10 h (Paris).
fn meeting(uid: &str, day: Date, title: &str, location: &str, description: &str) -> CalendarObject {
    let mut input = EventInput::new(uid, paris(day, 10, 0));
    input.end = hour();
    input.title = title.to_owned();
    input.location = location.to_owned();
    input.description = description.to_owned();
    object(Some(event(input)), vec![])
}

/// Série hebdomadaire sans fin depuis `day`, titrée `title`.
fn weekly(uid: &str, day: Date, title: &str) -> CalendarObject {
    let mut input = EventInput::new(uid, paris(day, 9, 0));
    input.end = hour();
    input.title = title.to_owned();
    let mut rule = RecurrenceRuleInput::new(Frequency::Weekly);
    rule.end = RecurrenceEnd::Forever;
    input.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("règle : {e}")));
    object(Some(event(input)), vec![])
}

fn calendar(raw: &str) -> Calendar {
    Calendar {
        name: CalendarName::new(raw).unwrap_or_else(|e| panic!("nom : {e}")),
        color: LabelColor::new(0x33, 0x66, 0xcc),
        visible: true,
        owner: CalendarOwner::ThisComputer,
    }
}

fn query(raw: &str) -> EventQuery {
    EventQuery::parse(raw).unwrap_or_else(|e| panic!("requête {raw} : {e}"))
}

// ---------------------------------------------------------------------
// Contrat
// ---------------------------------------------------------------------

/// Contrat de la recherche (base sans agenda au départ) : champs
/// cherchés, accents et casse, préfixes et phrases, tous les termes dans
/// un même événement, agendas masqués, syntaxe du moteur neutralisée,
/// ordre et borne, index tenu à jour par les écritures.
#[allow(clippy::too_many_lines)]
pub async fn calendar_search_contract<S>(store: &S) -> Result<(), CalendarStoreError>
where
    S: CalendarStore + CalendarQuery + CalendarSearchIndex,
{
    let now = instant(date(2025, 6, 1), 12);
    let find = |raw: &'static str| async move {
        let found = store.search_events(&query(raw), now, 50).await?;
        let mut uids: Vec<String> = found.iter().map(|e| e.object.uid().to_owned()).collect();
        uids.sort();
        Ok::<_, CalendarStoreError>(uids)
    };

    let local = store
        .create_calendar(&calendar("Sur cet ordinateur"), true)
        .await?;
    let work = store.create_calendar(&calendar("Travail"), false).await?;
    let hidden = store.create_calendar(&calendar("Masqué"), false).await?;
    store.set_calendar_visible(hidden.id, false).await?;

    store
        .create_object(
            local.id,
            &meeting(
                "budget@",
                date(2025, 6, 11),
                "Réunion budget",
                "Salle Émile-Zola",
                "Préparer les chiffres\ndu trimestre",
            ),
        )
        .await?;
    store
        .create_object(
            work.id,
            &meeting(
                "dejeuner@",
                date(2025, 6, 12),
                "Déjeuner d'équipe",
                "Café de la gare",
                "",
            ),
        )
        .await?;
    // Série dont une occurrence modifiée a son propre texte.
    let series = {
        let master = weekly("hebdo@", date(2025, 1, 6), "Point hebdo");
        let mut moved = EventInput::new("hebdo@", paris(date(2025, 1, 14), 9, 0));
        moved.end = hour();
        moved.recurrence_id = Some(paris(date(2025, 1, 13), 9, 0));
        moved.title = "Point hebdo déplacé".to_owned();
        moved.description = "Exceptionnel".to_owned();
        object(master.master().cloned(), vec![event(moved)])
    };
    store.create_object(work.id, &series).await?;
    store
        .create_object(
            hidden.id,
            &meeting("masque@", date(2025, 6, 11), "Réunion secrète", "", ""),
        )
        .await?;

    // Champs, accents, casse, préfixe ; agenda masqué écarté.
    assert_eq!(find("reunion").await?, vec!["budget@"], "accents");
    assert_eq!(find("RÉU").await?, vec!["budget@"], "préfixe et casse");
    assert_eq!(find("emile zola").await?, vec!["budget@"], "lieu");
    assert_eq!(find("trimestre").await?, vec!["budget@"], "description");
    assert_eq!(
        find("exceptionnel").await?,
        vec!["hebdo@"],
        "occurrence modifiée"
    );
    assert_eq!(
        find("hebdo").await?,
        vec!["hebdo@"],
        "série rendue une fois"
    );
    // Phrases : mots consécutifs, dans l'ordre.
    assert_eq!(find(r#""de la gare""#).await?, vec!["dejeuner@"]);
    assert_eq!(find(r#""la de gare""#).await?, Vec::<String>::new());
    assert_eq!(
        find(r#""gar""#).await?,
        Vec::<String>::new(),
        "phrase exacte"
    );
    // Tous les termes, dans un même événement (champs différents admis).
    assert_eq!(find("budget chiffres salle").await?, vec!["budget@"]);
    assert_eq!(find("reunion dejeuner").await?, Vec::<String>::new());
    assert_eq!(find("introuvable").await?, Vec::<String>::new());
    assert_eq!(find("").await?, Vec::<String>::new(), "requête vide");
    // La syntaxe du moteur n'est jamais interprétée.
    for raw in [
        "budget OR dejeuner",
        "NEAR(budget dejeuner)",
        "title:budget",
        "^budget",
        "budget*",
        "\"budget",
        "budget AND",
        "NOT budget",
        "e",
    ] {
        store.search_events(&query(raw), now, 50).await?;
    }
    assert_eq!(find("budget OR dejeuner").await?, Vec::<String>::new());

    // Ordre et borne : plages non finies d'abord, par début, puis finies.
    for (uid, day) in [
        ("passe@", date(2020, 3, 1)),
        ("futur@", date(2030, 3, 1)),
        ("proche@", date(2026, 3, 1)),
    ] {
        store
            .create_object(local.id, &meeting(uid, day, "Atelier", "", ""))
            .await?;
    }
    store
        .create_object(
            local.id,
            &weekly("serie@", date(2020, 1, 6), "Atelier du lundi"),
        )
        .await?;
    store
        .create_object(
            local.id,
            &meeting("tres-passe@", date(2019, 3, 1), "Atelier", "", ""),
        )
        .await?;
    let ordered: Vec<String> = store
        .search_events(&query("atelier"), now, 50)
        .await?
        .iter()
        .map(|e| e.object.uid().to_owned())
        .collect();
    assert_eq!(
        ordered,
        vec!["serie@", "proche@", "futur@", "passe@", "tres-passe@"],
        "ordre des objets trouvés"
    );
    let bounded = store.search_events(&query("atelier"), now, 2).await?;
    let bounded: Vec<&str> = bounded.iter().map(|e| e.object.uid()).collect();
    assert_eq!(bounded, vec!["serie@", "proche@"], "borne");
    let in_calendar = store.search_events(&query("dejeuner"), now, 50).await?;
    assert_eq!(
        in_calendar
            .iter()
            .map(|e| e.calendar)
            .collect::<Vec<CalendarId>>(),
        vec![work.id],
        "agenda de l'objet"
    );
    assert_eq!(in_calendar.first().map(|e| &e.object).cloned(), {
        store.object(work.id, "dejeuner@").await?
    });

    // Index tenu à jour : remplacement, suppression, agenda affiché,
    // agenda supprimé.
    store
        .replace_object(
            local.id,
            &meeting("budget@", date(2025, 6, 11), "Comité", "", ""),
        )
        .await?;
    assert_eq!(find("budget").await?, Vec::<String>::new(), "ancien titre");
    assert_eq!(find("comite").await?, vec!["budget@"], "nouveau titre");
    assert!(store.delete_object(local.id, "budget@").await?);
    assert_eq!(
        find("comite").await?,
        Vec::<String>::new(),
        "objet supprimé"
    );
    store.set_calendar_visible(hidden.id, true).await?;
    assert_eq!(find("secrete").await?, vec!["masque@"], "agenda affiché");
    store.delete_calendar(work.id).await?;
    assert_eq!(
        find("dejeuner").await?,
        Vec::<String>::new(),
        "agenda supprimé"
    );
    assert_eq!(find("hebdo").await?, Vec::<String>::new());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn in_memory_calendar_search_passes_contract() -> Result<(), CalendarStoreError> {
        calendar_search_contract(&InMemoryCalendarStore::default()).await
    }
}

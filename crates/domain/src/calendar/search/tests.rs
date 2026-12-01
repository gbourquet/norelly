#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::time::{Date, DateTime, Time};

fn date(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap()
}

fn at(d: Date, hour: u8) -> Instant {
    Instant::from_utc(DateTime::new(d, Time::new(hour, 0, 0).unwrap()))
}

fn calendar(raw: i64) -> CalendarId {
    CalendarId::new(raw).unwrap()
}

fn terms(input: &str) -> Vec<(String, bool)> {
    EventQuery::parse(input)
        .unwrap()
        .terms()
        .iter()
        .map(|t| (t.text.clone(), t.phrase))
        .collect()
}

#[test]
fn query_reads_words_and_phrases() {
    assert_eq!(
        terms(r#"  réu "salle 2"  budget"#),
        vec![
            ("réu".to_owned(), false),
            ("salle 2".to_owned(), true),
            ("budget".to_owned(), false),
        ]
    );
    // Guillemet final facultatif, phrase collée à un mot.
    assert_eq!(
        terms(r#"dîner"chez Paul"#),
        vec![("dîner".to_owned(), false), ("chez Paul".to_owned(), true)]
    );
}

#[test]
fn query_ignores_terms_without_letters() {
    assert_eq!(terms(r#"- !! "" " ... " ?"#), vec![]);
    assert!(EventQuery::parse("   ").unwrap().is_empty());
    assert!(!EventQuery::parse("a").unwrap().is_empty());
    // Les opérateurs du courrier ne sont que du texte.
    assert_eq!(terms("from:paul"), vec![("from:paul".to_owned(), false)]);
}

#[test]
fn query_is_bounded() {
    let long = "a".repeat(MAX_QUERY_CHARS + 1);
    assert_eq!(EventQuery::parse(&long), Err(QueryError::TooLong));
    assert!(EventQuery::parse(&"é".repeat(MAX_QUERY_CHARS)).is_ok());
    let many = vec!["mot"; MAX_CLAUSES + 1].join(" ");
    assert_eq!(EventQuery::parse(&many), Err(QueryError::TooManyClauses));
    let enough = vec!["mot"; MAX_CLAUSES].join(" ");
    assert_eq!(
        EventQuery::parse(&enough).unwrap().terms().len(),
        MAX_CLAUSES
    );
}

#[test]
fn page_size_is_clamped() {
    assert_eq!(EventSearchPageSize::new(0).get(), 1);
    assert_eq!(EventSearchPageSize::new(20).get(), 20);
    assert_eq!(
        EventSearchPageSize::new(u32::MAX).get(),
        MAX_EVENT_SEARCH_PAGE
    );
}

#[test]
fn timing_counts_ongoing_as_upcoming() {
    let now = at(date(2025, 6, 10), 12);
    let t = |s: u8, e: u8| EventTiming::of(at(date(2025, 6, 10), s), at(date(2025, 6, 10), e), now);
    assert_eq!(t(9, 10), EventTiming::Past);
    assert_eq!(t(11, 13), EventTiming::Upcoming, "en cours");
    assert_eq!(t(14, 15), EventTiming::Upcoming);
    assert_eq!(t(12, 12), EventTiming::Upcoming, "durée nulle maintenant");
    assert_eq!(t(11, 12), EventTiming::Past, "fini à l'instant");
}

/// Résultat d'une heure, le jour `d` à `hour` h, dans l'agenda 1.
fn key(uid: &str, d: Date, hour: u8, now: Instant) -> EventSearchKey {
    EventSearchKey::new(at(d, hour), at(d, hour + 1), now, calendar(1), uid)
}

fn uids(keys: &[EventSearchKey], ranks: &[usize]) -> Vec<String> {
    ranks.iter().map(|&r| keys[r].uid.clone()).collect()
}

#[test]
fn results_come_upcoming_by_proximity_then_past_most_recent_first() {
    let now = at(date(2025, 6, 10), 12);
    let keys = vec![
        key("ancien", date(2020, 1, 1), 9, now),
        key("lointain", date(2030, 1, 1), 9, now),
        key("hier", date(2025, 6, 9), 9, now),
        key("demain", date(2025, 6, 11), 9, now),
        // De 11 h à 13 h : en cours à midi.
        EventSearchKey::new(
            at(date(2025, 6, 10), 11),
            at(date(2025, 6, 10), 13),
            now,
            calendar(1),
            "en-cours",
        ),
    ];
    let page = search_page(
        &keys,
        &EventSearchStart::First(now),
        EventSearchPageSize::new(10),
    );
    assert_eq!(
        uids(&keys, &page.ranks),
        vec!["en-cours", "demain", "lointain", "hier", "ancien"]
    );
    assert_eq!(page.next, None, "tout tient dans la page");
}

#[test]
fn same_start_is_ordered_by_calendar_then_uid() {
    let now = at(date(2025, 6, 10), 12);
    let start = at(date(2025, 6, 11), 9);
    let end = at(date(2025, 6, 11), 10);
    let keys = vec![
        EventSearchKey::new(start, end, now, calendar(2), "a"),
        EventSearchKey::new(start, end, now, calendar(1), "b"),
        EventSearchKey::new(start, end, now, calendar(1), "a"),
    ];
    let mut sorted = keys.clone();
    sorted.sort();
    let order: Vec<(i64, &str)> = sorted
        .iter()
        .map(|k| (k.calendar.get(), k.uid.as_str()))
        .collect();
    assert_eq!(order, vec![(1, "a"), (1, "b"), (2, "a")]);
}

#[test]
fn pages_resume_after_cursor_with_the_same_now() {
    let now = at(date(2025, 6, 10), 12);
    let keys: Vec<EventSearchKey> = (1..=5)
        .map(|day| key(&format!("j{day}"), date(2025, 6, 10 + day), 9, now))
        .chain([key("passe", date(2025, 6, 1), 9, now)])
        .collect();
    let size = EventSearchPageSize::new(2);
    let first = search_page(&keys, &EventSearchStart::First(now), size);
    assert_eq!(uids(&keys, &first.ranks), vec!["j1", "j2"]);
    let cursor = first.next.unwrap();
    assert_eq!(cursor.now, now);
    // Relu de son texte.
    let cursor = EventSearchCursor::parse(&cursor.encode()).unwrap();
    let start = EventSearchStart::After(cursor);
    assert_eq!(start.now(), now);
    let second = search_page(&keys, &start, size);
    assert_eq!(uids(&keys, &second.ranks), vec!["j3", "j4"]);
    let third = search_page(&keys, &EventSearchStart::After(second.next.unwrap()), size);
    assert_eq!(uids(&keys, &third.ranks), vec!["j5", "passe"]);
    assert_eq!(third.next, None);
}

#[test]
fn cursor_round_trips_and_rejects_tampering() {
    let cursor = EventSearchCursor {
        now: at(date(2025, 6, 10), 12),
        after: EventSearchKey {
            timing: EventTiming::Past,
            start: at(date(2024, 2, 29), 8),
            calendar: calendar(7),
            uid: "a;b@exemple".to_owned(),
        },
    };
    assert_eq!(EventSearchCursor::parse(&cursor.encode()), Ok(cursor));
    for bad in [
        "",
        "x;u;0;1;a",
        "0;x;0;1;a",
        "0;u;0;0;a",
        "0;u;0;1;",
        "0;u;0;1",
        "0;u;999999999999999;1;a",
    ] {
        assert_eq!(
            EventSearchCursor::parse(bad),
            Err(EventSearchCursorError),
            "{bad}"
        );
    }
    let long = format!("0;u;0;1;{}", "a".repeat(MAX_EVENT_SEARCH_CURSOR_LEN));
    assert_eq!(EventSearchCursor::parse(&long), Err(EventSearchCursorError));
}

const WINDOW: i64 = EVENT_SEARCH_WINDOW_DAYS * SECONDS_PER_DAY;

fn bounds(windows: &[ExpansionRange]) -> Vec<(i64, i64)> {
    windows
        .iter()
        .map(|w| (w.start().unix_seconds(), w.end().unix_seconds()))
        .collect()
}

fn span(start: i64, end: Option<i64>) -> ObjectSpan {
    ObjectSpan {
        start: Instant::from_unix_seconds(start).unwrap(),
        end: end.map(|e| Instant::from_unix_seconds(e).unwrap()),
    }
}

#[test]
fn upcoming_windows_start_at_now_or_span_and_stop_at_its_end() {
    let now = 1_750_000_000;
    let at_now = Instant::from_unix_seconds(now).unwrap();
    // Série sans fin commencée avant : cinq périodes depuis maintenant.
    let forever = upcoming_windows(span(now - 10 * WINDOW, None), at_now);
    assert_eq!(forever.len(), EVENT_SEARCH_WINDOWS);
    assert_eq!(bounds(&forever)[0], (now, now + WINDOW));
    assert_eq!(bounds(&forever)[1], (now + WINDOW, now + 2 * WINDOW));
    // Événement futur : depuis son début, jusqu'à sa fin.
    assert_eq!(
        bounds(&upcoming_windows(span(now + 100, Some(now + 500)), at_now)),
        vec![(now + 100, now + 500)]
    );
    // Plage finie : rien à venir.
    assert_eq!(
        upcoming_windows(span(now - 500, Some(now - 100)), at_now),
        vec![]
    );
    // Plage qui finit pendant la deuxième période.
    assert_eq!(
        bounds(&upcoming_windows(
            span(now - 500, Some(now + WINDOW + 10)),
            at_now
        )),
        vec![(now, now + WINDOW), (now + WINDOW, now + WINDOW + 10)]
    );
}

#[test]
fn past_windows_go_back_from_now_or_span_end_to_its_start() {
    let now = 1_750_000_000;
    let at_now = Instant::from_unix_seconds(now).unwrap();
    let forever = past_windows(span(now - 10 * WINDOW, None), at_now);
    assert_eq!(forever.len(), EVENT_SEARCH_WINDOWS);
    assert_eq!(bounds(&forever)[0], (now - WINDOW, now));
    assert_eq!(bounds(&forever)[1], (now - 2 * WINDOW, now - WINDOW));
    assert_eq!(
        bounds(&past_windows(span(now - 500, Some(now - 100)), at_now)),
        vec![(now - 500, now - 100)]
    );
    // Plage future : rien de passé.
    assert_eq!(
        past_windows(span(now + 100, Some(now + 500)), at_now),
        vec![]
    );
    // Aux bornes des instants : jamais de période vide ni de débordement.
    let end = past_windows(span(Instant::MIN.unix_seconds(), None), Instant::MIN);
    assert_eq!(end, vec![]);
    let top = upcoming_windows(span(Instant::MAX.unix_seconds() - 10, None), Instant::MAX);
    assert_eq!(top, vec![]);
}

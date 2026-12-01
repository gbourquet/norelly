#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::time::{DateTime, Time};

fn date(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap()
}

fn at(d: Date, hour: u8) -> Instant {
    Instant::from_utc(DateTime::new(d, Time::new(hour, 0, 0).unwrap()))
}

fn midnight(d: Date) -> Instant {
    at(d, 0)
}

fn calendar(raw: i64) -> CalendarId {
    CalendarId::new(raw).unwrap()
}

/// Occurrence d'une heure, le jour `d` à `hour` h, dans l'agenda 1.
fn key(uid: &str, d: Date, hour: u8) -> OccurrenceKey {
    OccurrenceKey::new(at(d, hour), at(d, hour + 1), calendar(1), uid, None)
}

fn uids(keys: &[OccurrenceKey], ranks: &[usize]) -> Vec<String> {
    ranks.iter().map(|&r| keys[r].uid.clone()).collect()
}

/// Page complète : lit les fenêtres demandées dans `all` (toutes les
/// occurrences, triées ou non), comme le ferait le cas d'usage.
fn page(start: PlanningStart, limit: u32, all: &[OccurrenceKey]) -> (Vec<String>, Option<String>) {
    let mut scan = PlanningScan::new(start, PlanningPageSize::new(limit));
    let mut out = Vec::new();
    while let Some((first, end)) = scan.next_window() {
        let (from, to) = (midnight(first), midnight(end));
        let window: Vec<OccurrenceKey> = all
            .iter()
            .filter(|k| k.start < to && k.end > from)
            .cloned()
            .collect();
        let kept = scan.take(from, &window);
        out.extend(uids(&window, &kept));
    }
    (out, scan.next_cursor().map(|c| c.encode()))
}

fn resume(cursor: &str) -> PlanningStart {
    PlanningStart::After(PlanningCursor::parse(cursor).unwrap())
}

#[test]
fn taille_de_page_ramenee_de_un_au_plafond() {
    assert_eq!(PlanningPageSize::new(0).get(), 1);
    assert_eq!(PlanningPageSize::new(50).get(), 50);
    assert_eq!(PlanningPageSize::new(100_000).get(), MAX_PLANNING_PAGE);
}

#[test]
fn cle_rangee_par_debut_fin_agenda_uid_puis_date_dans_la_serie() {
    let d = date(2026, 12, 1);
    let a = key("b@", d, 9);
    let b = key("a@", d, 10);
    assert!(a < b, "le début d'abord");
    let short = OccurrenceKey::new(at(d, 9), at(d, 10), calendar(2), "a@", None);
    let long = OccurrenceKey::new(at(d, 9), at(d, 11), calendar(1), "a@", None);
    assert!(short < long, "puis la fin");
    assert!(key("a@", d, 9) < key("b@", d, 9), "puis l'UID");
    let first = OccurrenceKey::new(
        at(d, 9),
        at(d, 10),
        calendar(1),
        "s@",
        Some(&EventTime::Date(date(2026, 11, 30))),
    );
    let moved = OccurrenceKey::new(
        at(d, 9),
        at(d, 10),
        calendar(1),
        "s@",
        Some(&EventTime::Date(date(2026, 12, 1))),
    );
    assert!(first < moved, "puis la date dans la série");
    assert_eq!(moved.recurrence.as_deref(), Some("2026-12-01"));
}

#[test]
fn curseur_relu_a_l_identique() {
    let d = date(2026, 12, 1);
    let with_key = PlanningCursor {
        window: d,
        after: Some(OccurrenceKey::new(
            at(d, 9),
            at(d, 10),
            calendar(3),
            "a;b@exemple",
            Some(&EventTime::Floating(DateTime::new(
                d,
                Time::new(9, 0, 0).unwrap(),
            ))),
        )),
    };
    assert_eq!(PlanningCursor::parse(&with_key.encode()), Ok(with_key));
    let bare = PlanningCursor {
        window: d,
        after: None,
    };
    assert_eq!(PlanningCursor::parse(&bare.encode()), Ok(bare));
}

#[test]
fn curseur_modifie_refuse() {
    let too_long = "1".repeat(MAX_PLANNING_CURSOR_LEN + 1);
    let long_uid = format!("20000;0;0;1;-;{}", "u".repeat(MAX_EVENT_UID_CHARS + 1));
    for raw in [
        "",
        "x",
        "99999999999",
        "20000;0",
        "20000;10;0;1;-;a@",
        "20000;0;0;0;-;a@",
        "20000;0;0;1;-;",
        "20000;0;0;1;2026;a@",
        "20000;0;0;1;r;a@",
        "20000;0;0;1;r2026<script>;a@",
        "20000;999999999999999;999999999999999;1;-;a@",
        &too_long,
        &long_uid,
    ] {
        assert_eq!(
            PlanningCursor::parse(raw),
            Err(PlanningCursorError),
            "{raw}"
        );
    }
}

#[test]
fn premiere_page_prend_les_occurrences_deja_commencees_puis_dans_l_ordre() {
    let today = date(2026, 12, 1);
    let started = OccurrenceKey::new(
        at(date(2026, 11, 30), 9),
        at(date(2026, 12, 2), 9),
        calendar(1),
        "conference@",
        None,
    );
    let all = [
        key("demain@", date(2026, 12, 2), 9),
        key("passe@", date(2026, 11, 20), 9),
        started,
        key("matin@", today, 8),
        key("loin@", date(2027, 2, 15), 8),
    ];
    let (uids, next) = page(PlanningStart::From(today), 10, &all);
    assert_eq!(uids, ["conference@", "matin@", "demain@", "loin@"]);
    // Page incomplète après plus d'un an : la suite est encore possible.
    let next = next.unwrap();
    assert_eq!(PlanningCursor::parse(&next).unwrap().after, None);
}

#[test]
fn pages_successives_sans_perte_ni_doublon() {
    let today = date(2026, 12, 1);
    let mut all = vec![OccurrenceKey::new(
        at(date(2026, 11, 28), 9),
        at(date(2026, 12, 3), 9),
        calendar(1),
        "a-deja@",
        None,
    )];
    all.push(OccurrenceKey::new(
        at(date(2026, 11, 29), 9),
        at(date(2026, 12, 3), 9),
        calendar(1),
        "b-deja@",
        None,
    ));
    // Deux occurrences par jour pendant trois mois, et deux à la même
    // heure : la clé les départage.
    for offset in 0..90 {
        let d = today.add_days(offset).unwrap();
        all.push(key(&format!("{offset:03}-matin@"), d, 8));
        all.push(key(&format!("{offset:03}-soir@"), d, 18));
    }
    all.push(key("zz-meme-heure@", today.add_days(40).unwrap(), 8));
    let mut seen = Vec::new();
    let mut start = PlanningStart::From(today);
    let mut pages = 0;
    loop {
        // Page de 7 : la limite tombe au milieu d'une fenêtre, et sur les
        // occurrences déjà commencées.
        let (uids, next) = page(start, 7, &all);
        seen.extend(uids);
        pages += 1;
        assert!(pages < 100, "le planning doit finir");
        match next {
            Some(cursor) => start = resume(&cursor),
            None => break,
        }
    }
    let mut expected: Vec<OccurrenceKey> = all.clone();
    expected.sort();
    let expected: Vec<String> = expected.into_iter().map(|k| k.uid).collect();
    assert_eq!(seen, expected);
}

#[test]
fn page_pleine_reprend_dans_la_fenetre_de_la_derniere_occurrence() {
    let today = date(2026, 12, 1);
    let all = [
        key("a@", today, 8),
        key("b@", today, 9),
        key("c@", today, 10),
    ];
    let (uids, next) = page(PlanningStart::From(today), 2, &all);
    assert_eq!(uids, ["a@", "b@"]);
    let cursor = PlanningCursor::parse(&next.unwrap()).unwrap();
    assert_eq!(cursor.window, today);
    assert_eq!(cursor.after, Some(all[1].clone()));
}

#[test]
fn une_annee_sans_rien_termine_le_planning() {
    let today = date(2026, 12, 1);
    let far = key(
        "lointain@",
        today.add_days(PLANNING_SCAN_DAYS * 2).unwrap(),
        8,
    );
    let (uids, next) = page(PlanningStart::From(today), 10, &[far]);
    assert!(uids.is_empty());
    assert_eq!(next, None);
}

#[test]
fn une_page_parcourt_au_plus_la_duree_prevue() {
    let mut scan = PlanningScan::new(
        PlanningStart::From(date(2026, 12, 1)),
        PlanningPageSize::new(10),
    );
    let mut windows = 0;
    while let Some((first, end)) = scan.next_window() {
        assert_eq!(
            end.days_since_epoch() - first.days_since_epoch(),
            PLANNING_WINDOW_DAYS
        );
        scan.take(midnight(first), &[]);
        windows += 1;
    }
    assert_eq!(
        i64::from(windows) * PLANNING_WINDOW_DAYS,
        PLANNING_SCAN_DAYS
    );
}

#[test]
fn fin_des_dates_termine_le_planning() {
    let last = date(9999, 12, 20);
    let mut scan = PlanningScan::new(PlanningStart::From(last), PlanningPageSize::new(10));
    assert_eq!(scan.next_window(), None);
    assert_eq!(scan.next_cursor(), None);

    let mut scan = PlanningScan::new(
        PlanningStart::From(date(2026, 12, 1)),
        PlanningPageSize::new(10),
    );
    assert!(scan.next_window().is_some());
    scan.end();
    assert_eq!(scan.next_window(), None);
    assert_eq!(scan.next_cursor(), None);
}

#[test]
fn reprise_sans_cle_ne_reprend_pas_les_occurrences_commencees_avant() {
    let window = date(2027, 1, 1);
    let all = [
        OccurrenceKey::new(
            at(date(2026, 12, 30), 9),
            at(date(2027, 1, 2), 9),
            calendar(1),
            "avant@",
            None,
        ),
        key("dedans@", window, 9),
    ];
    let cursor = PlanningCursor {
        window,
        after: None,
    };
    let (uids, _) = page(PlanningStart::After(cursor), 10, &all);
    assert_eq!(uids, ["dedans@"]);
}

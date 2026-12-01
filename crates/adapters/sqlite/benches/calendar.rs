//! Banc de la lecture par période de l'agenda (ADR-018) sur un gros
//! agenda synthétique : [`EVENTS`] événements simples et [`SERIES`]
//! séries ([`synthetic_agenda`]). Mesure la requête d'une semaine et d'un
//! mois affiché (six semaines) : objets de la période relus et revalidés
//! par le domaine ; puis la recherche plein texte (titre, lieu,
//! description) : un mot présent partout (au plus
//! [`MAX_EVENT_SEARCH_MATCHES`] objets rangés), une phrase rare, un
//! préfixe des séries. Le développement des séries est mesuré, avec la
//! requête, par le banc du cas d'usage (`cargo bench -p
//! norelly-application`). Seuils vérifiés avant les mesures `criterion` ;
//! `cargo bench -p norelly-sqlite -- --test` échoue s'ils sont dépassés.

use std::path::PathBuf;
use std::time::{Duration, Instant as Clock};

use criterion::{Criterion, criterion_group, criterion_main};
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::search::{EventQuery, MAX_EVENT_SEARCH_MATCHES};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{CalendarQuery, CalendarSearchIndex, CalendarStore};
use norelly_sqlite::Database;
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_test_support::calendar_store_contracts::synthetic_agenda;
use tokio::runtime::Runtime;

/// Événements simples de l'agenda.
const EVENTS: usize = 20_000;
/// Séries de l'agenda.
const SERIES: usize = 500;
/// Seuil de la requête d'une période, médiane.
const READ_THRESHOLD: Duration = Duration::from_millis(50);
/// Seuil d'une recherche, médiane.
const SEARCH_THRESHOLD: Duration = Duration::from_millis(100);

struct Fixture {
    rt: Runtime,
    store: SqliteCalendarStore,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Agenda de [`EVENTS`] événements et [`SERIES`] séries, réparti sur deux
/// agendas affichés.
fn fixture() -> Fixture {
    let rt = Runtime::new().unwrap_or_else(|e| panic!("{e}"));
    let dir = std::env::temp_dir().join(format!("norelly-bench-calendar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let db = Database::open(
        &dir.join("bench.sqlite3"),
        norelly_test_support::contact_import_contracts::FakeNfc,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let store = SqliteCalendarStore::new(db);
    let started = Clock::now();
    rt.block_on(async {
        let mut calendars = Vec::new();
        for (name, primary) in [("Sur cet ordinateur", true), ("Travail", false)] {
            let calendar = Calendar {
                name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            };
            let stored = store
                .create_calendar(&calendar, primary)
                .await
                .unwrap_or_else(|e| panic!("{e}"));
            calendars.push(stored.id);
        }
        for (i, object) in synthetic_agenda(EVENTS, SERIES).iter().enumerate() {
            store
                .create_object(calendars[i % 2], object)
                .await
                .unwrap_or_else(|e| panic!("{e}"));
        }
    });
    eprintln!(
        "agenda de {EVENTS} événements et {SERIES} séries écrit en {:?}",
        started.elapsed()
    );
    Fixture { rt, store, dir }
}

fn midnight(year: i32, month: u8, day: u8) -> Instant {
    Instant::from_utc(DateTime::new(
        Date::new(year, month, day).unwrap_or_else(|e| panic!("{e}")),
        Time::MIDNIGHT,
    ))
}

/// Semaine du lundi 9 juin 2025.
fn week() -> ExpansionRange {
    ExpansionRange::new(midnight(2025, 6, 9), midnight(2025, 6, 16))
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Mois de juin 2025 tel qu'affiché : six semaines, du lundi 26 mai.
fn month() -> ExpansionRange {
    ExpansionRange::new(midnight(2025, 5, 26), midnight(2025, 7, 7))
        .unwrap_or_else(|e| panic!("{e}"))
}

fn read(f: &Fixture, range: ExpansionRange) -> usize {
    f.rt.block_on(f.store.objects_in(range))
        .unwrap_or_else(|e| panic!("{e}"))
        .len()
}

/// Objets trouvés par la recherche `raw` au 11 juin 2025.
fn search(f: &Fixture, raw: &str) -> usize {
    let query = EventQuery::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    f.rt.block_on(
        f.store
            .search_events(&query, midnight(2025, 6, 11), MAX_EVENT_SEARCH_MATCHES),
    )
    .unwrap_or_else(|e| panic!("{e}"))
    .len()
}

/// Médiane de `runs` exécutions.
fn median(runs: usize, mut f: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..runs)
        .map(|_| {
            let t = Clock::now();
            f();
            t.elapsed()
        })
        .collect();
    times.sort();
    times.get(runs / 2).copied().unwrap_or_default()
}

fn bench(c: &mut Criterion) {
    let f = fixture();
    for (name, range) in [("une semaine", week()), ("un mois", month())] {
        let objects = read(&f, range);
        let time = median(31, || {
            read(&f, range);
        });
        eprintln!("requête sur {name} : {objects} objets, médiane {time:?}");
        assert!(
            time <= READ_THRESHOLD,
            "requête sur {name} : {time:?} > {READ_THRESHOLD:?}"
        );
    }
    for raw in ["rendez", "\"rendez-vous 12345\"", "seri"] {
        let objects = search(&f, raw);
        let time = median(31, || {
            search(&f, raw);
        });
        eprintln!("recherche « {raw} » : {objects} objets, médiane {time:?}");
        assert!(objects > 0, "recherche « {raw} » : rien trouvé");
        assert!(
            time <= SEARCH_THRESHOLD,
            "recherche « {raw} » : {time:?} > {SEARCH_THRESHOLD:?}"
        );
    }
    c.bench_function("agenda : requête d'une semaine", |b| {
        b.iter(|| read(&f, week()));
    });
    c.bench_function("agenda : requête d'un mois", |b| {
        b.iter(|| read(&f, month()));
    });
    c.bench_function("agenda : recherche d'un mot présent partout", |b| {
        b.iter(|| search(&f, "rendez"));
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);

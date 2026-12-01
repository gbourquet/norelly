//! Banc de la lecture d'une période de l'agenda ([`ReadPeriod`],
//! ADR-018) de bout en bout : requête SQLite puis développement des
//! séries par l'adaptateur réel ([`CalcardExpander`]), sur un gros agenda
//! synthétique de [`EVENTS`] événements et [`SERIES`] séries
//! ([`synthetic_agenda`]). Vues semaine et mois (six semaines). Seuils
//! vérifiés avant les mesures `criterion` ; `cargo bench -p
//! norelly-application -- --test` échoue s'ils sont dépassés. La requête
//! seule est mesurée par le banc `calendar` de `norelly-sqlite`.

use std::path::PathBuf;
use std::time::{Duration, Instant as Clock};

use criterion::{Criterion, criterion_group, criterion_main};
use norelly_application::calendar::{Period, ReadPeriod};
use norelly_calendar::CalcardExpander;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::CalendarStore;
use norelly_sqlite::Database;
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_test_support::calendar_store_contracts::synthetic_agenda;
use tokio::runtime::Runtime;

/// Événements simples de l'agenda.
const EVENTS: usize = 20_000;
/// Séries de l'agenda.
const SERIES: usize = 500;
/// Seuil de la lecture d'une période (requête et développement), médiane.
const READ_THRESHOLD: Duration = Duration::from_millis(100);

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

fn fixture() -> Fixture {
    let rt = Runtime::new().unwrap_or_else(|e| panic!("{e}"));
    let dir = std::env::temp_dir().join(format!(
        "norelly-bench-calendar-period-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let db = Database::open(
        &dir.join("bench.sqlite3"),
        norelly_test_support::contact_import_contracts::FakeNfc,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let store = SqliteCalendarStore::new(db);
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
    Fixture { rt, store, dir }
}

fn midnight(year: i32, month: u8, day: u8) -> Instant {
    Instant::from_utc(DateTime::new(
        Date::new(year, month, day).unwrap_or_else(|e| panic!("{e}")),
        Time::MIDNIGHT,
    ))
}

fn read(f: &Fixture, range: ExpansionRange) -> Period {
    let zone = TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"));
    f.rt.block_on(
        ReadPeriod {
            query: &f.store,
            expander: &CalcardExpander,
        }
        .execute(range, &zone),
    )
    .unwrap_or_else(|e| panic!("{e}"))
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
    let week = ExpansionRange::new(midnight(2025, 6, 9), midnight(2025, 6, 16))
        .unwrap_or_else(|e| panic!("{e}"));
    let month = ExpansionRange::new(midnight(2025, 5, 26), midnight(2025, 7, 7))
        .unwrap_or_else(|e| panic!("{e}"));
    for (name, range) in [("une semaine", week), ("un mois", month)] {
        let period = read(&f, range);
        assert!(period.failed.is_empty(), "séries non développées");
        let time = median(31, || {
            read(&f, range);
        });
        eprintln!(
            "lecture sur {name} : {} objets, {} occurrences, médiane {time:?}",
            period.objects.len(),
            period.occurrences.len()
        );
        assert!(
            time <= READ_THRESHOLD,
            "lecture sur {name} : {time:?} > {READ_THRESHOLD:?}"
        );
    }
    c.bench_function("agenda : lecture d'une semaine", |b| {
        b.iter(|| read(&f, week));
    });
    c.bench_function("agenda : lecture d'un mois", |b| {
        b.iter(|| read(&f, month));
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);

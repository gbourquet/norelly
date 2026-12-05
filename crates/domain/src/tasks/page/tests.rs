use super::*;
use crate::calendar::event::tests::ZoneTable;
use crate::calendar::time::Date;
use crate::tasks::priority::{PriorityLevel, TaskPriority};
use crate::tasks::subtasks::MAX_SUBTASKS_SHOWN;
use crate::tasks::task::{MAX_TASK_NOTES_CHARS, TaskInput};

fn day(d: u8) -> Date {
    Date::new(2025, 6, d).unwrap()
}

fn wall(d: u8, h: u8, mi: u8) -> DateTime {
    DateTime::new(day(d), Time::new(h, mi, 0).unwrap())
}

fn zone(raw: &str) -> TimeZoneId {
    TimeZoneId::new(raw).unwrap()
}

fn stored(id: i64, due: Option<EventTime>) -> StoredTask {
    let mut input = TaskInput::new(format!("u{id}"));
    input.due = due;
    StoredTask {
        id: TaskId::new(id).unwrap(),
        list: TaskListId::new(1).unwrap(),
        task: Task::from_stored(input).unwrap(),
    }
}

/// Le 10 juin 2025 à 15 h UTC : 16 h à Paris (+1 dans [`ZoneTable`]).
fn now() -> TaskNow {
    TaskNow::new(
        Instant::from_utc(wall(10, 15, 0)),
        &zone("Europe/Paris"),
        &ZoneTable,
    )
    .unwrap()
}

fn key(due: EventTime) -> TaskDueKey {
    TaskDueKey::of(&stored(1, Some(due)).task, &ZoneTable)
}

#[test]
fn identifiant_positif() {
    assert_eq!(TaskId::new(0), None);
    assert_eq!(TaskId::new(-1), None);
    assert_eq!(TaskId::new(9).unwrap().get(), 9);
}

#[test]
fn taille_de_page_bornee() {
    assert_eq!(TaskPageSize::new(0).get(), 1);
    assert_eq!(TaskPageSize::new(50).get(), 50);
    assert_eq!(TaskPageSize::new(usize::MAX).get(), MAX_TASK_PAGE);
}

#[test]
fn instant_courant_dans_le_fuseau_de_l_utilisateur() {
    let now = now();
    assert_eq!(now.wall(), wall(10, 16, 0).seconds_since_epoch());
    assert_eq!(
        now.today_wall(),
        (
            wall(10, 0, 0).seconds_since_epoch(),
            wall(11, 0, 0).seconds_since_epoch()
        )
    );
    assert_eq!(
        now.today(),
        (
            Instant::from_utc(wall(9, 23, 0)),
            Instant::from_utc(wall(10, 23, 0))
        )
    );
    assert_eq!(now.offset(), 3600);
    assert_eq!(
        TaskNow::new(now.now(), &zone("Mars/Olympus"), &ZoneTable),
        Err(TimeZoneError::UnknownZone)
    );
}

#[test]
fn instant_courant_en_utc_sans_fuseaux() {
    for seconds in [0, 1_749_567_600, 1_749_599_999, -86_401] {
        let at = Instant::from_unix_seconds(seconds).unwrap();
        assert_eq!(
            TaskNow::utc(at),
            TaskNow::new(at, &TimeZoneId::utc(), &ZoneTable).unwrap(),
            "{seconds}"
        );
    }
}

#[test]
fn cle_d_echeance_de_chaque_forme() {
    assert_eq!(
        TaskDueKey::of(&stored(1, None).task, &ZoneTable),
        TaskDueKey::default()
    );
    // Date seule : sa dernière seconde, en heure murale.
    assert_eq!(
        key(EventTime::Date(day(10))).local,
        Some(wall(11, 0, 0).seconds_since_epoch() - 1)
    );
    assert_eq!(
        key(EventTime::Floating(wall(10, 8, 30))).local,
        Some(wall(10, 8, 30).seconds_since_epoch())
    );
    assert_eq!(
        key(EventTime::Utc(wall(10, 8, 30))).at,
        Some(Instant::from_utc(wall(10, 8, 30)))
    );
    // New York (-5) : 9 h y est 14 h UTC.
    assert_eq!(
        key(EventTime::Zoned {
            local: wall(10, 9, 0),
            zone: zone("America/New_York"),
        }),
        TaskDueKey {
            local: None,
            at: Some(Instant::from_utc(wall(10, 14, 0)))
        }
    );
    // Fuseau inconnu : lue comme une heure flottante.
    assert_eq!(
        key(EventTime::Zoned {
            local: wall(10, 9, 0),
            zone: zone("Mars/Olympus"),
        }),
        TaskDueKey {
            local: Some(wall(10, 9, 0).seconds_since_epoch()),
            at: None
        }
    );
}

#[test]
fn aujourd_hui_et_en_retard() {
    let now = now();
    let cases = [
        // (échéance, aujourd'hui, en retard)
        (EventTime::Date(day(10)), true, false),
        (EventTime::Date(day(9)), false, true),
        (EventTime::Date(day(11)), false, false),
        (EventTime::Floating(wall(10, 10, 0)), true, true),
        (EventTime::Floating(wall(10, 20, 0)), true, false),
        (EventTime::Floating(wall(11, 0, 0)), false, false),
        // 22 h 30 UTC : 23 h 30 à Paris ; 23 h 30 UTC : le lendemain.
        (EventTime::Utc(wall(10, 22, 30)), true, false),
        (EventTime::Utc(wall(10, 23, 30)), false, false),
        (EventTime::Utc(wall(9, 22, 59)), false, true),
        (
            EventTime::Zoned {
                local: wall(10, 9, 0),
                zone: zone("America/New_York"),
            },
            true,
            true,
        ),
    ];
    for (due, today, overdue) in cases {
        let k = key(due.clone());
        assert_eq!(now.is_today(k), today, "aujourd'hui : {due:?}");
        assert_eq!(now.is_overdue(k), overdue, "en retard : {due:?}");
    }
    assert!(!now.is_today(TaskDueKey::default()));
    assert!(!now.is_overdue(TaskDueKey::default()));
}

#[test]
fn filtres() {
    let now = now();
    let late = stored(1, Some(EventTime::Date(day(9)))).task;
    let today = stored(2, Some(EventTime::Date(day(10)))).task;
    let none = stored(3, None).task;
    let done_late = late.completed_at(now.now());
    let k = |t: &Task| TaskDueKey::of(t, &ZoneTable);
    let matching = |filter: TaskFilter| -> Vec<bool> {
        [&late, &today, &none, &done_late]
            .iter()
            .map(|t| filter.matches(t, k(t), &now))
            .collect()
    };
    assert_eq!(matching(TaskFilter::Open), [true, true, true, false]);
    assert_eq!(matching(TaskFilter::Today), [false, true, false, false]);
    assert_eq!(matching(TaskFilter::Overdue), [true, false, false, false]);
    assert_eq!(matching(TaskFilter::Done), [false, false, false, true]);
    assert_eq!(matching(TaskFilter::All), [true, true, true, true]);
}

#[test]
fn tri_par_echeance_toutes_formes_confondues() {
    let now = now();
    // Instants : 13 h 30 UTC (flottante 14 h 30 à Paris), 14 h UTC (New
    // York 9 h), 14 h 30 UTC, fin du jour à Paris (date seule).
    let floating = key(EventTime::Floating(wall(10, 14, 30)));
    let zoned = key(EventTime::Zoned {
        local: wall(10, 9, 0),
        zone: zone("America/New_York"),
    });
    let utc = key(EventTime::Utc(wall(10, 14, 30)));
    let date = key(EventTime::Date(day(10)));
    let sorts: Vec<i64> = [floating, zoned, utc, date, TaskDueKey::default()]
        .into_iter()
        .map(|k| now.due_sort(k))
        .collect();
    assert_eq!(
        sorts,
        vec![
            Instant::from_utc(wall(10, 13, 30)).unix_seconds(),
            Instant::from_utc(wall(10, 14, 0)).unix_seconds(),
            Instant::from_utc(wall(10, 14, 30)).unix_seconds(),
            Instant::from_utc(wall(10, 22, 59)).unix_seconds() + 59,
            NO_DUE_SORT,
        ]
    );
}

#[test]
fn cle_de_tri_selon_l_ordre() {
    let now = now();
    let mut input = TaskInput::new("u");
    input.priority = TaskPriority::new(2);
    input.due = Some(EventTime::Utc(wall(10, 14, 30)));
    let task = Task::from_stored(input).unwrap();
    let due = TaskDueKey::of(&task, &ZoneTable);
    let at = Instant::from_utc(wall(10, 14, 30)).unix_seconds();
    assert_eq!(
        TaskOrder::Added.key(&task, due, &now),
        TaskSortKey::default()
    );
    assert_eq!(
        TaskOrder::Due.key(&task, due, &now),
        TaskSortKey {
            first: at,
            second: 0
        }
    );
    assert_eq!(
        TaskOrder::Priority.key(&task, due, &now),
        TaskSortKey {
            first: 2,
            second: at
        }
    );
    let none = task.with_priority(None);
    assert_eq!(TaskOrder::Priority.key(&none, due, &now).first, 10);
}

/// Tâches d'essai : (identifiant, échéance, priorité).
fn sample() -> Vec<(StoredTask, TaskDueKey)> {
    let mut tasks = vec![
        stored(1, None),
        stored(2, Some(EventTime::Date(day(12)))),
        stored(3, Some(EventTime::Date(day(9)))),
        stored(4, Some(EventTime::Utc(wall(10, 9, 0)))),
        stored(5, Some(EventTime::Date(day(12)))),
    ];
    let levels = [
        Some(PriorityLevel::Low),
        Some(PriorityLevel::High),
        None,
        Some(PriorityLevel::High),
        Some(PriorityLevel::Normal),
    ];
    for (stored, level) in tasks.iter_mut().zip(levels) {
        stored.task = stored.task.with_priority(level);
    }
    tasks
        .into_iter()
        .map(|stored| {
            let due = TaskDueKey::of(&stored.task, &ZoneTable);
            (stored, due)
        })
        .collect()
}

fn ids(page: &TaskPage) -> Vec<i64> {
    page.tasks.iter().map(|s| s.id.get()).collect()
}

/// Toutes les pages de `view`, de `size` tâches.
fn all_pages(view: &TaskView, size: usize) -> Vec<i64> {
    let mut found = Vec::new();
    let mut after = None;
    loop {
        let page = view.page_of(sample(), after, TaskPageSize::new(size));
        assert!(page.tasks.len() <= size);
        found.extend(ids(&page));
        match page.next {
            Some(next) => after = Some(next),
            None => return found,
        }
    }
}

#[test]
fn pages_filtrees_et_triees() {
    let view = |filter, order| TaskView {
        filter,
        order,
        now: now(),
    };
    for size in [1, 2, 10] {
        assert_eq!(
            all_pages(&view(TaskFilter::Open, TaskOrder::Added), size),
            [1, 2, 3, 4, 5]
        );
        assert_eq!(
            all_pages(&view(TaskFilter::All, TaskOrder::Due), size),
            [3, 4, 2, 5, 1],
            "échéance, puis identifiant, sans échéance à la fin"
        );
        assert_eq!(
            all_pages(&view(TaskFilter::Open, TaskOrder::Priority), size),
            [4, 2, 5, 1, 3],
            "priorité, puis échéance, sans priorité à la fin"
        );
        assert_eq!(
            all_pages(&view(TaskFilter::Overdue, TaskOrder::Due), size),
            [3, 4]
        );
    }
    assert_eq!(
        all_pages(&view(TaskFilter::Today, TaskOrder::Added), 10),
        [4]
    );
}

#[test]
fn page_et_curseur() {
    let view = TaskView {
        filter: TaskFilter::All,
        order: TaskOrder::Due,
        now: now(),
    };
    let page = view.page_of(sample(), None, TaskPageSize::new(2));
    assert_eq!(ids(&page), [3, 4]);
    let next = page.next.unwrap();
    assert_eq!(next.last().get(), 4);
    assert_eq!(
        next.key().first,
        Instant::from_utc(wall(10, 9, 0)).unix_seconds()
    );
    assert_eq!(
        view.page_of(sample(), None, TaskPageSize::new(5)).next,
        None
    );
    assert_eq!(
        TaskPage::from_fetched(vec![], TaskPageSize::new(2)),
        TaskPage::default()
    );
}

#[test]
fn des_notes_courtes_passent_entieres() {
    let mut budget = NotesBudget::page();
    let short = "é".repeat(MAX_NOTES_EXCERPT_CHARS);
    assert_eq!(
        budget.excerpt(&short),
        NotesExcerpt {
            text: short.clone(),
            truncated: false
        }
    );
    assert_eq!(
        budget.excerpt(""),
        NotesExcerpt {
            text: String::new(),
            truncated: false
        }
    );
}

#[test]
fn des_notes_longues_sont_coupees_sur_une_frontiere_de_caractere() {
    let mut budget = NotesBudget::page();
    let long = "a🦀".repeat(MAX_TASK_NOTES_CHARS / 2);
    let excerpt = budget.excerpt(&long);
    assert!(excerpt.truncated);
    assert_eq!(excerpt.text.chars().count(), MAX_NOTES_EXCERPT_CHARS);
    assert!(long.starts_with(&excerpt.text));
}

#[test]
fn le_budget_d_une_page_borne_tous_ses_extraits() {
    let mut budget = NotesBudget::page();
    // 4 octets par caractère : le pire cas d'un extrait.
    let long = "🦀".repeat(MAX_TASK_NOTES_CHARS);
    let mut total = 0;
    let mut empty = 0;
    // Une page maximale : tâches du premier niveau et leurs sous-tâches.
    for _ in 0..MAX_TASK_PAGE * (1 + MAX_SUBTASKS_SHOWN) {
        let excerpt = budget.excerpt(&long);
        assert!(excerpt.truncated);
        assert!(long.starts_with(&excerpt.text));
        total += excerpt.text.len();
        empty += usize::from(excerpt.text.is_empty());
    }
    assert!(total <= MAX_PAGE_NOTES_BYTES, "{total}");
    assert!(total > MAX_PAGE_NOTES_BYTES - 4, "{total}");
    assert!(empty > 0);
    // Budget épuisé : des notes vides le restent, sans être « tronquées ».
    assert_eq!(
        budget.excerpt(""),
        NotesExcerpt {
            text: String::new(),
            truncated: false
        }
    );
}

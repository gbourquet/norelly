use super::*;
use crate::calendar::event::EventTime;
use crate::calendar::event::tests::ZoneTable;
use crate::calendar::time::{Instant, TimeZoneId};
use crate::tasks::page::{TaskFilter, TaskNow, TaskOrder};
use crate::tasks::priority::{NO_PRIORITY_RANK, PriorityLevel};
use crate::tasks::task::TaskInput;

fn id(raw: i64) -> TaskId {
    TaskId::new(raw).unwrap()
}

fn link(raw: i64, parent: Option<&str>, done: bool) -> TaskLink {
    TaskLink {
        id: id(raw),
        uid: format!("u{raw}"),
        parent: parent.map(str::to_owned),
        done,
        rank: NO_PRIORITY_RANK,
        due: TaskDueKey::default(),
    }
}

/// Ce que lit une page : `filter` dans l'ordre `order`, le 10 juin 2025 à
/// midi UTC, à Paris.
fn view(filter: TaskFilter, order: TaskOrder) -> TaskView {
    TaskView {
        filter,
        order,
        now: TaskNow::new(
            Instant::from_unix_seconds(1_749_556_800).unwrap(),
            &TimeZoneId::new("Europe/Paris").unwrap(),
            &ZoneTable,
        )
        .unwrap(),
    }
}

fn ids(raw: &[i64]) -> Vec<TaskId> {
    raw.iter().copied().map(id).collect()
}

/// 1 ← 2 ← 4 (petite-fille), 1 ← 3 (faite), 5 seule, 6 au parent absent.
fn family() -> TaskOutline {
    TaskOutline::new(vec![
        link(1, None, false),
        link(2, Some("u1"), false),
        link(3, Some("u1"), true),
        link(4, Some("u2"), true),
        link(5, None, true),
        link(6, Some("absente"), false),
    ])
}

#[test]
fn un_niveau_affiche_les_plus_profonds_a_plat() {
    let outline = family();
    assert_eq!(outline.parent(id(2)), Some(id(1)));
    assert_eq!(outline.parent(id(4)), Some(id(2)), "lien reçu gardé");
    assert_eq!(outline.root(id(1)), Some(id(1)));
    assert_eq!(outline.root(id(2)), Some(id(1)));
    assert_eq!(outline.root(id(4)), Some(id(1)), "petite-fille à plat");
    assert_eq!(outline.root(id(99)), None);
    assert_eq!(outline.descendants(id(1)), ids(&[2, 3, 4]));
    assert_eq!(outline.descendants(id(2)), ids(&[4]));
    assert_eq!(outline.descendants(id(5)), vec![]);
    assert_eq!(
        outline.progress(id(1)),
        SubtaskProgress { done: 2, total: 3 }
    );
    assert_eq!(outline.progress(id(5)), SubtaskProgress::default());
}

#[test]
fn parent_absent_au_premier_niveau() {
    let outline = family();
    assert_eq!(outline.parent(id(6)), None);
    assert_eq!(outline.root(id(6)), Some(id(6)));
}

#[test]
fn boucle_rompue_a_la_tache_ajoutee_la_premiere() {
    // 3 → 5 → 4 → 3 (chacune parente de la suivante), 6 sous 4.
    let outline = TaskOutline::new(vec![
        link(6, Some("u4"), false),
        link(5, Some("u3"), false),
        link(4, Some("u5"), false),
        link(3, Some("u4"), false),
    ]);
    assert_eq!(outline.parent(id(3)), None, "boucle rompue");
    assert_eq!(outline.parent(id(5)), Some(id(3)));
    assert_eq!(outline.parent(id(4)), Some(id(5)));
    for member in [3, 4, 5, 6] {
        assert_eq!(outline.root(id(member)), Some(id(3)));
    }
    assert_eq!(outline.descendants(id(3)), ids(&[4, 5, 6]));

    // Deux tâches parentes l'une de l'autre, et une boucle sur un UID en
    // double (le premier ajouté fait foi).
    let pair = TaskOutline::new(vec![link(8, Some("u7"), false), link(7, Some("u8"), false)]);
    assert_eq!(pair.root(id(8)), Some(id(7)));
    assert_eq!(pair.descendants(id(7)), ids(&[8]));
}

#[test]
fn longue_chaine_sans_debordement() {
    let links: Vec<TaskLink> = (1..=20_000)
        .map(|raw| {
            let parent = (raw > 1).then(|| format!("u{}", raw - 1));
            link(raw, parent.as_deref(), false)
        })
        .collect();
    let outline = TaskOutline::new(links);
    assert_eq!(outline.root(id(20_000)), Some(id(1)));
    assert_eq!(outline.descendants(id(1)).len(), 19_999);
}

/// Chaîne 1 ← 2 ← … ← `n`, les tâches paires faites.
fn chain(n: i64) -> TaskOutline {
    TaskOutline::new(
        (1..=n)
            .map(|raw| {
                let parent = (raw > 1).then(|| format!("u{}", raw - 1));
                link(raw, parent.as_deref(), raw % 2 == 0)
            })
            .collect(),
    )
}

#[test]
fn groupe_d_une_longue_chaine_borne() {
    let outline = chain(20_000);
    let group = outline.group(id(1));
    assert_eq!(
        group.progress,
        SubtaskProgress {
            done: 10_000,
            total: 19_999
        },
        "avancement sur toutes"
    );
    assert_eq!(group.shown.len(), MAX_SUBTASKS_SHOWN);
    assert_eq!(group.hidden, 19_999 - MAX_SUBTASKS_SHOWN);
    assert_eq!(
        group.shown.first(),
        Some(&ShownSubtask {
            id: id(2),
            below: 19_998
        })
    );
    assert_eq!(
        group.shown.last(),
        Some(&ShownSubtask {
            id: id(201),
            below: 19_799
        })
    );
}

#[test]
fn groupe_d_une_tache_a_tres_nombreuses_sous_taches() {
    let mut links = vec![link(1, None, false)];
    links.extend((2..=10_001).map(|raw| link(raw, Some("u1"), raw <= 101)));
    // 10 001 emporte une petite-fille, au-delà de la borne.
    links.push(link(10_002, Some("u10001"), false));
    let outline = TaskOutline::new(links);
    let group = outline.group(id(1));
    assert_eq!(
        group.progress,
        SubtaskProgress {
            done: 100,
            total: 10_001
        }
    );
    assert_eq!(
        group.shown.iter().map(|sub| sub.id).collect::<Vec<_>>(),
        ids(&(2..=201).collect::<Vec<_>>())
    );
    assert!(group.shown.iter().all(|sub| sub.below == 0));
    assert_eq!(group.hidden, 10_001 - MAX_SUBTASKS_SHOWN);
}

#[test]
fn groupe_complet_sous_la_borne() {
    let outline = family();
    assert_eq!(
        outline.group(id(1)),
        SubtaskGroup {
            progress: SubtaskProgress { done: 2, total: 3 },
            shown: vec![
                ShownSubtask {
                    id: id(2),
                    below: 1
                },
                ShownSubtask {
                    id: id(3),
                    below: 0
                },
                ShownSubtask {
                    id: id(4),
                    below: 0
                },
            ],
            hidden: 0,
        }
    );
    assert_eq!(outline.group(id(5)), SubtaskGroup::default());
}

#[test]
fn page_des_taches_du_premier_niveau() {
    let outline = family();
    let size = TaskPageSize::new(1);
    let first = outline.top_level_page(&view(TaskFilter::Open, TaskOrder::Added), None, size);
    assert_eq!(first.ids, ids(&[1]));
    let next = outline.top_level_page(&view(TaskFilter::Open, TaskOrder::Added), first.next, size);
    assert_eq!(next.ids, ids(&[6]));
    assert_eq!(next.next, None);
    assert_eq!(
        outline.top_level_page(
            &view(TaskFilter::Done, TaskOrder::Added),
            None,
            TaskPageSize::new(10)
        ),
        TopLevelPage {
            ids: ids(&[5]),
            next: None
        }
    );
}

#[test]
fn sous_tache_creee_sous_sa_parente() {
    let parent = Task::from_stored(TaskInput::new("p@norelly")).unwrap();
    let child = new_subtask("c@norelly", TaskDraft::new(" Étape "), &parent, &ZoneTable).unwrap();
    assert_eq!(child.parent(), Some("p@norelly"));
    assert_eq!(child.input().title, "Étape");
    assert!(!child.is_done());
    assert_eq!(
        new_subtask("p@norelly", TaskDraft::new("x"), &parent, &ZoneTable),
        Err(TaskError::OwnParent)
    );
}

#[test]
fn lien_tire_d_une_tache_enregistree() {
    let mut input = TaskInput::new("c");
    input.parent = Some("p".to_owned());
    input.due = Some(EventTime::Date(
        crate::calendar::time::Date::new(2025, 6, 10).unwrap(),
    ));
    let stored = StoredTask {
        id: id(3),
        list: crate::tasks::list::TaskListId::new(1).unwrap(),
        task: Task::from_stored(input).unwrap(),
    };
    assert_eq!(
        TaskLink::of(&stored.clone(), &ZoneTable),
        TaskLink {
            id: id(3),
            uid: "c".to_owned(),
            parent: Some("p".to_owned()),
            done: false,
            rank: NO_PRIORITY_RANK,
            due: TaskDueKey::of(&stored.task, &ZoneTable),
        }
    );
}

#[test]
fn premier_niveau_filtre_et_trie_sous_taches_comprises() {
    let day = |d| {
        let mut input = TaskInput::new("x");
        input.due = Some(EventTime::Date(
            crate::calendar::time::Date::new(2025, 6, d).unwrap(),
        ));
        TaskDueKey::of(&Task::from_stored(input).unwrap(), &ZoneTable)
    };
    let with = |mut l: TaskLink, rank: Option<PriorityLevel>, due| {
        l.rank = crate::tasks::priority::priority_rank(
            rank.map(crate::tasks::priority::TaskPriority::of_level),
        );
        l.due = due;
        l
    };
    // 1 : basse, demain ; 2 : haute, en retard ; 3 (sous-tâche de 2) :
    // aujourd'hui ; 4 : sans priorité, aujourd'hui ; 5 : faite, haute.
    let outline = TaskOutline::new(vec![
        with(link(1, None, false), Some(PriorityLevel::Low), day(11)),
        with(link(2, None, false), Some(PriorityLevel::High), day(9)),
        with(link(3, Some("u2"), false), None, day(10)),
        with(link(4, None, false), None, day(10)),
        with(
            link(5, None, true),
            Some(PriorityLevel::High),
            TaskDueKey::default(),
        ),
    ]);
    let all = |filter, order| {
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let page = outline.top_level_page(&view(filter, order), after, TaskPageSize::new(1));
            found.extend(page.ids);
            match page.next {
                Some(next) => after = Some(next),
                None => return found,
            }
        }
    };
    assert_eq!(all(TaskFilter::Open, TaskOrder::Priority), ids(&[2, 1, 4]));
    assert_eq!(
        all(TaskFilter::All, TaskOrder::Priority),
        ids(&[2, 5, 1, 4])
    );
    assert_eq!(all(TaskFilter::Open, TaskOrder::Due), ids(&[2, 4, 1]));
    assert_eq!(
        all(TaskFilter::Today, TaskOrder::Added),
        ids(&[4]),
        "sous-tâche à part"
    );
    assert_eq!(all(TaskFilter::Overdue, TaskOrder::Added), ids(&[2]));
    assert_eq!(all(TaskFilter::Done, TaskOrder::Added), ids(&[5]));
}

#[test]
fn les_sous_taches_d_une_page_sont_bornees_toutes_ensemble() {
    // 10 tâches du premier niveau, chacune avec MAX_SUBTASKS_SHOWN
    // sous-tâches : plus que ce qu'une page peut montrer.
    let per = i64::try_from(MAX_SUBTASKS_SHOWN).unwrap();
    let mut links = Vec::new();
    let mut tops = Vec::new();
    for top in 0..10 {
        let first = top * (per + 1) + 1;
        tops.push(id(first));
        links.push(link(first, None, false));
        let parent = format!("u{first}");
        links.extend((first + 1..=first + per).map(|raw| link(raw, Some(&parent), raw % 2 == 0)));
    }
    let outline = TaskOutline::new(links);
    let groups = outline.page_groups(&tops);
    assert_eq!(groups.len(), tops.len());
    let shown: usize = groups.iter().map(|group| group.shown.len()).sum();
    assert_eq!(shown, MAX_PAGE_SUBTASKS_SHOWN);
    for (group, top) in groups.iter().zip(&tops) {
        // Rien de perdu : montrées et cachées font toutes les
        // sous-tâches, l'avancement est celui de la tâche seule.
        assert_eq!(group.shown.len() + group.hidden, MAX_SUBTASKS_SHOWN);
        assert_eq!(group.progress, outline.group(*top).progress);
    }
    // Les premières tâches de la page d'abord.
    let full = MAX_PAGE_SUBTASKS_SHOWN / MAX_SUBTASKS_SHOWN;
    assert!(groups[..full].iter().all(|group| group.hidden == 0));
    assert!(groups[full..].iter().all(|group| group.shown.is_empty()));
}

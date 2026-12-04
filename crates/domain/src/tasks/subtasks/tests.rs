use super::*;
use crate::calendar::event::tests::ZoneTable;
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

#[test]
fn page_des_taches_du_premier_niveau() {
    let outline = family();
    let size = TaskPageSize::new(1);
    let first = outline.top_level_page(TaskFilter::Open, None, size);
    assert_eq!(first.ids, ids(&[1]));
    let next = outline.top_level_page(TaskFilter::Open, first.next, size);
    assert_eq!(next.ids, ids(&[6]));
    assert_eq!(next.next, None);
    assert_eq!(
        outline.top_level_page(TaskFilter::Done, None, TaskPageSize::new(10)),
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
    let stored = StoredTask {
        id: id(3),
        list: crate::tasks::list::TaskListId::new(1).unwrap(),
        task: Task::from_stored(input).unwrap(),
    };
    assert_eq!(
        TaskLink::of(&stored),
        TaskLink {
            id: id(3),
            uid: "c".to_owned(),
            parent: Some("p".to_owned()),
            done: false
        }
    );
}

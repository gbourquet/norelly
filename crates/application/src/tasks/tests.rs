#![allow(clippy::unwrap_used)]

use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::repeat::{Repeat, RepeatEnd, RepeatFrequency, SimpleRepeat};
use norelly_domain::calendar::time::{Date, TimeZoneId};
use norelly_domain::tasks::page::{TaskFilter, TaskOrder};
use norelly_domain::tasks::priority::{PriorityLevel, TaskPriority};
use norelly_domain::tasks::subtasks::MAX_SUBTASKS_SHOWN;
use norelly_domain::tasks::task::TaskStatus;
use norelly_test_support::calendar_contracts::{FakeRecurrenceExpander, FakeTimeZones};
use norelly_test_support::tasks_contracts::{InMemoryTaskStore, view};

use super::*;

fn name(raw: &str) -> TaskListName {
    TaskListName::new(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn now() -> Instant {
    Instant::saturating_from_unix_seconds(1_750_000_000)
}

async fn with_default(store: &InMemoryTaskStore) -> StoredTaskList {
    EnsureDefaultTaskList { store }
        .execute(&name("Mes tâches"))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("liste créée"))
}

#[tokio::test]
async fn la_liste_par_defaut_est_creee_une_fois() {
    let store = InMemoryTaskStore::default();
    let created = with_default(&store).await;
    assert!(created.default);
    assert_eq!(created.list.name.as_str(), "Mes tâches");
    assert_eq!(
        EnsureDefaultTaskList { store: &store }
            .execute(&name("Mes tâches"))
            .await,
        Ok(None)
    );
    assert_eq!(store.task_lists().await.map(|l| l.len()), Ok(1));
}

#[tokio::test]
async fn creer_renommer_supprimer_une_liste() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let lists = ManageTaskLists { store: &store };
    let shopping = lists.create(name("Courses")).await.unwrap();
    assert!(!shopping.default);
    assert_eq!(
        lists.create(name("courses")).await,
        Err(TaskFailure::List(TaskListError::NameTaken))
    );
    assert_eq!(
        lists.rename(shopping.id, name("MES TÂCHES")).await,
        Err(TaskFailure::List(TaskListError::NameTaken))
    );
    lists
        .rename(shopping.id, name("Courses du samedi"))
        .await
        .unwrap();
    // La liste par défaut se renomme, mais ne se supprime pas.
    lists.rename(mine.id, name("À faire")).await.unwrap();
    assert_eq!(
        lists.delete(mine.id).await,
        Err(TaskFailure::Store(TaskStoreError::DefaultList))
    );
    let unknown = TaskListId::new(99).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        lists.rename(unknown, name("X")).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownList))
    );
    assert_eq!(
        lists.delete(unknown).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownList))
    );

    EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    }
    .create(shopping.id, "u1", TaskDraft::new("Pain"))
    .await
    .unwrap();
    assert_eq!(lists.delete(shopping.id).await, Ok(1));
    let names: Vec<String> = ReadTasks { query: &store }
        .lists()
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.stored.list.name.as_str().to_owned())
        .collect();
    assert_eq!(names, vec!["À faire".to_owned()]);
}

#[tokio::test]
async fn ajouter_modifier_cocher_decocher_supprimer() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let edit = EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    };
    let read = ReadTasks { query: &store };

    assert_eq!(
        edit.create(mine.id, "u0", TaskDraft::new("  ")).await,
        Err(TaskFailure::Task(TaskError::NoTitle))
    );
    let added = edit
        .create(mine.id, "u1", TaskDraft::new(" Acheter du pain "))
        .await
        .unwrap();
    assert_eq!(added.task.input().title, "Acheter du pain");
    assert_eq!(added.task.input().status, Some(TaskStatus::NeedsAction));

    let mut draft = TaskDraft::new("Acheter du pain complet");
    draft.notes = "Boulangerie du coin".to_owned();
    draft.due = Some(EventTime::Date(
        Date::new(2025, 6, 10).unwrap_or_else(|e| panic!("{e}")),
    ));
    let updated = edit.update(added.id, draft.clone()).await.unwrap();
    assert_eq!(updated.task.input().notes, "Boulangerie du coin");
    assert_eq!(read.task(added.id).await.unwrap(), updated);

    let done = edit.set_done(added.id, true, now()).await.unwrap();
    assert!(done.task.is_done());
    assert_eq!(done.task.input().completed, Some(now()));
    let page = |filter| {
        read.page(
            mine.id,
            view(filter, TaskOrder::Added),
            None,
            TaskPageSize::new(10),
        )
    };
    assert_eq!(page(TaskFilter::Open).await.unwrap().tasks, vec![]);
    assert_eq!(
        page(TaskFilter::Done).await.unwrap().tasks,
        vec![done.clone()]
    );
    // Modifier une tâche faite la laisse faite.
    assert!(edit.update(added.id, draft).await.unwrap().task.is_done());

    let reopened = edit.set_done(added.id, false, now()).await.unwrap();
    assert!(!reopened.task.is_done());
    assert_eq!(page(TaskFilter::Open).await.unwrap().tasks, vec![reopened]);

    assert_eq!(edit.delete(added.id).await, Ok(true));
    assert_eq!(edit.delete(added.id).await, Ok(false));
    assert_eq!(
        edit.set_done(added.id, true, now()).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
    assert_eq!(
        edit.update(added.id, TaskDraft::new("x")).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
    assert_eq!(
        read.task(added.id).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
}

/// Tâche `uid` reçue (fichier, serveur), de parente `parent`.
fn received(uid: &str, parent: &str) -> norelly_domain::tasks::task::Task {
    let mut input = norelly_domain::tasks::task::TaskInput::new(uid);
    input.title = uid.to_owned();
    input.parent = Some(parent.to_owned());
    norelly_domain::tasks::task::Task::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"))
}

fn entry_ids(page: &TaskOutlinePage) -> Vec<(TaskId, Vec<TaskId>)> {
    page.entries
        .iter()
        .map(|entry| {
            (
                entry.stored.id,
                entry.subtasks.iter().map(|sub| sub.stored.id).collect(),
            )
        })
        .collect()
}

#[tokio::test]
async fn sous_taches_ajoutees_et_avancement() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let edit = EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    };
    let read = ReadTasks { query: &store };
    let size = TaskPageSize::new(10);

    let parent = edit
        .create(mine.id, "p", TaskDraft::new("Déménager"))
        .await
        .unwrap();
    let a = edit
        .create_subtask(parent.id, "a", TaskDraft::new(" Cartons "))
        .await
        .unwrap();
    assert_eq!(a.list, mine.id);
    assert_eq!(a.task.parent(), Some("p"));
    assert_eq!(a.task.input().title, "Cartons");
    let b = edit
        .create_subtask(parent.id, "b", TaskDraft::new("Adresse"))
        .await
        .unwrap();
    // Une sous-tâche ajoutée à une sous-tâche rejoint la tâche du premier
    // niveau : un seul niveau affiché.
    let c = edit
        .create_subtask(a.id, "c", TaskDraft::new("Scotch"))
        .await
        .unwrap();
    assert_eq!(c.task.parent(), Some("p"));
    edit.set_done(a.id, true, now()).await.unwrap();

    let page = read
        .outline(
            mine.id,
            view(TaskFilter::Open, TaskOrder::Added),
            None,
            size,
        )
        .await
        .unwrap();
    assert_eq!(entry_ids(&page), vec![(parent.id, vec![a.id, b.id, c.id])]);
    assert_eq!(page.next, None);
    let Some(entry) = page.entries.first() else {
        panic!("une tâche");
    };
    assert_eq!(entry.progress, SubtaskProgress { done: 1, total: 3 });
    assert!(entry.subtasks.iter().all(|sub| sub.below == 0));
    assert_eq!(
        read.outline(
            mine.id,
            view(TaskFilter::Done, TaskOrder::Added),
            None,
            size
        )
        .await
        .unwrap(),
        TaskOutlinePage::default(),
        "sous-tâche faite affichée sous sa tâche, pas à part"
    );

    let unknown = TaskId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        edit.create_subtask(unknown, "x", TaskDraft::new("X")).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
    assert_eq!(
        edit.create_subtask(parent.id, "y", TaskDraft::new(" "))
            .await,
        Err(TaskFailure::Task(TaskError::NoTitle))
    );
}

#[tokio::test]
async fn plan_d_une_longue_chaine_borne() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let edit = EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    };
    let read = ReadTasks { query: &store };
    let parent = edit
        .create(mine.id, "c0", TaskDraft::new("Tête"))
        .await
        .unwrap();
    // Chaîne c0 ← c1 ← … ← c3000 reçue d'un serveur ou d'un fichier.
    let mut first = None;
    for n in 1..=3_000 {
        let stored = store
            .create_task(mine.id, &received(&format!("c{n}"), &format!("c{}", n - 1)))
            .await
            .unwrap();
        first.get_or_insert(stored.id);
    }

    let page = read
        .outline(
            mine.id,
            view(TaskFilter::Open, TaskOrder::Added),
            None,
            TaskPageSize::new(10),
        )
        .await
        .unwrap();
    let Some(entry) = page.entries.first() else {
        panic!("une tâche");
    };
    assert_eq!(entry.stored.id, parent.id);
    assert_eq!(page.entries.len(), 1);
    assert_eq!(
        entry.progress,
        SubtaskProgress {
            done: 0,
            total: 3_000
        }
    );
    assert_eq!(entry.subtasks.len(), MAX_SUBTASKS_SHOWN);
    assert_eq!(entry.hidden, 3_000 - MAX_SUBTASKS_SHOWN);
    let head = entry.subtasks.first().map(|sub| (sub.stored.id, sub.below));
    assert_eq!(head, first.map(|id| (id, 2_999)));
}

#[tokio::test]
async fn cocher_et_supprimer_avec_les_sous_taches() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let edit = EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    };
    let read = ReadTasks { query: &store };
    let size = TaskPageSize::new(10);

    let parent = edit
        .create(mine.id, "p", TaskDraft::new("Déménager"))
        .await
        .unwrap();
    let a = edit
        .create_subtask(parent.id, "a", TaskDraft::new("Cartons"))
        .await
        .unwrap();
    let b = edit
        .create_subtask(parent.id, "b", TaskDraft::new("Adresse"))
        .await
        .unwrap();
    edit.set_done(b.id, true, now()).await.unwrap();
    // Petite-fille reçue d'un serveur, affichée à plat.
    let g = store
        .create_task(mine.id, &received("g", "a"))
        .await
        .unwrap();

    let page = read
        .outline(
            mine.id,
            view(TaskFilter::Open, TaskOrder::Added),
            None,
            size,
        )
        .await
        .unwrap();
    assert_eq!(entry_ids(&page), vec![(parent.id, vec![a.id, b.id, g.id])]);
    let below: Vec<usize> = page
        .entries
        .iter()
        .flat_map(|entry| entry.subtasks.iter().map(|sub| sub.below))
        .collect();
    assert_eq!(below, vec![1, 0, 0], "a emporte g s'il est supprimé");

    // Cocher avec les sous-tâches : les deux encore à faire.
    let complete = CompleteTask {
        store: &store,
        zones: &FakeTimeZones,
        expander: &FakeRecurrenceExpander::default(),
    };
    let utc = TimeZoneId::utc();
    let writes = store.writes();
    let checked = complete
        .with_subtasks(parent.id, now(), "inutile@t", &utc)
        .await
        .unwrap();
    assert_eq!(store.writes(), writes + 1, "d'un seul tenant");
    assert_eq!(checked.subtasks, 2);
    assert_eq!(checked.done, None);
    assert_eq!(checked.task, read.task(parent.id).await.unwrap());
    for id in [parent.id, a.id, b.id, g.id] {
        assert!(read.task(id).await.unwrap().task.is_done());
    }
    let done = read
        .outline(
            mine.id,
            view(TaskFilter::Done, TaskOrder::Added),
            None,
            size,
        )
        .await
        .unwrap();
    assert_eq!(
        done.entries.first().map(|entry| entry.progress),
        Some(SubtaskProgress { done: 3, total: 3 })
    );

    // Supprimer une tâche supprime ses sous-tâches, à tous les niveaux.
    assert_eq!(edit.delete(a.id).await, Ok(true));
    assert!(read.task(g.id).await.is_err());
    assert_eq!(edit.delete(parent.id).await, Ok(true));
    assert!(read.task(b.id).await.is_err());
    assert_eq!(edit.delete(parent.id).await, Ok(false));
    assert_eq!(
        complete
            .with_subtasks(parent.id, now(), "inutile@t", &utc)
            .await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
}

#[tokio::test]
async fn tache_repetee_cochee_remet_ses_sous_taches_a_faire() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let zones = FakeTimeZones;
    let expander = FakeRecurrenceExpander::default();
    let edit = EditTasks {
        store: &store,
        zones: &zones,
    };
    let complete = CompleteTask {
        store: &store,
        zones: &zones,
        expander: &expander,
    };
    let read = ReadTasks { query: &store };
    let utc = TimeZoneId::utc();
    let outline = |filter| {
        read.outline(
            mine.id,
            view(filter, TaskOrder::Added),
            None,
            TaskPageSize::new(10),
        )
    };

    // Chaque jour : « Ménage », avec sa liste de contrôle.
    let mut draft = TaskDraft::new("Ménage");
    draft.due = Some(june(10));
    draft.repeat = Repeat::Simple(SimpleRepeat::new(RepeatFrequency::Daily));
    let chore = edit.create(mine.id, "menage@t", draft).await.unwrap();
    let dust = edit
        .create_subtask(chore.id, "poussiere@t", TaskDraft::new("Poussière"))
        .await
        .unwrap();
    let floor = edit
        .create_subtask(chore.id, "sol@t", TaskDraft::new("Sol"))
        .await
        .unwrap();
    // Une sous-tâche cochée seule le reste jusqu'à l'avance.
    edit.set_done(dust.id, true, now()).await.unwrap();
    assert!(read.task(dust.id).await.unwrap().task.is_done());

    // Cocher la tâche, avec ou sans les sous-tâches : elle avance, et ses
    // sous-tâches sont remises à faire.
    let checked = complete
        .with_subtasks(chore.id, now(), "fait-1@t", &utc)
        .await
        .unwrap();
    assert_eq!(checked.subtasks, 1, "la seule cochée");
    assert_eq!(checked.task.task.input().due, Some(june(11)));
    assert!(!checked.task.task.is_done());
    for id in [dust.id, floor.id] {
        let sub = read.task(id).await.unwrap().task;
        assert!(!sub.is_done(), "remise à faire");
        assert_eq!(sub.parent(), Some("menage@t"), "toujours rattachée");
    }
    let open = outline(TaskFilter::Open).await.unwrap();
    assert_eq!(entry_ids(&open), vec![(chore.id, vec![dust.id, floor.id])]);
    assert_eq!(
        open.entries.first().map(|entry| entry.progress),
        Some(SubtaskProgress { done: 0, total: 2 })
    );
    // L'occurrence faite, parmi les terminées, sans sous-tâches.
    let done = checked.done.unwrap();
    assert_eq!(done.task.uid(), "fait-1@t");
    assert_eq!(
        entry_ids(&outline(TaskFilter::Done).await.unwrap()),
        vec![(done.id, vec![])]
    );

    // Par la case de la tâche : même chose.
    edit.set_done(floor.id, true, now()).await.unwrap();
    let checked = complete
        .execute(chore.id, now(), "fait-2@t", &utc)
        .await
        .unwrap();
    assert_eq!(checked.subtasks, 1);
    assert_eq!(checked.task.task.input().due, Some(june(12)));
    assert!(!read.task(floor.id).await.unwrap().task.is_done());
}

#[tokio::test]
async fn boucle_et_parente_absente_recues_affichees_au_premier_niveau() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let read = ReadTasks { query: &store };
    let x = store
        .create_task(mine.id, &received("x", "y"))
        .await
        .unwrap();
    let y = store
        .create_task(mine.id, &received("y", "x"))
        .await
        .unwrap();
    let o = store
        .create_task(mine.id, &received("o", "absente"))
        .await
        .unwrap();
    let page = read
        .outline(
            mine.id,
            view(TaskFilter::Open, TaskOrder::Added),
            None,
            TaskPageSize::new(1),
        )
        .await
        .unwrap();
    assert_eq!(entry_ids(&page), vec![(x.id, vec![y.id])]);
    let rest = read
        .outline(
            mine.id,
            view(TaskFilter::Open, TaskOrder::Added),
            page.next,
            TaskPageSize::new(1),
        )
        .await
        .unwrap();
    assert_eq!(entry_ids(&rest), vec![(o.id, vec![])]);
    assert_eq!(rest.next, None);
}

#[tokio::test]
async fn regler_la_priorite_et_marquer_en_cours() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let edit = EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    };
    let read = ReadTasks { query: &store };
    let added = edit
        .create(mine.id, "u1", TaskDraft::new("Ranger"))
        .await
        .unwrap();

    let high = edit
        .set_priority(added.id, Some(PriorityLevel::High))
        .await
        .unwrap();
    assert_eq!(high.task.input().priority, TaskPriority::new(1));
    assert_eq!(read.task(added.id).await.unwrap(), high);

    let started = edit.set_in_process(added.id, true).await.unwrap();
    assert!(started.task.is_in_process());
    assert_eq!(started.task.input().priority, TaskPriority::new(1));
    assert_eq!(read.task(added.id).await.unwrap(), started);
    let stopped = edit.set_in_process(added.id, false).await.unwrap();
    assert_eq!(stopped.task.input().status, Some(TaskStatus::NeedsAction));

    assert_eq!(
        edit.set_priority(added.id, None)
            .await
            .unwrap()
            .task
            .input()
            .priority,
        None
    );
    assert!(edit.delete(added.id).await.unwrap());
    assert_eq!(
        edit.set_priority(added.id, None).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
    assert_eq!(
        edit.set_in_process(added.id, true).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
}

fn june(day: u8) -> EventTime {
    EventTime::Date(Date::new(2025, 6, day).unwrap_or_else(|e| panic!("{e}")))
}

#[tokio::test]
async fn cocher_une_tache_repetee_l_avance_et_garde_l_occurrence_faite() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let zones = FakeTimeZones;
    let expander = FakeRecurrenceExpander::default();
    let edit = EditTasks {
        store: &store,
        zones: &zones,
    };
    let complete = CompleteTask {
        store: &store,
        zones: &zones,
        expander: &expander,
    };
    let read = ReadTasks { query: &store };
    let page = |filter| {
        read.page(
            mine.id,
            view(filter, TaskOrder::Added),
            None,
            TaskPageSize::new(10),
        )
    };
    let utc = TimeZoneId::utc();

    // Chaque jour, deux fois en tout.
    let mut draft = TaskDraft::new("Arroser");
    draft.due = Some(june(10));
    draft.repeat = Repeat::Simple(SimpleRepeat {
        end: RepeatEnd::After(2),
        ..SimpleRepeat::new(RepeatFrequency::Daily)
    });
    let added = edit.create(mine.id, "arroser@t", draft).await.unwrap();

    let checked = complete
        .execute(added.id, now(), "fait-1@t", &utc)
        .await
        .unwrap();
    let advanced = read.task(added.id).await.unwrap();
    assert_eq!(checked.task, advanced);
    assert_eq!(advanced.task.uid(), "arroser@t");
    assert_eq!(advanced.task.input().due, Some(june(11)));
    assert!(!advanced.task.is_done());
    let done = checked.done.unwrap();
    assert_eq!(done.task.uid(), "fait-1@t");
    assert_eq!(done.task.input().due, Some(june(10)));
    assert_eq!(done.task.input().completed, Some(now()));
    assert_eq!(page(TaskFilter::Open).await.unwrap().tasks, vec![advanced]);
    assert_eq!(page(TaskFilter::Done).await.unwrap().tasks, vec![done]);

    // La dernière fois : la tâche elle-même est faite, sans suivante.
    let last = complete
        .execute(added.id, now(), "fait-2@t", &utc)
        .await
        .unwrap();
    assert_eq!(last.done, None);
    assert!(last.task.task.is_done());
    assert_eq!(last.task, read.task(added.id).await.unwrap());
    assert_eq!(page(TaskFilter::Open).await.unwrap().tasks, vec![]);

    // Une tâche simple : cochée, comme set_done.
    let plain = edit
        .create(mine.id, "simple@t", TaskDraft::new("Simple"))
        .await
        .unwrap();
    let checked = complete
        .execute(plain.id, now(), "inutile@t", &utc)
        .await
        .unwrap();
    assert_eq!(checked.done, None);
    assert_eq!(checked.task.task, plain.task.completed_at(now()));
    assert_eq!(
        complete
            .execute(TaskId::new(9_999).unwrap(), now(), "x@t", &utc)
            .await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
}

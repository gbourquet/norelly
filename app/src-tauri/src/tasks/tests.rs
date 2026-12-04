use super::*;
use crate::ipc::{ErrorCodeDto, FieldDto};
use crate::test_app::{TestApp, test_app};

const ZONE: &str = "Europe/Paris";

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

fn ok<T>(r: Result<T, IpcError>) -> T {
    r.unwrap_or_else(|e| panic!("{e:?}"))
}

fn draft(title: &str) -> TaskDraftDto {
    TaskDraftDto {
        title: title.into(),
        notes: String::new(),
        due: None,
    }
}

fn day(year: i32, month: u8, day: u8) -> CivilDateDto {
    CivilDateDto { year, month, day }
}

/// « Mes tâches » créée ; son identifiant.
async fn default_list(t: &TestApp) -> u32 {
    assert!(ok(
        ensure_default_task_list(t.state(), "Mes tâches".into()).await
    ));
    assert!(!ok(ensure_default_task_list(
        t.state(),
        "Mes tâches".into()
    )
    .await));
    let lists = ok(list_task_lists(t.state()).await);
    assert_eq!(lists.len(), 1);
    assert!(lists[0].default);
    assert_eq!(lists[0].name, "Mes tâches");
    lists[0].id
}

async fn page(t: &TestApp, list: u32, done: bool) -> Vec<TaskDto> {
    ok(list_tasks(t.state(), list, done, None, 50, ZONE.into()).await).tasks
}

#[tokio::test]
async fn ajouter_cocher_decocher_supprimer_une_tache() {
    let t = test_app().await;
    let list = default_list(&t).await;
    let task = ok(create_task(t.state(), list, draft(" Pain "), ZONE.into()).await);
    assert_eq!(task.title, "Pain");
    assert!(!task.done);
    assert_eq!(page(&t, list, false).await, vec![task.clone()]);

    let done = ok(set_task_done(t.state(), task.id, true, ZONE.into()).await);
    assert!(done.done);
    assert_eq!(page(&t, list, false).await, vec![]);
    assert_eq!(page(&t, list, true).await, vec![done]);
    let lists = ok(list_task_lists(t.state()).await);
    assert_eq!((lists[0].open, lists[0].done), (0, 1));

    let reopened = ok(set_task_done(t.state(), task.id, false, ZONE.into()).await);
    assert!(!reopened.done);
    assert_eq!(page(&t, list, false).await, vec![reopened]);

    assert!(ok(delete_task(t.state(), task.id).await));
    assert!(!ok(delete_task(t.state(), task.id).await));
    assert_eq!(
        code(get_task(t.state(), task.id, ZONE.into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Task))
    );
}

#[tokio::test]
async fn notes_et_echeance_avec_ou_sans_heure() {
    let t = test_app().await;
    let list = default_list(&t).await;
    let task = ok(create_task(t.state(), list, draft("Rapport"), ZONE.into()).await);
    let at = TaskDueDto::At {
        at: CivilDateTimeDto {
            date: day(2025, 6, 3),
            hour: 18,
            minute: 30,
        },
    };
    let edited = ok(update_task(
        t.state(),
        task.id,
        TaskDraftDto {
            title: "Rapport annuel".into(),
            notes: "Ligne 1\r\nLigne 2".into(),
            due: Some(at),
        },
        ZONE.into(),
    )
    .await);
    assert_eq!(edited.title, "Rapport annuel");
    assert_eq!(edited.notes, "Ligne 1\nLigne 2");
    assert_eq!(edited.due, Some(at));
    assert_eq!(ok(get_task(t.state(), task.id, ZONE.into()).await), edited);

    let whole_day = TaskDueDto::Day {
        date: day(2025, 6, 4),
    };
    let mut input = draft("Rapport annuel");
    input.due = Some(whole_day);
    let edited = ok(update_task(t.state(), task.id, input, ZONE.into()).await);
    assert_eq!(edited.due, Some(whole_day));
    assert_eq!(edited.notes, "");
}

#[tokio::test]
async fn saisies_refusees_en_codes() {
    let t = test_app().await;
    let list = default_list(&t).await;
    assert_eq!(
        code(create_task(t.state(), list, draft("  "), ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskTitle))
    );
    let mut bad_due = draft("x");
    bad_due.due = Some(TaskDueDto::Day {
        date: day(2025, 2, 30),
    });
    assert_eq!(
        code(create_task(t.state(), list, bad_due, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskDue))
    );
    let mut notes = draft("x");
    notes.notes = "\u{0}".into();
    assert_eq!(
        code(create_task(t.state(), list, notes, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskNotes))
    );
    assert_eq!(
        code(create_task(t.state(), 0, draft("x"), ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskList))
    );
    assert_eq!(
        code(create_task(t.state(), 99, draft("x"), ZONE.into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::TaskList))
    );
    assert_eq!(
        code(create_task(t.state(), list, draft("x"), "Pas/UnFuseau".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    assert_eq!(
        code(set_task_done(t.state(), 0, true, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Task))
    );
    assert_eq!(
        code(list_tasks(t.state(), list, false, Some(0), 10, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Cursor))
    );
}

#[tokio::test]
async fn pages_de_taches() {
    let t = test_app().await;
    let list = default_list(&t).await;
    for i in 0..3 {
        ok(create_task(t.state(), list, draft(&format!("T{i}")), ZONE.into()).await);
    }
    let first = ok(list_tasks(t.state(), list, false, None, 2, ZONE.into()).await);
    assert_eq!(first.tasks.len(), 2);
    let next = first.next.unwrap_or_else(|| panic!("suite attendue"));
    let second = ok(list_tasks(t.state(), list, false, Some(next), 2, ZONE.into()).await);
    assert_eq!(
        second
            .tasks
            .iter()
            .map(|t| t.title.as_str())
            .collect::<Vec<_>>(),
        vec!["T2"]
    );
    assert_eq!(second.next, None);
}

#[tokio::test]
async fn creer_renommer_supprimer_une_liste() {
    let t = test_app().await;
    let mine = default_list(&t).await;
    let shopping = ok(create_task_list(t.state(), " Courses ".into()).await);
    assert_eq!(shopping.name, "Courses");
    assert!(!shopping.default);
    assert_eq!(
        code(create_task_list(t.state(), "courses".into()).await),
        (ErrorCodeDto::TaskListExists, Some(FieldDto::TaskListName))
    );
    assert_eq!(
        code(create_task_list(t.state(), "  ".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskListName))
    );
    ok(rename_task_list(t.state(), shopping.id, "Courses du samedi".into()).await);
    assert_eq!(
        code(rename_task_list(t.state(), shopping.id, "MES TÂCHES".into()).await),
        (ErrorCodeDto::TaskListExists, Some(FieldDto::TaskListName))
    );
    assert_eq!(
        code(delete_task_list(t.state(), mine).await),
        (ErrorCodeDto::TaskListDefault, Some(FieldDto::TaskList))
    );
    ok(create_task(t.state(), shopping.id, draft("Pain"), ZONE.into()).await);
    assert_eq!(ok(delete_task_list(t.state(), shopping.id).await), 1);
    assert_eq!(
        code(delete_task_list(t.state(), shopping.id).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::TaskList))
    );
    let names: Vec<String> = ok(list_task_lists(t.state()).await)
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(names, vec!["Mes tâches".to_owned()]);
}

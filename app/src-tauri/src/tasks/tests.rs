use super::*;
use crate::ipc::{
    ErrorCodeDto, FieldDto, RepeatDto, RepeatEndDto, RepeatFrequencyDto, RepeatInputDto,
    SimpleRepeatDto, TaskFilterDto, TaskOrderDto, TaskPriorityDto,
};
use crate::test_app::{TestApp, test_app};
use norelly_domain::tasks::page::{MAX_NOTES_EXCERPT_CHARS, MAX_PAGE_NOTES_BYTES, MAX_TASK_PAGE};
use norelly_domain::tasks::subtasks::{MAX_PAGE_SUBTASKS_SHOWN, MAX_SUBTASKS_SHOWN};
use norelly_domain::tasks::task::{MAX_TASK_NOTES_CHARS, MAX_TASK_TITLE_CHARS};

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
        mail: None,
        reminders: None,
        repeat: RepeatInputDto::Keep,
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
            mail: None,
            reminders: None,
            repeat: RepeatInputDto::Keep,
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
async fn rappels_saisis_gardes_ou_retires() {
    use crate::ipc::ReminderDto;
    let t = test_app().await;
    let list = default_list(&t).await;
    let mut input = draft("Rapport");
    input.due = Some(TaskDueDto::Day {
        date: day(2025, 6, 4),
    });
    // Un décalage saisi se rapporte à l'échéance.
    input.reminders = Some(vec![ReminderDto::Relative {
        seconds: -900,
        from_end: false,
    }]);
    let task = ok(create_task(t.state(), list, input.clone(), ZONE.into()).await);
    let on_due = vec![ReminderDto::Relative {
        seconds: -900,
        from_end: true,
    }];
    assert_eq!(task.reminders, on_due);

    // Saisie sans rappels : ceux de la tâche restent.
    input.title = "Rapport final".into();
    input.reminders = None;
    let kept = ok(update_task(t.state(), task.id, input.clone(), ZONE.into()).await);
    assert_eq!(kept.reminders, on_due);

    input.reminders = Some(Vec::new());
    let removed = ok(update_task(t.state(), task.id, input.clone(), ZONE.into()).await);
    assert_eq!(removed.reminders, vec![]);

    input.reminders = Some(vec![
        ReminderDto::Relative {
            seconds: -60,
            from_end: true,
        };
        200
    ]);
    assert_eq!(
        code(update_task(t.state(), task.id, input, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskReminders))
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

/// Listes marquées modifiées ici (à synchroniser peu après si reliées).
fn changed(t: &TestApp) -> Vec<u32> {
    let mut lists: Vec<u32> = t
        .state()
        .online
        .control
        .local_task_changes()
        .into_keys()
        .map(|id| u32::try_from(id.get()).unwrap_or(u32::MAX))
        .collect();
    lists.sort_unstable();
    lists
}

/// Tâche écrite sans passer par une commande (la liste n'est pas marquée).
async fn seeded(t: &TestApp, list: u32, title: &str) -> u32 {
    let stored = ok(EditTasks {
        store: &t.state().tasks.store,
        zones: &t.state().calendar.zones,
    }
    .create(
        ok(list_id(list)),
        &format!("{title}@test"),
        TaskDraft::new(title),
    )
    .await
    .map_err(failure));
    ok(id32(stored.id.get()))
}

async fn new_list(t: &TestApp, name: &str) -> u32 {
    ok(create_task_list(t.state(), name.into()).await).id
}

#[tokio::test]
async fn chaque_ecriture_marque_sa_liste_a_synchroniser() {
    let t = test_app().await;
    let (a, b, c, d, e) = (
        new_list(&t, "A").await,
        new_list(&t, "B").await,
        new_list(&t, "C").await,
        new_list(&t, "D").await,
        new_list(&t, "E").await,
    );
    let in_b = seeded(&t, b, "b").await;
    let in_c = seeded(&t, c, "c").await;
    let in_d = seeded(&t, d, "d").await;
    // Une liste créée ici n'est reliée à rien : rien à marquer.
    assert_eq!(changed(&t), Vec::<u32>::new());

    ok(create_task(t.state(), a, draft("a"), ZONE.into()).await);
    assert_eq!(changed(&t), vec![a]);
    ok(update_task(t.state(), in_b, draft("b2"), ZONE.into()).await);
    assert_eq!(changed(&t), vec![a, b]);
    ok(set_task_done(t.state(), in_c, true, ZONE.into()).await);
    assert_eq!(changed(&t), vec![a, b, c]);
    assert!(ok(delete_task(t.state(), in_d).await));
    assert_eq!(changed(&t), vec![a, b, c, d]);
    ok(rename_task_list(t.state(), e, "E2".into()).await);
    assert_eq!(changed(&t), vec![a, b, c, d, e]);

    // Un refus n'écrit rien : rien de plus à marquer.
    let f = new_list(&t, "F").await;
    assert!(
        update_task(t.state(), in_b, draft(" "), ZONE.into())
            .await
            .is_err()
    );
    assert!(!ok(delete_task(t.state(), in_d).await));
    assert!(!changed(&t).contains(&f));
    assert_eq!(changed(&t).len(), 5);
}

/// Liste reliée à une liste du serveur (`writable` : droit d'écriture),
/// pour un nouveau compte relié ; son compte et ses liens.
async fn linked_list(
    t: &TestApp,
    writable: bool,
) -> (
    norelly_domain::account::AccountId,
    Vec<norelly_domain::calendar::remote::tasks::RemoteTaskListLink>,
) {
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::remote::tasks::PlannedTaskListLink;
    use norelly_domain::calendar::remote::{DavUrl, RemoteCalendar};
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{
        AccountRepository, CalendarStore, CalendarSyncStore, TaskSyncStore,
    };
    use norelly_domain::tasks::list::TaskList;

    let account = t
        .state()
        .accounts
        .insert(&norelly_test_support::contracts::sample_account(
            "courses@example.com",
            false,
        ))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    t.state()
        .calendar
        .store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(1, 2, 3),
                visible: true,
                owner: CalendarOwner::Account(account.id()),
            },
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    t.state()
        .calendar
        .store
        .link(
            account.id(),
            &norelly_test_support::calendar_sync_contracts::sample_settings("courses@example.com"),
            &[],
        )
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let store = &t.state().tasks.store;
    let links = store
        .link_task_lists(
            account.id(),
            &[PlannedTaskListLink {
                remote: RemoteCalendar {
                    url: DavUrl::parse("https://dav.example.com/cal/courses/")
                        .unwrap_or_else(|e| panic!("{e}")),
                    name: "Courses".into(),
                    color: None,
                    events: false,
                    tasks: true,
                    writable,
                    supports_sync: true,
                },
                list: TaskList {
                    name: TaskListName::new("Courses").unwrap_or_else(|e| panic!("{e}")),
                },
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    (account.id(), links)
}

#[tokio::test]
async fn supprimer_une_liste_reliee_oublie_son_lien() {
    use norelly_domain::ports::TaskSyncStore;

    let t = test_app().await;
    let (account, links) = linked_list(&t, true).await;
    let store = &t.state().tasks.store;
    assert_eq!(links.len(), 1);
    let list = ok(id32(links[0].list.get()));

    let linked = store
        .remote_task_lists(account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(linked, links);

    assert_eq!(ok(delete_task_list(t.state(), list).await), 0);
    let left = store
        .remote_task_lists(account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(left, vec![]);
}

#[tokio::test]
async fn une_liste_en_lecture_seule_refuse_les_modifications() {
    let t = test_app().await;
    let (_, links) = linked_list(&t, false).await;
    let list = ok(id32(links[0].list.get()));
    let local = new_list(&t, "Maison").await;
    let lists = ok(list_task_lists(t.state()).await);
    assert!(lists.iter().any(|l| l.id == list && l.read_only));
    assert!(lists.iter().any(|l| l.id == local && !l.read_only));
    assert_eq!(
        code(create_task(t.state(), list, draft("Pain"), ZONE.into()).await),
        (ErrorCodeDto::TaskListReadOnly, Some(FieldDto::TaskList))
    );
    // La liste elle-même reste à soi : renommée ici.
    ok(rename_task_list(t.state(), list, "Lecture".into()).await);
}

#[tokio::test]
async fn tache_repetee_sans_echeance_refusee_sur_l_echeance() {
    use norelly_domain::calendar::repeat::{Repeat, RepeatEnd, RepeatFrequency, SimpleRepeat};

    let t = test_app().await;
    let list = default_list(&t).await;
    // Tâche répétée reçue d'ailleurs : la fenêtre garde sa répétition.
    let stored = EditTasks {
        store: &t.state().tasks.store,
        zones: &t.state().calendar.zones,
    }
    .create(
        ok(list_id(list)),
        "poubelles@test",
        TaskDraft {
            due: Some(EventTime::Date(
                Date::new(2025, 6, 10).unwrap_or_else(|e| panic!("{e:?}")),
            )),
            repeat: Repeat::Simple(SimpleRepeat {
                frequency: RepeatFrequency::Daily,
                interval: 1,
                weekdays: Vec::new(),
                end: RepeatEnd::Never,
            }),
            ..TaskDraft::new("Poubelles")
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let id = ok(id32(stored.id.get()));
    assert_eq!(
        code(update_task(t.state(), id, draft("Poubelles"), ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskDue))
    );
}

#[tokio::test]
async fn une_tache_creee_depuis_un_mail_garde_son_lien() {
    use crate::calendar::from_mail::tests::link;
    let t = test_app().await;
    let list = default_list(&t).await;
    let mut from_mail = draft("Relire");
    from_mail.mail = Some(link(&t, "<m1@example.com>"));
    let task = ok(create_task(t.state(), list, from_mail, ZONE.into()).await);
    assert_eq!(task.mail, Some(link(&t, "m1@example.com")));
    assert_eq!(
        ok(get_task(t.state(), task.id, ZONE.into()).await).mail,
        Some(link(&t, "m1@example.com"))
    );
    // Modifiée, elle garde son lien.
    let edited = ok(update_task(t.state(), task.id, draft("Relire vite"), ZONE.into()).await);
    assert_eq!(edited.mail, Some(link(&t, "m1@example.com")));
    // Sans mail : pas de lien.
    let plain = ok(create_task(t.state(), list, draft("Pain"), ZONE.into()).await);
    assert_eq!(plain.mail, None);

    // Lien revalidé par le domaine.
    let mut bad = draft("Relire");
    bad.mail = Some(link(&t, "a b"));
    assert_eq!(
        code(create_task(t.state(), list, bad, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    let mut no_account = draft("Relire");
    no_account.mail = Some(link(&t, "m1@example.com"));
    if let Some(mail) = no_account.mail.as_mut() {
        mail.account = 0;
    }
    assert_eq!(
        code(create_task(t.state(), list, no_account, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
}

#[tokio::test]
async fn sous_taches_au_dela_de_la_borne_comptees() {
    let t = test_app().await;
    let list = default_list(&t).await;
    let parent = ok(create_task(t.state(), list, draft("Déménager"), ZONE.into()).await);
    let shown = u32::try_from(MAX_SUBTASKS_SHOWN).unwrap_or(u32::MAX);
    for n in 0..shown + 3 {
        ok(create_subtask(
            t.state(),
            parent.id,
            draft(&format!("Étape {n}")),
            ZONE.into(),
        )
        .await);
    }
    let open = ok(list_tasks(t.state(), list, false, None, 50, ZONE.into()).await);
    let Some(group) = open.subtasks.first() else {
        panic!("un groupe");
    };
    assert_eq!((group.done, group.total), (0, shown + 3), "sur toutes");
    assert_eq!(group.items.len(), MAX_SUBTASKS_SHOWN);
    assert_eq!(group.hidden, 3);
}

#[tokio::test]
async fn sous_taches_ajoutees_cochees_et_supprimees() {
    let t = test_app().await;
    let list = default_list(&t).await;
    let parent = ok(create_task(t.state(), list, draft("Déménager"), ZONE.into()).await);
    let a = ok(create_subtask(t.state(), parent.id, draft(" Cartons "), ZONE.into()).await);
    assert_eq!((a.list, a.title.as_str()), (list, "Cartons"));
    let b = ok(create_subtask(t.state(), parent.id, draft("Adresse"), ZONE.into()).await);
    let b = ok(set_task_done(t.state(), b.id, true, ZONE.into()).await);

    let open = ok(list_tasks(t.state(), list, false, None, 50, ZONE.into()).await);
    assert_eq!(
        open.tasks,
        vec![parent.clone()],
        "sous-tâches sous leur tâche"
    );
    assert_eq!(
        open.subtasks,
        vec![SubtaskGroupDto {
            parent: parent.id,
            done: 1,
            total: 2,
            items: vec![
                SubtaskDto {
                    task: a.clone(),
                    below: 0
                },
                SubtaskDto { task: b, below: 0 },
            ],
            hidden: 0,
        }]
    );

    assert_eq!(
        ok(complete_task_with_subtasks(t.state(), parent.id, ZONE.into()).await),
        1
    );
    assert_eq!(page(&t, list, false).await, vec![]);
    assert!(ok(get_task(t.state(), a.id, ZONE.into()).await).done);
    let done = ok(list_tasks(t.state(), list, true, None, 50, ZONE.into()).await);
    assert_eq!(done.tasks.len(), 1);
    assert_eq!(
        done.subtasks.first().map(|group| (group.done, group.total)),
        Some((2, 2))
    );

    assert!(ok(delete_task(t.state(), parent.id).await));
    assert_eq!(
        code(get_task(t.state(), a.id, ZONE.into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Task))
    );
    assert_eq!(
        code(create_subtask(t.state(), parent.id, draft("X"), ZONE.into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Task))
    );
    assert_eq!(
        code(create_subtask(t.state(), 0, draft("X"), ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Task))
    );
    assert_eq!(
        code(complete_task_with_subtasks(t.state(), parent.id, ZONE.into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Task))
    );
}

#[tokio::test]
async fn sous_taches_marquent_leur_liste_a_synchroniser() {
    let t = test_app().await;
    let (g, h) = (new_list(&t, "G").await, new_list(&t, "H").await);
    let in_g = seeded(&t, g, "g").await;
    let in_h = seeded(&t, h, "h").await;
    assert_eq!(changed(&t), Vec::<u32>::new());
    ok(create_subtask(t.state(), in_g, draft("g1"), ZONE.into()).await);
    assert_eq!(changed(&t), vec![g]);
    ok(complete_task_with_subtasks(t.state(), in_h, ZONE.into()).await);
    assert_eq!(changed(&t), vec![g, h]);
}

#[tokio::test]
async fn tache_repetee_avec_sous_taches_avance_et_les_remet_a_faire() {
    let t = test_app().await;
    let list = new_list(&t, "Maison").await;
    let mut input = draft("Ménage");
    input.due = Some(TaskDueDto::Day {
        date: day(2025, 6, 10),
    });
    input.repeat = daily(RepeatEndDto::Never);
    let chore = ok(create_task(t.state(), list, input, ZONE.into()).await);
    let dust = ok(create_subtask(t.state(), chore.id, draft("Poussière"), ZONE.into()).await);
    let floor = ok(create_subtask(t.state(), chore.id, draft("Sol"), ZONE.into()).await);
    ok(set_task_done(t.state(), dust.id, true, ZONE.into()).await);

    // « Cocher aussi les sous-tâches » : la tâche avance quand même, et ses
    // sous-tâches sont remises à faire ; sa liste est à synchroniser.
    assert_eq!(
        ok(complete_task_with_subtasks(t.state(), chore.id, ZONE.into()).await),
        1
    );
    assert_eq!(changed(&t), vec![list]);
    let advanced = ok(get_task(t.state(), chore.id, ZONE.into()).await);
    assert!(!advanced.done);
    assert_eq!(
        advanced.due,
        Some(TaskDueDto::Day {
            date: day(2025, 6, 11)
        })
    );
    for id in [dust.id, floor.id] {
        assert!(!ok(get_task(t.state(), id, ZONE.into()).await).done);
    }
    let done = ok(list_tasks(t.state(), list, true, None, 50, ZONE.into()).await);
    assert_eq!(done.tasks.len(), 1, "l'occurrence faite");
    assert_eq!(done.subtasks, vec![], "sans sous-tâches");

    // Par la case de la tâche : même chose.
    ok(set_task_done(t.state(), floor.id, true, ZONE.into()).await);
    let advanced = ok(set_task_done(t.state(), chore.id, true, ZONE.into()).await);
    assert!(!advanced.done);
    assert!(!ok(get_task(t.state(), floor.id, ZONE.into()).await).done);
}

/// Titres d'une vue lue page par page (`limit` tâches par page).
async fn view_titles(
    t: &TestApp,
    list: u32,
    filter: TaskFilterDto,
    order: TaskOrderDto,
    limit: u32,
) -> Vec<String> {
    let mut titles = Vec::new();
    let mut after = None;
    loop {
        let page = ok(view_tasks(t.state(), list, filter, order, after, limit, ZONE.into()).await);
        titles.extend(page.tasks.into_iter().map(|task| task.title));
        match page.next {
            Some(next) => after = Some(next),
            None => return titles,
        }
    }
}

fn daily(end: RepeatEndDto) -> RepeatInputDto {
    RepeatInputDto::Simple {
        repeat: SimpleRepeatDto {
            frequency: RepeatFrequencyDto::Daily,
            interval: 1,
            weekdays: Vec::new(),
            end,
        },
    }
}

fn shown(input: RepeatInputDto) -> RepeatDto {
    match input {
        RepeatInputDto::Simple { repeat } => RepeatDto::Simple { repeat },
        other => panic!("répétition simple attendue : {other:?}"),
    }
}

#[tokio::test]
async fn priorite_et_en_cours_reglables() {
    let t = test_app().await;
    let list = default_list(&t).await;
    let task = ok(create_task(t.state(), list, draft("Rapport"), ZONE.into()).await);
    assert_eq!((task.priority, task.in_process), (None, false));

    let high =
        ok(set_task_priority(t.state(), task.id, Some(TaskPriorityDto::High), ZONE.into()).await);
    assert_eq!(high.priority, Some(TaskPriorityDto::High));
    assert_eq!(ok(get_task(t.state(), task.id, ZONE.into()).await), high);
    let none = ok(set_task_priority(t.state(), task.id, None, ZONE.into()).await);
    assert_eq!(none.priority, None);

    let doing = ok(set_task_in_process(t.state(), task.id, true, ZONE.into()).await);
    assert!(doing.in_process && !doing.done);
    let done = ok(set_task_done(t.state(), task.id, true, ZONE.into()).await);
    assert!(done.done && !done.in_process);
    let doing = ok(set_task_in_process(t.state(), task.id, true, ZONE.into()).await);
    assert!(doing.in_process && !doing.done);
    let open = ok(set_task_in_process(t.state(), task.id, false, ZONE.into()).await);
    assert!(!open.in_process && !open.done);

    assert_eq!(
        code(set_task_priority(t.state(), 0, None, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Task))
    );
    assert_eq!(
        code(set_task_in_process(t.state(), 999, true, ZONE.into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Task))
    );
}

async fn add_due(t: &TestApp, list: u32, title: &str, due: Option<TaskDueDto>) -> TaskDto {
    let mut input = draft(title);
    input.due = due;
    ok(create_task(t.state(), list, input, ZONE.into()).await)
}

#[tokio::test]
async fn vue_filtree_et_triee_par_pages() {
    use TaskFilterDto as F;
    use TaskOrderDto as O;
    let t = test_app().await;
    let list = default_list(&t).await;
    let on = |d| Some(TaskDueDto::Day { date: d });
    add_due(&t, list, "Retard", on(day(2020, 1, 2))).await;
    let later = add_due(&t, list, "Plus tard", on(day(2999, 1, 2))).await;
    let bare = add_due(&t, list, "Sans date", None).await;
    let finished = add_due(&t, list, "Finie", None).await;
    let high = Some(TaskPriorityDto::High);
    ok(set_task_priority(t.state(), later.id, high, ZONE.into()).await);
    let low = Some(TaskPriorityDto::Low);
    ok(set_task_priority(t.state(), bare.id, low, ZONE.into()).await);
    ok(set_task_done(t.state(), finished.id, true, ZONE.into()).await);
    // Une sous-tâche : sous sa tâche, jamais au premier niveau de la vue.
    let step = ok(create_subtask(t.state(), later.id, draft("Étape"), ZONE.into()).await);
    let page = ok(view_tasks(t.state(), list, F::Open, O::Priority, None, 50, ZONE.into()).await);
    assert_eq!(page.subtasks.len(), 1);
    assert_eq!(page.subtasks[0].parent, later.id);
    assert_eq!(page.subtasks[0].items[0].task.id, step.id);

    for limit in [1, 2, 50] {
        assert_eq!(
            view_titles(&t, list, F::Open, O::Added, limit).await,
            ["Retard", "Plus tard", "Sans date"]
        );
        assert_eq!(
            view_titles(&t, list, F::Open, O::Due, limit).await,
            ["Retard", "Plus tard", "Sans date"]
        );
        assert_eq!(
            view_titles(&t, list, F::Open, O::Priority, limit).await,
            ["Plus tard", "Sans date", "Retard"]
        );
        assert_eq!(
            view_titles(&t, list, F::All, O::Added, limit).await,
            ["Retard", "Plus tard", "Sans date", "Finie"]
        );
    }
    assert_eq!(
        view_titles(&t, list, F::Overdue, O::Added, 50).await,
        ["Retard"]
    );
    assert!(
        view_titles(&t, list, F::Today, O::Added, 50)
            .await
            .is_empty()
    );
    assert_eq!(
        view_titles(&t, list, F::Done, O::Added, 50).await,
        ["Finie"]
    );

    for bad in ["", "x", "1:2", "1:2:0", "1:2:3:4", "a:b:c"] {
        let r = view_tasks(
            t.state(),
            list,
            F::Open,
            O::Added,
            Some(bad.into()),
            50,
            ZONE.into(),
        );
        assert_eq!(
            code(r.await),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Cursor)),
            "{bad}"
        );
    }
    let r = view_tasks(
        t.state(),
        list,
        F::Open,
        O::Added,
        None,
        50,
        "Pas/Un".into(),
    );
    assert_eq!(code(r.await).0, ErrorCodeDto::InvalidInput);
}

#[tokio::test]
async fn tache_repetee_saisie_cochee_puis_arretee() {
    let t = test_app().await;
    let list = default_list(&t).await;
    let mut input = draft("Poubelles");
    input.due = Some(TaskDueDto::Day {
        date: day(2025, 6, 10),
    });
    input.repeat = daily(RepeatEndDto::After { count: 3 });
    let task = ok(create_task(t.state(), list, input, ZONE.into()).await);
    assert_eq!(task.repeat, shown(daily(RepeatEndDto::After { count: 3 })));

    // Cochée : la tâche avance au lendemain (une fois de moins), et
    // l'occurrence du 10 juin est faite, sans répétition.
    let next = ok(set_task_done(t.state(), task.id, true, ZONE.into()).await);
    assert!(!next.done);
    assert_eq!(next.id, task.id);
    assert_eq!(
        next.due,
        Some(TaskDueDto::Day {
            date: day(2025, 6, 11)
        })
    );
    assert_eq!(next.repeat, shown(daily(RepeatEndDto::After { count: 2 })));
    assert_eq!(page(&t, list, false).await, vec![next.clone()]);
    let done = page(&t, list, true).await;
    assert_eq!(done.len(), 1);
    assert_ne!(done[0].id, task.id);
    assert_eq!((done[0].title.as_str(), done[0].done), ("Poubelles", true));
    assert_eq!(done[0].due, task.due);
    assert_eq!(done[0].repeat, RepeatDto::Never);

    // Répétition gardée à la modification, puis arrêtée : cochée, la
    // tâche reste faite.
    let mut keep = draft("Poubelles jaunes");
    keep.due = next.due;
    let kept = ok(update_task(t.state(), task.id, keep.clone(), ZONE.into()).await);
    assert_eq!(kept.repeat, next.repeat);
    keep.repeat = RepeatInputDto::Never;
    let stopped = ok(update_task(t.state(), task.id, keep, ZONE.into()).await);
    assert_eq!(stopped.repeat, RepeatDto::Never);
    assert!(ok(set_task_done(t.state(), task.id, true, ZONE.into()).await).done);
    assert_eq!(page(&t, list, false).await, vec![]);
    assert_eq!(page(&t, list, true).await.len(), 2);
}

#[tokio::test]
async fn repetition_refusee_en_codes() {
    let t = test_app().await;
    let list = default_list(&t).await;
    // Sans échéance : la répétition part de l'échéance.
    let mut no_due = draft("x");
    no_due.repeat = daily(RepeatEndDto::Never);
    assert_eq!(
        code(create_task(t.state(), list, no_due, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskDue))
    );
    let due = Some(TaskDueDto::Day {
        date: day(2025, 6, 10),
    });
    let mut bad_end = draft("x");
    bad_end.due = due;
    bad_end.repeat = daily(RepeatEndDto::OnDate {
        date: day(2025, 2, 30),
    });
    assert_eq!(
        code(create_task(t.state(), list, bad_end, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskRepeat))
    );
    let mut never = draft("x");
    never.due = due;
    never.repeat = RepeatInputDto::Simple {
        repeat: SimpleRepeatDto {
            frequency: RepeatFrequencyDto::Daily,
            interval: 0,
            weekdays: Vec::new(),
            end: RepeatEndDto::Never,
        },
    };
    assert_eq!(
        code(create_task(t.state(), list, never, ZONE.into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TaskRepeat))
    );
    assert_eq!(page(&t, list, false).await, vec![]);
}

/// Notes au plus long qu'une tâche accepte, différentes pour chaque
/// `tag` : leur début dit à quelle tâche elles sont.
fn long_notes(tag: usize) -> String {
    let head = format!("{tag:05} ");
    let mut notes = head.clone();
    notes.push_str(&"n".repeat(MAX_TASK_NOTES_CHARS - head.len()));
    notes
}

fn page_limit() -> u32 {
    u32::try_from(MAX_TASK_PAGE).unwrap_or(u32::MAX)
}

#[tokio::test]
async fn une_page_ne_porte_qu_un_extrait_borne_des_notes() {
    let t = test_app().await;
    let list = new_list(&t, "Longues").await;
    let mut tasks = Vec::new();
    for tag in 0..MAX_TASK_PAGE / 2 {
        let mut input = draft("T");
        input.notes = long_notes(tag);
        tasks.push(ok(create_task(t.state(), list, input, ZONE.into()).await));
    }
    // Et des sous-tâches aux notes maximales, sous la première.
    for tag in 0..MAX_TASK_PAGE / 2 {
        let mut input = draft("S");
        input.notes = long_notes(1000 + tag);
        ok(create_subtask(t.state(), tasks[0].id, input, ZONE.into()).await);
    }
    // Une tâche lue seule, ou rendue par une écriture, porte ses notes
    // entières.
    assert_eq!(tasks[0].notes, long_notes(0));
    assert!(!tasks[0].notes_truncated);
    let full = ok(get_task(t.state(), tasks[3].id, ZONE.into()).await);
    assert_eq!(full.notes, long_notes(3));
    assert!(!full.notes_truncated);

    let page = ok(list_tasks(t.state(), list, false, None, page_limit(), ZONE.into()).await);
    let view = ok(view_tasks(
        t.state(),
        list,
        TaskFilterDto::Open,
        TaskOrderDto::Added,
        None,
        page_limit(),
        ZONE.into(),
    )
    .await);
    assert_eq!(page.tasks.len(), MAX_TASK_PAGE / 2);
    assert_eq!(page.subtasks[0].items.len(), MAX_TASK_PAGE / 2);
    for (tasks, groups) in [(&page.tasks, &page.subtasks), (&view.tasks, &view.subtasks)] {
        let all = tasks
            .iter()
            .chain(groups.iter().flat_map(|g| g.items.iter().map(|s| &s.task)));
        for task in all {
            assert!(task.notes_truncated, "{}", task.id);
            assert!(task.notes.chars().count() <= MAX_NOTES_EXCERPT_CHARS);
        }
        assert!(!tasks[5].notes.is_empty());
        assert!(long_notes(5).starts_with(&tasks[5].notes));
    }
    // Ce qui part vers l'interface reste borné.
    for json in [serde_json::to_vec(&page), serde_json::to_vec(&view)] {
        let size = json.map_or(usize::MAX, |json| json.len());
        assert!(size <= MAX_PAGE_NOTES_BYTES + 64 * 1024, "{size}");
    }
}

#[tokio::test]
async fn les_ecritures_partent_de_la_tache_enregistree_pas_de_l_extrait() {
    let t = test_app().await;
    let list = new_list(&t, "Écritures").await;
    let mut input = draft("Ménage");
    input.notes = long_notes(1);
    input.due = Some(TaskDueDto::Day {
        date: day(2025, 6, 10),
    });
    input.repeat = daily(RepeatEndDto::Never);
    let chore = ok(create_task(t.state(), list, input, ZONE.into()).await);
    let mut input = draft("Sol");
    input.notes = long_notes(2);
    let floor = ok(create_subtask(t.state(), chore.id, input, ZONE.into()).await);
    let mut input = draft("Rapport");
    input.notes = long_notes(3);
    let report = ok(create_task(t.state(), list, input, ZONE.into()).await);
    // La page n'en a que le début.
    let shown = page(&t, list, false).await;
    assert!(shown.iter().all(|task| task.notes_truncated));

    // Priorité, « en cours », cocher, décocher, tâche répétée avancée :
    // les tâches rendues portent leurs notes entières.
    let written = [
        ok(set_task_priority(
            t.state(),
            report.id,
            Some(TaskPriorityDto::High),
            ZONE.into(),
        )
        .await),
        ok(set_task_in_process(t.state(), report.id, true, ZONE.into()).await),
        ok(set_task_done(t.state(), report.id, true, ZONE.into()).await),
        ok(set_task_done(t.state(), report.id, false, ZONE.into()).await),
        ok(set_task_done(t.state(), chore.id, true, ZONE.into()).await),
    ];
    for task in &written {
        assert!(!task.notes_truncated, "{}", task.id);
        assert_eq!(task.notes.chars().count(), MAX_TASK_NOTES_CHARS);
    }
    // Cocher avec les sous-tâches : rien ne réécrit les notes.
    ok(complete_task_with_subtasks(t.state(), chore.id, ZONE.into()).await);
    for (id, tag) in [(report.id, 3), (chore.id, 1), (floor.id, 2)] {
        assert_eq!(
            ok(get_task(t.state(), id, ZONE.into()).await).notes,
            long_notes(tag)
        );
    }
    // Les occurrences faites de la tâche répétée les gardent aussi.
    let done = ok(list_tasks(t.state(), list, true, None, 50, ZONE.into()).await);
    let occurrences: Vec<_> = done
        .tasks
        .iter()
        .filter(|task| task.title == "Ménage")
        .collect();
    assert_eq!(occurrences.len(), 2);
    for task in occurrences {
        assert_eq!(
            ok(get_task(t.state(), task.id, ZONE.into()).await).notes,
            long_notes(1)
        );
    }
}

/// Titre au plus long, à 4 octets par caractère.
fn long_title() -> String {
    "🦀".repeat(MAX_TASK_TITLE_CHARS)
}

#[tokio::test]
async fn une_page_maximale_aux_titres_et_notes_maximaux_reste_bornee() {
    let t = test_app().await;
    let list = new_list(&t, "Pire cas").await;
    let mut tops = Vec::new();
    for tag in 0..MAX_TASK_PAGE {
        let mut input = draft(&long_title());
        input.notes = long_notes(tag);
        tops.push(ok(create_task(t.state(), list, input, ZONE.into()).await).id);
    }
    // Assez de sous-tâches pour dépasser ce qu'une page montre.
    let parents = MAX_PAGE_SUBTASKS_SHOWN / MAX_SUBTASKS_SHOWN + 1;
    for parent in &tops[..parents] {
        for _ in 0..MAX_SUBTASKS_SHOWN {
            let mut input = draft(&long_title());
            input.notes = "🦀".repeat(MAX_NOTES_EXCERPT_CHARS * 2);
            ok(create_subtask(t.state(), *parent, input, ZONE.into()).await);
        }
    }

    let page = ok(list_tasks(t.state(), list, false, None, page_limit(), ZONE.into()).await);
    let view = ok(view_tasks(
        t.state(),
        list,
        TaskFilterDto::Open,
        TaskOrderDto::Added,
        None,
        page_limit(),
        ZONE.into(),
    )
    .await);
    for (tasks, groups) in [(&page.tasks, &page.subtasks), (&view.tasks, &view.subtasks)] {
        assert_eq!(tasks.len(), MAX_TASK_PAGE);
        assert_eq!(groups.len(), parents);
        let shown: usize = groups.iter().map(|group| group.items.len()).sum();
        assert_eq!(shown, MAX_PAGE_SUBTASKS_SHOWN);
        for group in groups.iter() {
            // « + n autres sous-tâches » compte celles qui ne sont pas
            // envoyées ; l'avancement porte sur toutes.
            let hidden = usize::try_from(group.hidden).unwrap_or(usize::MAX);
            assert_eq!(group.items.len() + hidden, MAX_SUBTASKS_SHOWN);
            assert_eq!(group.total, u32::try_from(MAX_SUBTASKS_SHOWN).unwrap_or(0));
        }
    }
    // Pire cas d'une page : toutes ses lignes au titre le plus long, plus
    // le budget des notes ; quelques mégaoctets au plus.
    let bound = (MAX_TASK_PAGE + MAX_PAGE_SUBTASKS_SHOWN) * (4 * MAX_TASK_TITLE_CHARS + 1024)
        + MAX_PAGE_NOTES_BYTES;
    assert!(bound <= 8 * 1024 * 1024, "{bound}");
    for json in [serde_json::to_vec(&page), serde_json::to_vec(&view)] {
        let size = json.map_or(usize::MAX, |json| json.len());
        assert!(size <= bound, "{size}");
    }
}

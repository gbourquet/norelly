use super::*;
use crate::calendar::event::OpaqueProperties;
use crate::calendar::remote::{
    CalendarSyncAction, ETag, Href, LocalObject, MAX_OBJECT_BYTES, MAX_REMOTE_CALENDARS,
    RemoteResource, ResourceLink, ResourceState, guard_actions, last_modified, plan_sync,
};
use crate::tasks::task::TaskInput;

fn url(raw: &str) -> DavUrl {
    DavUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn href(raw: &str) -> Href {
    Href::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn etag(raw: &str) -> ETag {
    ETag::parse(raw).unwrap_or_else(|| panic!("ETag {raw}"))
}

fn components(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|c| (*c).to_owned()).collect()
}

fn task_with(uid: &str, title: &str, extra: &str) -> Task {
    let mut input = TaskInput::new(uid);
    input.title = title.into();
    input.extra = OpaqueProperties::new(extra.into()).unwrap_or_else(|e| panic!("{e}"));
    Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"))
}

fn task(uid: &str, title: &str) -> Task {
    task_with(uid, title, "")
}

fn remote(path: &str, name: &str, events: bool, tasks: bool) -> RemoteCalendar {
    RemoteCalendar {
        url: url(&format!("https://dav.example.com{path}")),
        name: name.into(),
        color: None,
        events,
        tasks,
        writable: true,
        supports_sync: true,
    }
}

fn service(calendars: Vec<RemoteCalendar>) -> CalDavService {
    CalDavService {
        principal: url("https://dav.example.com/principals/u/"),
        calendars,
        default_calendar: None,
    }
}

fn stored_list(id: i64, name: &str, default: bool) -> StoredTaskList {
    StoredTaskList {
        id: TaskListId::new(id).unwrap_or_else(|| panic!("id")),
        list: TaskList {
            name: TaskListName::new(name).unwrap_or_else(|e| panic!("{e}")),
        },
        default,
    }
}

fn list_name(raw: &str) -> TaskListName {
    TaskListName::new(raw).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn une_collection_accepte_les_taches_si_elle_cite_vtodo() {
    assert!(accepts_tasks(Some(&components(&["VTODO"]))));
    assert!(accepts_tasks(Some(&components(&["VEVENT", " vtodo "]))));
    assert!(!accepts_tasks(Some(&components(&["VEVENT"]))));
    assert!(!accepts_tasks(Some(&components(&[]))));
    // Sans ensemble annoncé : agenda seulement.
    assert!(!accepts_tasks(None));
}

#[test]
fn listes_proposees_sans_doublon_et_bornees() {
    let mut calendars = vec![
        remote("/cal/home/", "Maison", true, false),
        remote("/cal/todo/", "Courses", false, true),
        remote("/cal/mixte/", "Perso", true, true),
        remote("/cal/todo", "Courses (doublon)", false, true),
    ];
    let proposed = proposed_task_lists(&service(calendars.clone()));
    let names: Vec<&str> = proposed.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Courses", "Perso"]);

    calendars = (0..MAX_REMOTE_CALENDARS + 5)
        .map(|i| remote(&format!("/cal/l{i}/"), "L", false, true))
        .collect();
    assert_eq!(
        proposed_task_lists(&service(calendars)).len(),
        MAX_REMOTE_CALENDARS
    );
}

#[test]
fn choix_des_agendas_et_des_listes() {
    let cal = remote("/cal/home/", "Maison", true, false);
    let proposed_calendars = vec![ProposedCalendar {
        remote: cal.clone(),
        default: true,
    }];
    let lists = vec![
        remote("/cal/todo/", "Courses", false, true),
        remote("/cal/travail/", "Travail", false, true),
    ];
    let travail = lists[1].url.to_string();
    let home = cal.url.to_string();

    // Des listes seulement.
    let chosen = chosen_collections(
        &proposed_calendars,
        &lists,
        &[],
        std::slice::from_ref(&travail),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(chosen.calendars.is_empty());
    assert_eq!(chosen.task_lists, vec![lists[1].clone()]);

    // Les deux, listes dans l'ordre de la proposition, sans doublon.
    let both = chosen_collections(
        &proposed_calendars,
        &lists,
        &[home],
        &[travail.clone(), lists[0].url.to_string(), travail],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(both.calendars.len(), 1);
    assert_eq!(both.task_lists, lists);

    // Rien, ou une adresse non proposée : refusé.
    assert_eq!(
        chosen_collections(&proposed_calendars, &lists, &[], &[]),
        Err(LinkChoiceError::NothingChosen)
    );
    assert_eq!(
        chosen_collections(
            &proposed_calendars,
            &lists,
            &[],
            &["https://evil.example/cal/".into()]
        ),
        Err(LinkChoiceError::NotProposed)
    );
    // Un agenda proposé n'est pas une liste de tâches.
    assert_eq!(
        chosen_collections(&proposed_calendars, &lists, &[], &[cal.url.to_string()]),
        Err(LinkChoiceError::NotProposed)
    );
}

#[test]
fn nouvelles_listes_nommees_comme_sur_le_serveur_sans_collision() {
    let existing = [
        stored_list(1, "Mes tâches", true),
        stored_list(2, "Courses", false),
    ];
    let chosen = [
        remote("/cal/a/", "courses", false, true),
        remote("/cal/b/", "", false, true),
        remote("/cal/c/", "Tâches", false, true),
        remote("/cal/d/", "  ", false, true),
    ];
    let planned = plan_task_list_links(&chosen, &existing, &list_name("Tâches"));
    let names: Vec<&str> = planned.iter().map(|p| p.list.name.as_str()).collect();
    assert_eq!(names, ["courses 2", "Tâches", "Tâches 2", "Tâches 3"]);
    assert_eq!(planned[0].remote, chosen[0]);
}

#[test]
fn liste_en_lecture_seule() {
    let link = |id: i64, writable: bool| RemoteTaskListLink {
        list: TaskListId::new(id).unwrap_or_else(|| panic!("id")),
        url: url("https://dav.example.com/cal/todo/"),
        writable,
        supports_sync: false,
        state: CollectionState::default(),
    };
    let links = [link(1, true), link(2, false)];
    let id = |raw| TaskListId::new(raw).unwrap_or_else(|| panic!("id"));
    assert!(!is_task_list_read_only(id(1), &links));
    assert!(is_task_list_read_only(id(2), &links));
    assert!(!is_task_list_read_only(id(3), &links));
}

fn data(body: &str) -> RemoteObjectData {
    RemoteObjectData {
        href: href("/cal/todo/a.ics"),
        etag: etag("\"1\""),
        data: body.into(),
    }
}

const TODO: &str = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:a\r\n\
                    LAST-MODIFIED:20260302T090000Z\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

fn decoded(tasks: Vec<Task>) -> DecodedCalendar {
    DecodedCalendar {
        method: None,
        objects: Vec::new(),
        skipped: 0,
        tasks: crate::calendar::codec::DecodedTasks { tasks, skipped: 0 },
    }
}

#[test]
fn ressource_reprise_si_elle_porte_une_seule_tache() {
    let read = read_task_resource(&data(TODO), Some(decoded(vec![task("a", "Pain")])));
    assert_eq!(read.object, Some(task("a", "Pain")));
    assert_eq!(read.entry.href, href("/cal/todo/a.ics"));
    assert_eq!(read.last_modified, Some(1_772_442_000));

    // Illisible, deux tâches, une tâche écartée, un événement, une méthode,
    // trop gros : laissée de côté.
    assert_eq!(read_task_resource(&data(TODO), None).object, None);
    let two = decoded(vec![task("a", "Pain"), task("b", "Lait")]);
    assert_eq!(read_task_resource(&data(TODO), Some(two)).object, None);
    let mut skipped = decoded(vec![task("a", "Pain")]);
    skipped.tasks.skipped = 1;
    assert_eq!(read_task_resource(&data(TODO), Some(skipped)).object, None);
    let mut event_skipped = decoded(vec![task("a", "Pain")]);
    event_skipped.skipped = 1;
    assert_eq!(
        read_task_resource(&data(TODO), Some(event_skipped)).object,
        None
    );
    let mut with_method = decoded(vec![task("a", "Pain")]);
    with_method.method = Some(crate::calendar::itip::Method::Request);
    assert_eq!(
        read_task_resource(&data(TODO), Some(with_method)).object,
        None
    );
    let big = format!("{TODO}{}", " ".repeat(MAX_OBJECT_BYTES));
    assert_eq!(
        read_task_resource(&data(&big), Some(decoded(vec![task("a", "Pain")]))).object,
        None
    );
}

#[test]
fn ressource_qui_porte_aussi_un_evenement_marquee() {
    let mut with_event = decoded(vec![task("a", "Pain")]);
    with_event.skipped = 1;
    let read = read_task_resource(&data(TODO), Some(with_event));
    assert_eq!(read.object, None);
    assert!(read.foreign_part);
    assert!(!read_task_resource(&data(TODO), Some(decoded(vec![task("a", "Pain")]))).foreign_part);
    assert!(!read_task_resource(&data(TODO), None).foreign_part);
}

#[test]
fn date_de_modification_d_une_tache() {
    assert_eq!(last_modified(TODO), Some(1_772_442_000));
}

#[test]
fn taches_egales_aux_horodatages_pres() {
    let a = task_with(
        "a",
        "Pain",
        "DTSTAMP:20260101T000000Z\r\nPRIORITY:1\r\nLAST-MODIFIED:20260101T000000Z\r\n",
    );
    let b = task_with(
        "a",
        "Pain",
        "PRIORITY:1\r\nDTSTAMP:20260202T000000Z\r\nlast-modified:20260202T000000Z\r\n",
    );
    assert!(same_task(&a, &b));
    assert!(!same_task(&a, &task_with("a", "Pain", "PRIORITY:2\r\n")));
    assert!(!same_task(&a, &task_with("a", "Lait", "PRIORITY:1\r\n")));
}

fn mail_link(id: &str) -> crate::calendar::mail_link::MailLink {
    let account = crate::account::AccountId::new(3).unwrap_or_else(|e| panic!("{e}"));
    crate::calendar::mail_link::MailLink::new(account, id).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn toute_difference_saisie_compte_sauf_le_lien_vers_un_mail() {
    let with = |change: &dyn Fn(&mut TaskInput)| {
        let mut input = TaskInput::new("a");
        input.title = "Pain".into();
        change(&mut input);
        Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"))
    };
    let plain = with(&|_| {});
    let urgent = with(&|i| i.priority = crate::tasks::priority::TaskPriority::new(1));
    let half = with(&|i| i.percent = crate::tasks::priority::TaskPercent::new(50));
    assert!(!same_task(&plain, &urgent));
    assert!(!same_task(&plain, &half));
    // Le lien vers un mail est propre au poste : jamais sur le serveur.
    let linked = with(&|i| i.mail_link = Some(mail_link("abc@example.org")));
    assert!(same_task(&plain, &linked));
}

#[test]
fn une_tache_reprise_garde_le_lien_vers_un_mail_d_ici() {
    let mut input = TaskInput::new("a");
    input.title = "Pain complet".into();
    input.mail_link = Some(mail_link("serveur@example.org"));
    let remote = Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"));
    let mut input = TaskInput::new("a");
    input.title = "Pain".into();
    input.mail_link = Some(mail_link("ici@example.org"));
    let local = Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"));

    let pulled = pulled_task(&remote, Some(&local));
    assert_eq!(pulled.input().title, "Pain complet");
    assert_eq!(pulled.input().mail_link, Some(mail_link("ici@example.org")));
    assert_eq!(pulled_task(&remote, None).input().mail_link, None);
}

#[test]
fn une_sous_tache_rattachee_ailleurs_n_est_pas_la_meme() {
    let child = |parent: Option<&str>| {
        let mut input = TaskInput::new("enfant");
        input.title = "Pain".into();
        input.parent = parent.map(str::to_owned);
        Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"))
    };
    assert!(same_task(&child(Some("courses")), &child(Some("courses"))));
    assert!(!same_task(&child(Some("courses")), &child(Some("menage"))));
    assert!(!same_task(&child(Some("courses")), &child(None)));
}

const NOW: i64 = 1_800_000_000;

fn local(uid: &str, title: &str, revision: i64, modified_at: i64) -> LocalObject<Task> {
    LocalObject {
        object: task(uid, title),
        revision,
        modified_at,
    }
}

fn entry(path: &str, tag: &str) -> RemoteResource {
    RemoteResource {
        href: href(path),
        etag: etag(tag),
    }
}

fn fetched(path: &str, tag: &str, object: Option<Task>, at: Option<i64>) -> FetchedResource<Task> {
    FetchedResource {
        entry: entry(path, tag),
        object,
        last_modified: at,
        foreign_part: false,
    }
}

fn linked(path: &str, tag: &str, uid: &str, revision: i64) -> ResourceLink {
    ResourceLink {
        href: href(path),
        etag: etag(tag),
        uid: Some(uid.into()),
        state: ResourceState::Linked,
        synced_revision: revision,
    }
}

fn kinds(actions: &[CalendarSyncAction<Task>]) -> Vec<&'static str> {
    actions.iter().map(CalendarSyncAction::kind).collect()
}

#[test]
fn le_meme_plan_synchronise_les_taches() {
    // Nouvelle tâche du serveur, nouvelle tâche ici, tâche modifiée ici,
    // tâche supprimée sur le serveur, événement laissé de côté.
    let links = [
        linked("/cal/todo/mod.ics", "\"1\"", "mod", 1),
        linked("/cal/todo/gone.ics", "\"1\"", "gone", 1),
    ];
    let locals = [
        local("mod", "Modifiée ici", 2, NOW - 10),
        local("gone", "Supprimée là-bas", 1, NOW - 100),
        local("new-here", "Nouvelle ici", 1, NOW - 5),
    ];
    let remote = [
        entry("/cal/todo/mod.ics", "\"1\""),
        entry("/cal/todo/new-there.ics", "\"1\""),
        entry("/cal/todo/event.ics", "\"1\""),
    ];
    let downloaded = [
        fetched(
            "/cal/todo/new-there.ics",
            "\"1\"",
            Some(task("new-there", "Nouvelle là-bas")),
            None,
        ),
        fetched("/cal/todo/event.ics", "\"1\"", None, None),
    ];
    let plan = plan_sync(&links, &locals, &remote, &downloaded, &[], NOW);
    let mut got = kinds(&plan);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "delete-local",
            "ignore",
            "pull-create",
            "push-create",
            "push-update"
        ]
    );

    // Même tâche des deux côtés aux horodatages près : reliées sans rien
    // écrire.
    let here = LocalObject {
        object: task_with("same", "Pain", "DTSTAMP:20260101T000000Z\r\n"),
        revision: 1,
        modified_at: NOW - 10,
    };
    let there = fetched(
        "/cal/todo/same.ics",
        "\"1\"",
        Some(task_with("same", "Pain", "DTSTAMP:20260303T000000Z\r\n")),
        Some(NOW - 1000),
    );
    let plan = plan_sync(
        &[],
        &[here],
        &[entry("/cal/todo/same.ics", "\"1\"")],
        &[there],
        &[],
        NOW,
    );
    assert_eq!(kinds(&plan), ["link"]);

    // Liste en lecture seule : aucune écriture sur le serveur.
    let plan = plan_sync(&[], &[local("x", "X", 1, NOW)], &[], &[], &[], NOW);
    let guarded = guard_actions(
        plan,
        &[],
        &url("https://dav.example.com/cal/todo/"),
        true,
        false,
    );
    assert!(guarded.is_empty());
}

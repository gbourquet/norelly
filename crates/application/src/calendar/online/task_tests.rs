//! Listes de tâches d'un agenda en ligne (ADR-019, complément du
//! 2026-12-04) : proposées à la découverte, reliées à de nouvelles listes
//! locales, synchronisées dans les deux sens par le même moteur.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use norelly_calendar::ICalendarCodec;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::remote::DavUsername;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::credentials::Secret;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarQuery, CalendarStore, SecretKey, SecretStore, SecretStoreError, TaskStore,
};
use norelly_domain::tasks::list::{TaskList, TaskListName};
use norelly_domain::tasks::task::TaskInput;
use norelly_test_support::caldav_server::CalDavModel;
use norelly_test_support::calendar_contracts::FakeTimeZones;
use norelly_test_support::calendar_store_contracts::InMemoryCalendarStore;
use norelly_test_support::calendar_sync_contracts::{FakeCalDavClient, dav_url, sample_event};
use norelly_test_support::fakes::FakeSrvResolver;
use norelly_test_support::tasks_contracts::InMemoryTaskStore;

use super::*;

const USER: &str = "alice@example.com";
const PASSWORD: &str = "mot-de-passe-d-application";
const HOME: &str = "/dav/calendars/alice/home/";
const TASKS: &str = "/dav/calendars/alice/tasks/";
const SERVER: &str = "https://dav.example.com";

#[derive(Debug, Default)]
struct Keyring(Mutex<BTreeMap<String, String>>);

impl Keyring {
    fn has(&self, key: &SecretKey) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(key.as_str())
    }
}

impl SecretStore for Keyring {
    async fn get(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key.as_str())
            .cloned()
            .map(Secret::new))
    }

    async fn set(&self, key: &SecretKey, secret: &Secret) -> Result<(), SecretStoreError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.as_str().to_owned(), secret.expose().to_owned());
        Ok(())
    }

    async fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key.as_str());
        Ok(())
    }
}

type Online<T> = OnlineCalendars<
    FakeCalDavClient,
    InMemoryCalendarStore,
    Keyring,
    FakeSrvResolver,
    ICalendarCodec,
    T,
>;

struct World<T = InMemoryTaskStore> {
    online: Online<T>,
    model: Arc<Mutex<CalDavModel>>,
    account: AccountId,
    primary: CalendarId,
}

fn model(m: &Arc<Mutex<CalDavModel>>) -> std::sync::MutexGuard<'_, CalDavModel> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn at(seconds: i64) -> Instant {
    Instant::from_utc(DateTime::new(
        Date::new(2026, 6, 1).unwrap_or_else(|e| panic!("{e}")),
        Time::MIDNIGHT,
    ))
    .checked_add(seconds)
    .unwrap_or_else(|| panic!("instant"))
}

fn fallback() -> CalendarName {
    CalendarName::new("Agenda en ligne").unwrap_or_else(|e| panic!("{e}"))
}

fn list_fallback() -> TaskListName {
    TaskListName::new("Tâches en ligne").unwrap_or_else(|e| panic!("{e}"))
}

fn url(path: &str) -> String {
    format!("{SERVER}{path}")
}

/// Un VTODO `uid` titré `title`, modifié à `modified` (forme de base UTC).
fn todo(uid: &str, title: &str, modified: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Norelly//Test//FR\r\n\
         BEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:20250101T000000Z\r\n\
         LAST-MODIFIED:{modified}\r\nSUMMARY:{title}\r\nX-NORELLY-TEST:2\r\n\
         END:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

async fn world_with<T>(tasks: T) -> World<T> {
    let m = Arc::new(Mutex::new(CalDavModel::new()));
    {
        let mut m = model(&m);
        // Agenda qui accepte aussi les tâches, et liste de tâches seule.
        m.add_calendar(HOME, "Maison", true, true);
        m.add_calendar(TASKS, "Tâches", false, true);
        m.default_calendar = Some(HOME.into());
    }
    let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
    let store = InMemoryCalendarStore::default();
    let primary = store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(1, 2, 3),
                visible: true,
                owner: CalendarOwner::Account(account),
            },
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let online = OnlineCalendars::new(
        FakeCalDavClient::new(Arc::clone(&m), USER, PASSWORD),
        store,
        Keyring::default(),
        FakeSrvResolver::default(),
        ICalendarCodec,
    )
    .with_task_lists(tasks);
    World {
        online,
        model: m,
        account,
        primary,
    }
}

async fn world() -> World {
    let tasks = InMemoryTaskStore::default();
    tasks
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Mes tâches").unwrap_or_else(|e| panic!("{e}")),
            },
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    world_with(tasks).await
}

async fn discover<T: TaskSyncStore + TaskQuery>(
    w: &World<T>,
) -> (Vec<ProposedCalendar>, Vec<RemoteCalendar>) {
    let step = w
        .online
        .discover(
            &OnlineAccount {
                id: w.account,
                address: EmailAddress::parse(USER).unwrap_or_else(|e| panic!("{e}")),
                oauth: false,
            },
            &dav_url(&format!("{SERVER}/")),
            &DavUsername::parse(USER).unwrap_or_else(|e| panic!("{e}")),
            PasswordChoice::Typed(Secret::new(PASSWORD.into())),
            at(0),
        )
        .await;
    match step {
        Ok(DiscoveryStep::Calendars(calendars, lists)) => (calendars, lists),
        other => panic!("agendas attendus : {other:?}"),
    }
}

/// Relie les seules listes `lists` (chemins) ; rend la liste locale de
/// chacune.
async fn link_lists(w: &World, lists: &[&str]) -> Vec<TaskListId> {
    discover(w).await;
    let chosen: Vec<String> = lists.iter().map(|p| url(p)).collect();
    w.online
        .link_with_task_lists(
            w.account,
            &[],
            &chosen,
            &fallback(),
            &list_fallback(),
            at(1),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online
        .tasks
        .remote_task_lists(w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|l| l.list)
        .collect()
}

async fn local_titles(w: &World, list: TaskListId) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = w
        .online
        .tasks
        .local_tasks(list)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .objects
        .into_iter()
        .map(|l| (l.object.uid().to_owned(), l.object.input().title.clone()))
        .collect();
    out.sort();
    out
}

fn remote_paths(w: &World, collection: &str) -> Vec<String> {
    model(&w.model)
        .list(collection)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

fn titled(uid: &str, title: &str) -> Task {
    let mut input = TaskInput::new(uid);
    input.title = title.into();
    Task::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"))
}

async fn sync(w: &World, now: i64) -> CalendarSyncReport {
    w.online
        .sync(w.account, at(now))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
}

#[tokio::test]
async fn la_decouverte_propose_les_listes_de_taches() {
    let w = world().await;
    let (calendars, lists) = discover(&w).await;
    let calendar_names: Vec<&str> = calendars.iter().map(|c| c.remote.name.as_str()).collect();
    assert_eq!(calendar_names, ["Maison"]);
    let list_names: Vec<&str> = lists.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(list_names, ["Maison", "Tâches"]);
}

#[tokio::test]
async fn relier_des_listes_seules_cree_de_nouvelles_listes() {
    let w = world().await;
    let lists = link_lists(&w, &[TASKS]).await;
    assert_eq!(lists.len(), 1);
    let names: Vec<String> = w
        .online
        .tasks
        .task_lists()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|s| s.stored.list.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["Mes tâches", "Tâches"]);
    // Aucun agenda relié, le compte l'est.
    assert!(
        w.online
            .store
            .remote_calendars(w.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
    assert!(w.online.secrets.has(&SecretKey::for_caldav(w.account)));
}

#[tokio::test]
async fn rien_choisi_ou_liste_non_proposee_refuse() {
    let w = world().await;
    discover(&w).await;
    assert!(matches!(
        w.online
            .link_with_task_lists(w.account, &[], &[], &fallback(), &list_fallback(), at(1))
            .await,
        Err(OnlineCalendarError::Choice(LinkChoiceError::NothingChosen))
    ));
    assert!(matches!(
        w.online
            .link_with_task_lists(
                w.account,
                &[],
                &[url("/dav/calendars/alice/ailleurs/")],
                &fallback(),
                &list_fallback(),
                at(1)
            )
            .await,
        Err(OnlineCalendarError::Choice(LinkChoiceError::NotProposed))
    ));
}

#[tokio::test]
async fn les_taches_se_synchronisent_dans_les_deux_sens() {
    let w = world().await;
    let list = link_lists(&w, &[TASKS]).await[0];
    let pain = format!("{TASKS}pain.ics");
    model(&w.model).put(&pain, &todo("pain", "Pain", "20260101T000000Z"));

    // Tâche du serveur reprise ici, propriétés inconnues gardées.
    let report = sync(&w, 10).await;
    assert_eq!(report.pulled, 1);
    assert_eq!(
        local_titles(&w, list).await,
        [("pain".to_owned(), "Pain".to_owned())]
    );
    let local = w
        .online
        .tasks
        .local_tasks(list)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .objects;
    assert!(
        local[0]
            .object
            .input()
            .extra
            .as_str()
            .contains("X-NORELLY-TEST:2")
    );

    // Tâche créée ici envoyée au serveur.
    w.online
        .tasks
        .create_task(list, &titled("lait", "Lait"))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let report = sync(&w, 20).await;
    assert_eq!(report.pushed, 1);
    let lait = format!("{TASKS}lait.ics");
    assert_eq!(remote_paths(&w, TASKS), [lait.clone(), pain.clone()]);
    let sent = model(&w.model)
        .object(&lait)
        .map(|o| o.data.clone())
        .unwrap_or_default();
    assert!(
        sent.contains("BEGIN:VTODO") && sent.contains("SUMMARY:Lait"),
        "{sent}"
    );

    // Modifiée sur le serveur : reprise ici.
    model(&w.model).put(&pain, &todo("pain", "Pain complet", "20260301T000000Z"));
    sync(&w, 30).await;
    assert_eq!(
        local_titles(&w, list).await,
        [
            ("lait".to_owned(), "Lait".to_owned()),
            ("pain".to_owned(), "Pain complet".to_owned())
        ]
    );

    // Supprimée sur le serveur : supprimée ici.
    model(&w.model).remove(&pain);
    sync(&w, 40).await;
    assert_eq!(
        local_titles(&w, list).await,
        [("lait".to_owned(), "Lait".to_owned())]
    );

    // Supprimée ici : supprimée sur le serveur.
    let id = w
        .online
        .tasks
        .tasks(
            list,
            &norelly_test_support::tasks_contracts::view(
                norelly_domain::tasks::page::TaskFilter::Open,
                norelly_domain::tasks::page::TaskOrder::Added,
            ),
            None,
            TaskPageSize::new(10),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .tasks[0]
        .id;
    w.online
        .tasks
        .delete_task(id)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    sync(&w, 50).await;
    assert!(remote_paths(&w, TASKS).is_empty());
}

#[tokio::test]
async fn le_lien_vers_un_mail_reste_ici() {
    let w = world().await;
    let list = link_lists(&w, &[TASKS]).await[0];
    let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
    let link = norelly_domain::calendar::mail_link::MailLink::new(account, "secret@example.org")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut input = TaskInput::new("pain");
    input.title = "Pain".into();
    input.mail_link = Some(link.clone());
    let task = Task::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"));
    w.online
        .tasks
        .create_task(list, &task)
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    // Envoyée sans son lien vers le mail.
    assert_eq!(sync(&w, 10).await.pushed, 1);
    let pain = format!("{TASKS}pain.ics");
    let sent = model(&w.model)
        .object(&pain)
        .map(|o| o.data.clone())
        .unwrap_or_default();
    assert!(sent.contains("SUMMARY:Pain"), "{sent}");
    assert!(!sent.contains("secret@example.org"), "{sent}");

    // Modifiée sur le serveur : reprise ici, le lien gardé.
    model(&w.model).put(&pain, &todo("pain", "Pain complet", "20990101T000000Z"));
    sync(&w, 20).await;
    let local = w
        .online
        .tasks
        .local_tasks(list)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .objects;
    assert_eq!(local[0].object.input().title, "Pain complet");
    assert_eq!(local[0].object.input().mail_link, Some(link));
}

#[tokio::test]
async fn une_collection_mixte_partage_ses_objets_sans_rien_supprimer() {
    let w = world().await;
    discover(&w).await;
    w.online
        .link_with_task_lists(
            w.account,
            &[url(HOME)],
            &[url(HOME)],
            &fallback(),
            &list_fallback(),
            at(1),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let list = w
        .online
        .tasks
        .remote_task_lists(w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"))[0]
        .list;
    let event = format!("{HOME}reunion.ics");
    let task = format!("{HOME}courses.ics");
    {
        let mut m = model(&w.model);
        m.put(&event, &sample_event("reunion", "Réunion", None));
        m.put(&task, &todo("courses", "Courses", "20260101T000000Z"));
    }
    sync(&w, 10).await;
    sync(&w, 20).await;
    let events: Vec<String> = w
        .online
        .store
        .calendar_objects(w.primary, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .iter()
        .map(|o| o.uid().to_owned())
        .collect();
    assert_eq!(events, ["reunion"]);
    assert_eq!(
        local_titles(&w, list).await,
        [("courses".to_owned(), "Courses".to_owned())]
    );
    assert_eq!(remote_paths(&w, HOME), [task, event]);
}

/// Une tâche reliée que la base ne peut plus relire n'est pas une tâche
/// supprimée ici : sa ressource reste sur le serveur, inchangée ou
/// modifiée là-bas, et rien n'est repris par-dessus.
#[tokio::test]
async fn une_tache_reliee_illisible_ici_reste_sur_le_serveur() {
    let w = world().await;
    let list = link_lists(&w, &[TASKS]).await[0];
    let pain = format!("{TASKS}pain.ics");
    model(&w.model).put(&pain, &todo("pain", "Pain", "20260101T000000Z"));
    assert_eq!(sync(&w, 10).await.pulled, 1);
    let id = w
        .online
        .tasks
        .tasks_with_uids(&["pain".to_owned()])
        .await
        .unwrap_or_else(|e| panic!("{e}"))[0]
        .id;
    w.online.tasks.make_unreadable(id);

    // Inchangée sur le serveur.
    let report = sync(&w, 20).await;
    assert_eq!(report.pushed, 0);
    assert_eq!(remote_paths(&w, TASKS), std::slice::from_ref(&pain));

    // Modifiée sur le serveur.
    model(&w.model).put(&pain, &todo("pain", "Pain complet", "20260301T000000Z"));
    let report = sync(&w, 30).await;
    assert_eq!((report.pushed, report.pulled), (0, 0));
    assert_eq!(remote_paths(&w, TASKS), std::slice::from_ref(&pain));
    let kept = model(&w.model)
        .object(&pain)
        .map(|o| o.data.clone())
        .unwrap_or_default();
    assert!(kept.contains("SUMMARY:Pain complet"), "{kept}");
    // Ici, la ligne reste où elle est, toujours illisible.
    assert!(local_titles(&w, list).await.is_empty());
    assert_eq!(
        w.online
            .tasks
            .tasks_with_uids(&["pain".to_owned()])
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .len(),
        1
    );
}

#[tokio::test]
async fn une_modification_locale_de_tache_rend_son_compte_du() {
    let w = world().await;
    let list = link_lists(&w, &[TASKS]).await[0];
    sync(&w, 10).await;
    assert!(
        w.online
            .due_accounts_with(at(12), &LocalChanges::new(), &LocalTaskChanges::new())
            .await
            .is_empty()
    );
    let changed = LocalTaskChanges::from([(list, at(11).unix_seconds())]);
    // Quelques secondes après la modification.
    assert_eq!(
        w.online
            .due_accounts_with(
                at(11 + norelly_domain::calendar::remote::LOCAL_CHANGE_DELAY_SECONDS),
                &LocalChanges::new(),
                &changed
            )
            .await,
        [w.account]
    );
    // Une liste qui n'est pas reliée ne rend aucun compte dû.
    let local_only = TaskListId::new(999).unwrap_or_else(|| panic!("id"));
    let elsewhere = LocalTaskChanges::from([(local_only, at(11).unix_seconds())]);
    assert!(
        w.online
            .due_accounts_with(at(30), &LocalChanges::new(), &elsewhere)
            .await
            .is_empty()
    );

    let control = CalendarSyncControl::default();
    control.local_task_change(list, 42);
    assert_eq!(
        control.local_task_changes(),
        LocalTaskChanges::from([(list, 42)])
    );
}

#[tokio::test]
async fn delier_garde_les_listes_et_leurs_taches() {
    let w = world().await;
    let list = link_lists(&w, &[TASKS]).await[0];
    model(&w.model).put(
        &format!("{TASKS}pain.ics"),
        &todo("pain", "Pain", "20260101T000000Z"),
    );
    sync(&w, 10).await;
    w.online
        .unlink(w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        w.online
            .tasks
            .remote_task_lists(w.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
    assert_eq!(
        local_titles(&w, list).await,
        [("pain".to_owned(), "Pain".to_owned())]
    );
    // Rien n'est supprimé sur le serveur.
    assert_eq!(remote_paths(&w, TASKS).len(), 1);
}

#[tokio::test]
async fn sans_stockage_des_taches_une_liste_choisie_defait_la_liaison() {
    let w = world_with(NoTaskSync).await;
    let (_, lists) = discover(&w).await;
    assert_eq!(lists.len(), 2);
    let linked = w
        .online
        .link_with_task_lists(
            w.account,
            &[url(HOME)],
            &[url(TASKS)],
            &fallback(),
            &list_fallback(),
            at(1),
        )
        .await;
    assert!(linked.is_err(), "{linked:?}");
    assert_eq!(
        w.online
            .store
            .settings(w.account)
            .await
            .unwrap_or_else(|e| panic!("{e}")),
        None
    );
    assert!(!w.online.secrets.has(&SecretKey::for_caldav(w.account)));
}

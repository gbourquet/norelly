//! Listes de tâches d'un agenda en ligne (ADR-019, complément du
//! 2026-12-04) : suivi en mémoire ([`TaskSyncStore`] pour
//! [`InMemoryTaskStore`]) et suite de contrat du suivi, jouée contre le
//! faux et contre SQLite.

use std::collections::HashMap;

use norelly_domain::account::AccountId;
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::remote::tasks::{
    PlannedTaskListLink, RemoteTaskListLink, is_task_list_read_only,
};
use norelly_domain::calendar::remote::{
    CTag, CollectionState, ETag, Href, LocalObject, LocalObjects, RemoteCalendar, RemoteResource,
    ResourceLink, ResourceState, SyncToken,
};
use norelly_domain::calendar::time::Date;
use norelly_domain::ports::{
    CalendarSyncStoreError, StoreError, TaskQuery, TaskStore, TaskStoreError, TaskSyncStore,
};
use norelly_domain::tasks::agenda::{DueDays, DueScope};
use norelly_domain::tasks::list::{StoredTaskList, TaskList, TaskListId, TaskListName};
use norelly_domain::tasks::page::{StoredTask, TaskId};
use norelly_domain::tasks::task::{Task, TaskInput};

use crate::calendar_contracts::FakeTimeZones;
use crate::calendar_sync_contracts::{dav_url, fake_clock};
use crate::tasks_contracts::InMemoryTaskStore;

// ---------------------------------------------------------------------
// Suivi en mémoire
// ---------------------------------------------------------------------

/// Ressource connue d'une liste, et la tâche qu'elle reflète.
#[derive(Debug, Clone)]
struct FakeResource {
    list: TaskListId,
    link: ResourceLink,
    task: Option<TaskId>,
}

/// Suivi des listes de tâches du faux stockage : révision et date de
/// chaque tâche, listes reliées, ressources connues.
#[derive(Debug, Default)]
pub struct FakeTaskSync {
    marks: HashMap<TaskId, (i64, i64)>,
    links: Vec<(AccountId, RemoteTaskListLink)>,
    /// Écriture de la synchronisation en cours : seule à écrire une liste
    /// en lecture seule.
    pub(crate) syncing: bool,
    resources: Vec<FakeResource>,
    /// Tâches que la base ne peut plus relire (ligne abîmée) :
    /// [`InMemoryTaskStore::make_unreadable`].
    unreadable: Vec<TaskId>,
}

impl FakeTaskSync {
    /// La tâche `id` vient d'être écrite ici (révision augmentée, datée).
    pub(crate) fn written(&mut self, id: TaskId) {
        let mark = self.marks.entry(id).or_insert((0, 0));
        mark.0 += 1;
        mark.1 = fake_clock();
    }

    /// La liste `list` est reliée à une liste du serveur en lecture seule.
    pub(crate) fn read_only(&self, list: TaskListId) -> bool {
        let links: Vec<RemoteTaskListLink> =
            self.links.iter().map(|(_, link)| link.clone()).collect();
        is_task_list_read_only(list, &links)
    }

    /// Une écriture d'ici dans la liste `list` est refusée : liste en
    /// lecture seule, hors de la synchronisation.
    pub(crate) fn refuses_writes(&self, list: TaskListId) -> bool {
        !self.syncing && self.read_only(list)
    }

    /// La tâche `id` vient d'être supprimée : sa ressource est datée.
    pub(crate) fn deleted(&mut self, id: TaskId) {
        self.marks.remove(&id);
        let at = fake_clock();
        for resource in &mut self.resources {
            if resource.task == Some(id) {
                resource.task = None;
                resource.link.state = ResourceState::Deleted { at };
            }
        }
    }

    /// La liste `list` vient d'être supprimée : son lien est oublié.
    pub(crate) fn list_deleted(&mut self, list: TaskListId) {
        self.links.retain(|(_, link)| link.list != list);
        self.resources.retain(|r| r.list != list);
    }

    fn revision(&self, id: TaskId) -> i64 {
        self.marks.get(&id).map_or(0, |m| m.0)
    }

    fn is_linked(&self, list: TaskListId) -> bool {
        self.links.iter().any(|(_, link)| link.list == list)
    }

    fn upsert(&mut self, list: TaskListId, link: ResourceLink, task: Option<TaskId>) {
        if let Some(task) = task {
            self.resources
                .retain(|r| !(r.list == list && r.task == Some(task) && r.link.href != link.href));
        }
        match self
            .resources
            .iter_mut()
            .find(|r| r.list == list && r.link.href == link.href)
        {
            Some(found) => {
                found.link = link;
                found.task = task;
            }
            None => self.resources.push(FakeResource { list, link, task }),
        }
    }
}

fn not_linked(sync: &FakeTaskSync, list: TaskListId) -> Result<(), CalendarSyncStoreError> {
    if sync.is_linked(list) {
        Ok(())
    } else {
        Err(CalendarSyncStoreError::NotLinked)
    }
}

impl InMemoryTaskStore {
    /// La tâche `id` ne se relit plus, comme une ligne abîmée de la base :
    /// [`TaskSyncStore::local_tasks`] la rend à part, par son `UID`.
    pub fn make_unreadable(&self, id: TaskId) {
        self.state().sync.unreadable.push(id);
    }
}

impl TaskSyncStore for InMemoryTaskStore {
    async fn link_task_lists(
        &self,
        account: AccountId,
        links: &[PlannedTaskListLink],
    ) -> Result<Vec<RemoteTaskListLink>, CalendarSyncStoreError> {
        let mut out = Vec::with_capacity(links.len());
        for planned in links {
            let stored = self
                .create_task_list(&planned.list, false)
                .await
                .map_err(task_store_error)?;
            let link = RemoteTaskListLink {
                list: stored.id,
                url: planned.remote.url.collection(),
                writable: planned.remote.writable,
                supports_sync: planned.remote.supports_sync,
                state: CollectionState::default(),
            };
            self.state().sync.links.push((account, link.clone()));
            out.push(link);
        }
        Ok(out)
    }

    async fn unlink_task_lists(&self, account: AccountId) -> Result<(), StoreError> {
        let mut state = self.state();
        let lists: Vec<TaskListId> = state
            .sync
            .links
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, l)| l.list)
            .collect();
        for list in lists {
            state.sync.list_deleted(list);
        }
        Ok(())
    }

    async fn remote_task_lists(
        &self,
        account: AccountId,
    ) -> Result<Vec<RemoteTaskListLink>, StoreError> {
        let mut links: Vec<RemoteTaskListLink> = self
            .state()
            .sync
            .links
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, l)| l.clone())
            .collect();
        links.sort_by_key(|l| l.list);
        Ok(links)
    }

    async fn save_task_list_state(
        &self,
        list: TaskListId,
        collection: &CollectionState,
    ) -> Result<(), CalendarSyncStoreError> {
        let mut state = self.state();
        let link = state
            .sync
            .links
            .iter_mut()
            .find(|(_, l)| l.list == list)
            .ok_or(CalendarSyncStoreError::NotLinked)?;
        link.1.state = collection.clone();
        Ok(())
    }

    async fn task_resources(&self, list: TaskListId) -> Result<Vec<ResourceLink>, StoreError> {
        let mut links: Vec<ResourceLink> = self
            .state()
            .sync
            .resources
            .iter()
            .filter(|r| r.list == list)
            .map(|r| r.link.clone())
            .collect();
        links.sort_by(|a, b| a.href.cmp(&b.href));
        Ok(links)
    }

    async fn local_tasks(&self, list: TaskListId) -> Result<LocalObjects<Task>, StoreError> {
        let state = self.state();
        let mut local = LocalObjects::readable(Vec::new());
        for t in state.tasks.iter().filter(|t| t.list == list) {
            if state.sync.unreadable.contains(&t.id) {
                local.unreadable.push(t.task.uid().to_owned());
                continue;
            }
            let (revision, modified_at) = state.sync.marks.get(&t.id).copied().unwrap_or((0, 0));
            local.objects.push(LocalObject {
                object: t.task.clone(),
                revision,
                modified_at,
            });
        }
        Ok(local)
    }

    async fn pull_task(
        &self,
        list: TaskListId,
        task: &Task,
        expected: Option<i64>,
        resource: &RemoteResource,
    ) -> Result<bool, CalendarSyncStoreError> {
        not_linked(&self.state().sync, list)?;
        let current = self.find(list, task.uid());
        let revision = current.map(|id| self.state().sync.revision(id));
        if revision != expected {
            return Ok(false);
        }
        // La synchronisation écrit aussi une liste en lecture seule.
        self.state().sync.syncing = true;
        let written = match current {
            Some(id) => self.replace_task(id, task).await.map(|()| id),
            None => self.create_task(list, task).await.map(|stored| stored.id),
        };
        self.state().sync.syncing = false;
        let id = written.map_err(task_store_error)?;
        let mut state = self.state();
        let synced = state.sync.revision(id);
        state.sync.upsert(
            list,
            ResourceLink {
                href: resource.href.clone(),
                etag: resource.etag.clone(),
                uid: Some(task.uid().to_owned()),
                state: ResourceState::Linked,
                synced_revision: synced,
            },
            Some(id),
        );
        Ok(true)
    }

    async fn remove_pulled_task(
        &self,
        list: TaskListId,
        uid: &str,
        expected: i64,
        href: &Href,
    ) -> Result<bool, CalendarSyncStoreError> {
        not_linked(&self.state().sync, list)?;
        let Some(id) = self.find(list, uid) else {
            return Ok(false);
        };
        if self.state().sync.revision(id) != expected {
            return Ok(false);
        }
        // La ressource d'abord : la suppression de la tâche ne la date pas.
        self.state()
            .sync
            .resources
            .retain(|r| !(r.list == list && &r.link.href == href));
        self.state().sync.syncing = true;
        let deleted = self.delete_task(id).await;
        self.state().sync.syncing = false;
        deleted.map_err(task_store_error)?;
        Ok(true)
    }

    async fn save_task_resource(
        &self,
        list: TaskListId,
        link: &ResourceLink,
    ) -> Result<(), CalendarSyncStoreError> {
        not_linked(&self.state().sync, list)?;
        let mut link = link.clone();
        let task = match (&link.state, &link.uid) {
            (ResourceState::Linked, Some(uid)) => self.find(list, uid),
            _ => None,
        };
        if link.state == ResourceState::Linked && task.is_none() {
            link.state = ResourceState::Ignored;
        }
        self.state().sync.upsert(list, link, task);
        Ok(())
    }

    async fn forget_task_resource(&self, list: TaskListId, href: &Href) -> Result<(), StoreError> {
        self.state()
            .sync
            .resources
            .retain(|r| !(r.list == list && &r.link.href == href));
        Ok(())
    }
}

impl InMemoryTaskStore {
    /// Tâche `uid` de la liste `list`.
    fn find(&self, list: TaskListId, uid: &str) -> Option<TaskId> {
        self.state()
            .tasks
            .iter()
            .find(|t| t.list == list && t.task.uid() == uid)
            .map(|t| t.id)
    }
}

fn task_store_error(e: TaskStoreError) -> CalendarSyncStoreError {
    match e {
        TaskStoreError::Store(e) => CalendarSyncStoreError::Store(e),
        other => CalendarSyncStoreError::Store(StoreError(other.to_string())),
    }
}

// ---------------------------------------------------------------------
// Contrat du suivi
// ---------------------------------------------------------------------

fn remote_list(path: &str, writable: bool) -> RemoteCalendar {
    RemoteCalendar {
        url: dav_url(&format!("https://dav.example.com{path}")),
        name: String::new(),
        color: None,
        events: false,
        tasks: true,
        writable,
        supports_sync: true,
    }
}

fn named(raw: &str) -> TaskList {
    TaskList {
        name: TaskListName::new(raw).unwrap_or_else(|e| panic!("{e}")),
    }
}

fn titled(uid: &str, title: &str) -> Task {
    let mut input = TaskInput::new(uid);
    input.title = title.to_owned();
    Task::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"))
}

fn entry(path: &str, tag: &str) -> RemoteResource {
    RemoteResource {
        href: Href::parse(path).unwrap_or_else(|e| panic!("{e}")),
        etag: ETag::parse(tag).unwrap_or_else(|| panic!("ETag {tag}")),
    }
}

/// Tâche jamais construite : un refus attendu n'en rend pas.
fn unreachable_task() -> StoredTask {
    unreachable!("refus attendu")
}

fn fail(what: &str) -> CalendarSyncStoreError {
    CalendarSyncStoreError::Store(StoreError(format!("contrat du suivi des tâches : {what}")))
}

async fn local_of<S: TaskSyncStore>(
    store: &S,
    list: TaskListId,
    uid: &str,
) -> Result<Option<LocalObject<Task>>, CalendarSyncStoreError> {
    Ok(store
        .local_tasks(list)
        .await?
        .objects
        .into_iter()
        .find(|l| l.object.uid() == uid))
}

async fn resource_of<S: TaskSyncStore>(
    store: &S,
    list: TaskListId,
    path: &str,
) -> Result<Option<ResourceLink>, CalendarSyncStoreError> {
    Ok(store
        .task_resources(list)
        .await?
        .into_iter()
        .find(|l| l.href.as_str() == path))
}

async fn stored_task<S: TaskQuery>(
    store: &S,
    list: TaskListId,
    uid: &str,
) -> Result<Option<StoredTask>, CalendarSyncStoreError> {
    use norelly_domain::tasks::page::{TaskFilter, TaskOrder, TaskPageSize};
    for filter in [TaskFilter::Open, TaskFilter::Done] {
        let page = store
            .tasks(
                list,
                &crate::tasks_contracts::view(filter, TaskOrder::Added),
                None,
                TaskPageSize::new(1000),
            )
            .await?;
        if let Some(found) = page.tasks.into_iter().find(|t| t.task.uid() == uid) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Contrat du suivi des listes de tâches : `account` est relié à un agenda
/// en ligne, sans liste de tâches reliée ; `other` est un autre compte
/// relié.
pub async fn task_sync_store_contract<S>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), CalendarSyncStoreError>
where
    S: TaskSyncStore + TaskStore + TaskQuery,
{
    assert!(store.remote_task_lists(account).await?.is_empty());
    let before: Vec<StoredTaskList> = store
        .task_lists()
        .await?
        .into_iter()
        .map(|s| s.stored)
        .collect();

    // Relier : deux nouvelles listes, nommées par le plan.
    let planned = vec![
        PlannedTaskListLink {
            remote: remote_list("/cal/courses/", true),
            list: named("Courses"),
        },
        PlannedTaskListLink {
            remote: remote_list("/cal/lecture/", false),
            list: named("Lecture"),
        },
    ];
    let links = store.link_task_lists(account, &planned).await?;
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].url, planned[0].remote.url);
    assert!(links[0].writable && !links[1].writable);
    assert_eq!(links[0].state, CollectionState::default());
    assert_eq!(store.remote_task_lists(account).await?, links);
    assert!(store.remote_task_lists(other).await?.is_empty());
    let lists = store.task_lists().await?;
    assert_eq!(lists.len(), before.len() + 2);
    let courses = links[0].list;
    let lecture = links[1].list;
    assert!(
        lists.iter().any(|s| s.stored.id == courses
            && s.stored.list == named("Courses")
            && !s.stored.default)
    );

    // État de la collection.
    let state = CollectionState {
        ctag: CTag::parse("c1"),
        sync_token: SyncToken::parse("t1"),
    };
    store.save_task_list_state(courses, &state).await?;
    let saved = store.remote_task_lists(account).await?;
    assert_eq!(saved[0].state, state);
    let unlinked = before.first().map(|s| s.id);
    if let Some(unlinked) = unlinked {
        assert_eq!(
            store.save_task_list_state(unlinked, &state).await,
            Err(CalendarSyncStoreError::NotLinked)
        );
        assert_eq!(
            store
                .pull_task(
                    unlinked,
                    &titled("x", "X"),
                    None,
                    &entry("/cal/x.ics", "\"1\"")
                )
                .await,
            Err(CalendarSyncStoreError::NotLinked)
        );
    }

    // Une tâche écrite ici est révisée et datée à chaque écriture.
    let t0 = fake_clock();
    let created = store
        .create_task(courses, &titled("pain", "Pain"))
        .await
        .map_err(|e| fail(&e.to_string()))?;
    let first = local_of(store, courses, "pain")
        .await?
        .ok_or_else(|| fail("tâche créée"))?;
    assert!(first.revision > 0);
    assert!(first.modified_at >= t0, "{}", first.modified_at);
    // Tâches toutes lisibles : rien n'est rendu à part.
    let all = store.local_tasks(courses).await?;
    assert!(all.unreadable.is_empty() && !all.unnamed, "{all:?}");
    store
        .replace_task(created.id, &titled("pain", "Pain complet"))
        .await
        .map_err(|e| fail(&e.to_string()))?;
    let second = local_of(store, courses, "pain")
        .await?
        .ok_or_else(|| fail("tâche modifiée"))?;
    assert!(second.revision > first.revision);
    assert_eq!(second.object, titled("pain", "Pain complet"));

    // Tâche répétée cochée : la tâche avancée, ses sous-tâches remises à
    // faire et l'occurrence faite sont toutes à envoyer.
    let mut input = TaskInput::new("mie");
    input.title = "Mie".to_owned();
    input.parent = Some("pain".to_owned());
    let crumb = store
        .create_task(
            courses,
            &Task::new(input, &FakeTimeZones).map_err(|_| fail("sous-tâche"))?,
        )
        .await
        .map_err(|e| fail(&e.to_string()))?;
    let crumb_before = local_of(store, courses, "mie")
        .await?
        .ok_or_else(|| fail("sous-tâche créée"))?;
    store
        .advance_task(
            created.id,
            &titled("pain", "Pain demain"),
            &titled("pain-fait", "Pain complet"),
            &[StoredTask {
                task: crumb.task.reopened(),
                ..crumb.clone()
            }],
        )
        .await
        .map_err(|e| fail(&e.to_string()))?;
    let advanced = local_of(store, courses, "pain")
        .await?
        .ok_or_else(|| fail("tâche avancée"))?;
    assert!(advanced.revision > second.revision, "tâche avancée");
    let crumb_after = local_of(store, courses, "mie")
        .await?
        .ok_or_else(|| fail("sous-tâche remise à faire"))?;
    assert!(
        crumb_after.revision > crumb_before.revision,
        "sous-tâche remise à faire"
    );
    let finished = local_of(store, courses, "pain-fait")
        .await?
        .ok_or_else(|| fail("occurrence faite"))?;
    assert!(finished.revision > 0, "occurrence faite");
    // Tâche cochée avec ses sous-tâches : toutes à envoyer.
    let advanced_crumb = local_of(store, courses, "mie")
        .await?
        .ok_or_else(|| fail("sous-tâche"))?;
    let checked_at = crate::tasks_contracts::task_stamp();
    let crumb = stored_task(store, courses, "mie")
        .await?
        .ok_or_else(|| fail("sous-tâche"))?;
    store
        .complete_tasks(
            created.id,
            &titled("pain", "Pain demain").completed_at(checked_at),
            &[StoredTask {
                task: crumb.task.completed_at(checked_at),
                ..crumb
            }],
        )
        .await
        .map_err(|e| fail(&e.to_string()))?;
    let checked = local_of(store, courses, "pain")
        .await?
        .ok_or_else(|| fail("tâche cochée"))?;
    assert!(checked.revision > advanced.revision, "tâche cochée");
    let crumb_checked = local_of(store, courses, "mie")
        .await?
        .ok_or_else(|| fail("sous-tâche cochée"))?;
    assert!(
        crumb_checked.revision > advanced_crumb.revision,
        "sous-tâche cochée"
    );
    for uid in ["pain-fait", "mie"] {
        let id = stored_task(store, courses, uid)
            .await?
            .ok_or_else(|| fail(uid))?
            .id;
        store
            .delete_task(id)
            .await
            .map_err(|e| fail(&e.to_string()))?;
    }

    // Reprise d'une nouvelle tâche du serveur : créée et reliée.
    let lait = entry("/cal/courses/lait.ics", "\"1\"");
    assert!(
        store
            .pull_task(courses, &titled("lait", "Lait"), None, &lait)
            .await?
    );
    let pulled = local_of(store, courses, "lait")
        .await?
        .ok_or_else(|| fail("tâche reprise"))?;
    let link = resource_of(store, courses, "/cal/courses/lait.ics")
        .await?
        .ok_or_else(|| fail("ressource reprise"))?;
    assert_eq!(link.state, ResourceState::Linked);
    assert_eq!(link.uid.as_deref(), Some("lait"));
    assert_eq!(link.synced_revision, pulled.revision);
    // Une sous-tâche reprise garde sa parente.
    let mut input = TaskInput::new("lait-bio");
    input.title = "Lait bio".to_owned();
    input.parent = Some("lait".to_owned());
    let child = Task::new(input, &FakeTimeZones).map_err(|_| fail("sous-tâche"))?;
    store
        .pull_task(
            courses,
            &child,
            None,
            &entry("/cal/courses/lait-bio.ics", "\"1\""),
        )
        .await?;
    let pulled_child = local_of(store, courses, "lait-bio")
        .await?
        .ok_or_else(|| fail("sous-tâche reprise"))?;
    assert_eq!(pulled_child.object.parent(), Some("lait"));
    // Une tâche reprise est classée comme une tâche saisie ici.
    let mut input = TaskInput::new("urgent");
    input.title = "Urgent".to_owned();
    input.priority = norelly_domain::tasks::priority::TaskPriority::new(1);
    let urgent = Task::new(input, &FakeTimeZones).map_err(|_| fail("tâche prioritaire"))?;
    store
        .pull_task(
            courses,
            &urgent,
            None,
            &entry("/cal/courses/urgent.ics", "\"1\""),
        )
        .await?;
    let first = store
        .tasks(
            courses,
            &crate::tasks_contracts::view(
                norelly_domain::tasks::page::TaskFilter::Open,
                norelly_domain::tasks::page::TaskOrder::Priority,
            ),
            None,
            norelly_domain::tasks::page::TaskPageSize::new(1),
        )
        .await?;
    assert_eq!(
        first.tasks.first().map(|t| t.task.uid()),
        Some("urgent"),
        "tâche prioritaire reprise du serveur en tête"
    );
    // Déjà là : une création n'écrase rien.
    assert!(
        !store
            .pull_task(courses, &titled("lait", "Autre"), None, &lait)
            .await?
    );
    // Révision attendue dépassée : rien n'est écrit.
    let lait2 = entry("/cal/courses/lait.ics", "\"2\"");
    assert!(
        !store
            .pull_task(
                courses,
                &titled("lait", "Lait demi-écrémé"),
                Some(pulled.revision + 1),
                &lait2
            )
            .await?
    );
    assert!(
        store
            .pull_task(
                courses,
                &titled("lait", "Lait demi-écrémé"),
                Some(pulled.revision),
                &lait2
            )
            .await?
    );
    let updated = local_of(store, courses, "lait")
        .await?
        .ok_or_else(|| fail("tâche remplacée"))?;
    assert_eq!(updated.object, titled("lait", "Lait demi-écrémé"));
    assert_eq!(
        resource_of(store, courses, "/cal/courses/lait.ics")
            .await?
            .map(|l| (l.etag, l.synced_revision)),
        Some((lait2.etag.clone(), updated.revision))
    );

    // Une ressource reliée à une tâche absente n'est reliée à rien.
    store
        .save_task_resource(
            courses,
            &ResourceLink {
                href: Href::parse("/cal/courses/absente.ics").unwrap_or_else(|e| panic!("{e}")),
                etag: lait.etag.clone(),
                uid: Some("absente".into()),
                state: ResourceState::Linked,
                synced_revision: 1,
            },
        )
        .await?;
    assert_eq!(
        resource_of(store, courses, "/cal/courses/absente.ics")
            .await?
            .map(|l| l.state),
        Some(ResourceState::Ignored)
    );
    store
        .forget_task_resource(
            courses,
            &Href::parse("/cal/courses/absente.ics").unwrap_or_else(|e| panic!("{e}")),
        )
        .await?;
    assert_eq!(
        resource_of(store, courses, "/cal/courses/absente.ics").await?,
        None
    );

    // Supprimer ici une tâche reliée date sa ressource.
    store
        .save_task_resource(
            courses,
            &ResourceLink {
                href: Href::parse("/cal/courses/pain.ics").unwrap_or_else(|e| panic!("{e}")),
                etag: lait.etag.clone(),
                uid: Some("pain".into()),
                state: ResourceState::Linked,
                synced_revision: second.revision,
            },
        )
        .await?;
    let t1 = fake_clock();
    let pain = stored_task(store, courses, "pain")
        .await?
        .ok_or_else(|| fail("tâche pain"))?;
    store
        .delete_task(pain.id)
        .await
        .map_err(|e| fail(&e.to_string()))?;
    match resource_of(store, courses, "/cal/courses/pain.ics")
        .await?
        .map(|l| l.state)
    {
        Some(ResourceState::Deleted { at }) => assert!(at >= t1, "{at}"),
        other => panic!("ressource d'une tâche supprimée : {other:?}"),
    }

    // Suppression reprise du serveur : seulement à la révision attendue,
    // ressource oubliée sans être datée.
    let lait_now = local_of(store, courses, "lait")
        .await?
        .ok_or_else(|| fail("lait"))?;
    let href = lait2.href.clone();
    assert!(
        !store
            .remove_pulled_task(courses, "lait", lait_now.revision + 1, &href)
            .await?
    );
    assert!(
        store
            .remove_pulled_task(courses, "lait", lait_now.revision, &href)
            .await?
    );
    assert_eq!(local_of(store, courses, "lait").await?, None);
    assert_eq!(
        resource_of(store, courses, "/cal/courses/lait.ics").await?,
        None
    );
    assert!(
        !store
            .remove_pulled_task(courses, "lait", lait_now.revision, &href)
            .await?
    );

    // Liste reliée en lecture seule : seule la synchronisation l'écrit.
    let refused = Err(TaskStoreError::ReadOnlyList);
    assert_eq!(
        store
            .create_task(lecture, &titled("journal", "Journal"))
            .await,
        refused.clone().map(|()| unreachable_task())
    );
    store
        .pull_task(
            lecture,
            &titled("roman", "Roman"),
            None,
            &entry("/cal/lecture/roman.ics", "\"1\""),
        )
        .await?;
    let roman = stored_task(store, lecture, "roman")
        .await?
        .ok_or_else(|| fail("tâche reprise dans une liste en lecture seule"))?;
    assert_eq!(
        store
            .replace_task(roman.id, &titled("roman", "Autre"))
            .await,
        refused
    );
    assert_eq!(
        store.delete_task(roman.id).await,
        refused.clone().map(|()| false)
    );
    assert_eq!(
        store.delete_tasks(&[roman.id]).await,
        refused.clone().map(|()| 0)
    );
    assert_eq!(
        store
            .import_tasks(lecture, &[titled("essai", "Essai")], &[])
            .await,
        refused
    );
    assert_eq!(
        store
            .advance_task(
                roman.id,
                &titled("roman", "Roman"),
                &titled("roman-2", "Roman"),
                &[]
            )
            .await
            .map(|_| ()),
        refused
    );
    assert_eq!(
        store
            .complete_tasks(roman.id, &titled("roman", "Roman"), &[])
            .await,
        refused
    );
    assert_eq!(
        stored_task(store, lecture, "roman").await?.map(|t| t.task),
        Some(titled("roman", "Roman"))
    );
    let summaries = store.task_lists().await?;
    assert!(
        summaries
            .iter()
            .any(|s| s.stored.id == lecture && s.read_only)
    );
    assert!(
        summaries
            .iter()
            .any(|s| s.stored.id == courses && !s.read_only)
    );

    // Supprimer une liste reliée oublie son lien.
    store
        .delete_task_list(lecture)
        .await
        .map_err(|e| fail(&e.to_string()))?;
    assert_eq!(store.remote_task_lists(account).await?.len(), 1);

    // Tâche reprise du serveur, nouvelle puis modifiée : dans l'agenda au
    // jour de son échéance.
    let due_on = |day: u8| {
        let mut input = titled("beurre", "Beurre").input().clone();
        input.due = Some(EventTime::Date(
            Date::new(2025, 6, day).unwrap_or_else(|e| panic!("{e}")),
        ));
        Task::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"))
    };
    let on = |day: u8| {
        let day = Date::new(2025, 6, day).unwrap_or_else(|e| panic!("{e}"));
        DueDays::new(day, day).unwrap_or_else(|| panic!("jours"))
    };
    let uids = |found: Vec<StoredTask>| -> Vec<String> {
        found.iter().map(|s| s.task.uid().to_owned()).collect()
    };
    let beurre = entry("/cal/courses/beurre.ics", "\"1\"");
    assert!(store.pull_task(courses, &due_on(10), None, &beurre).await?);
    assert_eq!(
        uids(store.tasks_due(on(10), DueScope::All, None).await?.tasks),
        ["beurre"]
    );
    let revision = local_of(store, courses, "beurre")
        .await?
        .ok_or_else(|| fail("tâche reprise"))?
        .revision;
    let beurre = entry("/cal/courses/beurre.ics", "\"2\"");
    assert!(
        store
            .pull_task(courses, &due_on(12), Some(revision), &beurre)
            .await?
    );
    assert_eq!(
        uids(store.tasks_due(on(12), DueScope::All, None).await?.tasks),
        ["beurre"]
    );
    assert!(
        store
            .tasks_due(on(10), DueScope::All, None)
            .await?
            .tasks
            .is_empty()
    );

    // Délier : liens oubliés, listes et tâches gardées.
    store
        .create_task(courses, &titled("oeufs", "Œufs"))
        .await
        .map_err(|e| fail(&e.to_string()))?;
    store.unlink_task_lists(account).await?;
    assert!(store.remote_task_lists(account).await?.is_empty());
    assert!(
        store
            .task_lists()
            .await?
            .iter()
            .any(|s| s.stored.id == courses)
    );
    assert!(stored_task(store, courses, "oeufs").await?.is_some());
    assert!(store.task_resources(courses).await?.is_empty());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn le_faux_suivi_respecte_le_contrat() -> Result<(), CalendarSyncStoreError> {
        let store = InMemoryTaskStore::default();
        store
            .create_task_list(&named("Mes tâches"), true)
            .await
            .map_err(|e| fail(&e.to_string()))?;
        let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
        let other = AccountId::new(2).unwrap_or_else(|e| panic!("{e}"));
        task_sync_store_contract(&store, account, other).await
    }
}

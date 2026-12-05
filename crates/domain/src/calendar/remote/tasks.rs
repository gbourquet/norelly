//! Listes de tâches d'un agenda en ligne (ADR-019, complément du
//! 2026-12-04) : les collections CalDAV qui acceptent les `VTODO` sont
//! proposées comme listes de tâches, chacune reliée à une nouvelle liste
//! de tâches locale, et synchronisées par le même plan que les agendas
//! ([`super::plan_sync`], [`super::guard_actions`]).

use std::collections::HashSet;

use super::{
    CalDavService, CollectionState, DavUrl, FetchedResource, LinkChoiceError, MAX_OBJECT_BYTES,
    MAX_REMOTE_CALENDARS, ProposedCalendar, RemoteCalendar, RemoteObjectData, RemoteResource,
    SyncObject, chosen_calendars, last_modified,
};
use crate::calendar::codec::DecodedCalendar;
use crate::calendar::event::OpaqueProperties;
use crate::tasks::list::{
    MAX_TASK_LIST_NAME_CHARS, StoredTaskList, TaskList, TaskListId, TaskListName,
};
use crate::tasks::task::Task;

#[cfg(test)]
mod tests;

impl SyncObject for Task {
    fn sync_uid(&self) -> &str {
        self.uid()
    }

    fn same_content(&self, other: &Self) -> bool {
        same_task(self, other)
    }
}

/// Une collection accepte les tâches : ensemble des composants annoncé
/// et qui contient `VTODO`. Sans ensemble annoncé, la collection n'est
/// proposée que comme agenda.
#[must_use]
pub fn accepts_tasks(components: Option<&[String]>) -> bool {
    components.is_some_and(|set| set.iter().any(|c| c.trim().eq_ignore_ascii_case("VTODO")))
}

/// Listes de tâches proposées : les collections qui acceptent les tâches,
/// sans doublon, au plus [`super::MAX_REMOTE_CALENDARS`].
#[must_use]
pub fn proposed_task_lists(service: &CalDavService) -> Vec<RemoteCalendar> {
    let mut seen = HashSet::new();
    service
        .calendars
        .iter()
        .filter(|c| c.tasks && seen.insert(c.url.collection()))
        .take(MAX_REMOTE_CALENDARS)
        .cloned()
        .collect()
}

/// Agendas et listes de tâches choisis par l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenCollections {
    pub calendars: Vec<ProposedCalendar>,
    pub task_lists: Vec<RemoteCalendar>,
}

/// Agendas (`chosen_calendars`, [`super::chosen_calendars`]) et listes de
/// tâches (`chosen_lists`) choisis par leur adresse parmi ceux de la
/// dernière découverte : une adresse qui n'en est pas une est refusée ;
/// on peut ne choisir que des listes, ou que des agendas, mais pas rien.
pub fn chosen_collections(
    proposed_calendars: &[ProposedCalendar],
    proposed_lists: &[RemoteCalendar],
    chosen_calendars_raw: &[String],
    chosen_lists: &[String],
) -> Result<ChosenCollections, LinkChoiceError> {
    let mut wanted = HashSet::new();
    for raw in chosen_lists {
        let found = proposed_lists
            .iter()
            .position(|p| p.url.to_string() == *raw)
            .ok_or(LinkChoiceError::NotProposed)?;
        wanted.insert(found);
    }
    let task_lists: Vec<RemoteCalendar> = proposed_lists
        .iter()
        .enumerate()
        .filter(|(i, _)| wanted.contains(i))
        .map(|(_, p)| p.clone())
        .collect();
    let calendars = if chosen_calendars_raw.is_empty() && !task_lists.is_empty() {
        Vec::new()
    } else {
        chosen_calendars(proposed_calendars, chosen_calendars_raw)?
    };
    Ok(ChosenCollections {
        calendars,
        task_lists,
    })
}

/// Liste du serveur et la nouvelle liste locale qui la reflète.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedTaskListLink {
    pub remote: RemoteCalendar,
    pub list: TaskList,
}

/// Nouvelles listes locales des listes `chosen` : nommées comme sur le
/// serveur (`fallback` sans nom), suivi d'un numéro si le nom est déjà
/// pris parmi `existing` ou les listes précédentes.
#[must_use]
pub fn plan_task_list_links(
    chosen: &[RemoteCalendar],
    existing: &[StoredTaskList],
    fallback: &TaskListName,
) -> Vec<PlannedTaskListLink> {
    let mut taken: HashSet<String> = existing
        .iter()
        .map(|s| s.list.name.as_str().to_lowercase())
        .collect();
    chosen
        .iter()
        .map(|remote| {
            let short: String = remote.name.chars().take(MAX_TASK_LIST_NAME_CHARS).collect();
            let base = TaskListName::new(&short).unwrap_or_else(|_| fallback.clone());
            PlannedTaskListLink {
                remote: remote.clone(),
                list: TaskList {
                    name: free_list_name(&base, &mut taken),
                },
            }
        })
        .collect()
}

/// `base`, ou `base 2`, `base 3`… : le premier nom libre parmi `taken`
/// (casse indifférente), retenu.
fn free_list_name(base: &TaskListName, taken: &mut HashSet<String>) -> TaskListName {
    let mut candidate = base.clone();
    let mut n = 1usize;
    while taken.contains(&candidate.as_str().to_lowercase()) {
        n += 1;
        let suffix = format!(" {n}");
        let head: String = base
            .as_str()
            .chars()
            .take(MAX_TASK_LIST_NAME_CHARS.saturating_sub(suffix.chars().count()))
            .collect();
        candidate = TaskListName::new(&format!("{}{suffix}", head.trim_end()))
            .unwrap_or_else(|_| base.clone());
    }
    taken.insert(candidate.as_str().to_lowercase());
    candidate
}

/// Liste de tâches locale reliée à une liste du serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTaskListLink {
    pub list: TaskListId,
    pub url: DavUrl,
    pub writable: bool,
    pub supports_sync: bool,
    /// État à la dernière synchronisation réussie.
    pub state: CollectionState,
}

/// La liste `list` est reliée (parmi `links`) à une liste du serveur sans
/// droit d'écriture.
#[must_use]
pub fn is_task_list_read_only(list: TaskListId, links: &[RemoteTaskListLink]) -> bool {
    links.iter().any(|link| link.list == list && !link.writable)
}

/// Ressource téléchargée `data`, lue par le décodeur (`decoded`) : reprise
/// dans une liste seulement si elle porte une seule tâche, sans événement
/// ni méthode iTIP ni élément écarté, et tient sous
/// [`super::MAX_OBJECT_BYTES`]. Un événement, lu ou écarté, la marque
/// ([`FetchedResource::foreign_part`]) : la reprendre la ferait réécrire
/// sans son événement.
#[must_use]
pub fn read_task_resource(
    data: &RemoteObjectData,
    decoded: Option<DecodedCalendar>,
) -> FetchedResource<Task> {
    let foreign_part = decoded
        .as_ref()
        .is_some_and(|d| !d.objects.is_empty() || d.skipped > 0);
    let object = decoded
        .filter(|d| {
            data.data.len() <= MAX_OBJECT_BYTES
                && !foreign_part
                && d.method.is_none()
                && d.tasks.skipped == 0
                && d.tasks.tasks.len() == 1
        })
        .and_then(|d| d.tasks.tasks.into_iter().next());
    FetchedResource {
        entry: RemoteResource {
            href: data.href.clone(),
            etag: data.etag.clone(),
        },
        object,
        last_modified: last_modified(&data.data),
        foreign_part,
    }
}

/// Tâche du serveur `remote` telle qu'écrite ici, à la place de `local`
/// s'il y en a une : le lien vers un mail, propre au poste, n'est jamais
/// repris du serveur ; celui de la tâche d'ici est gardé.
#[must_use]
pub fn pulled_task(remote: &Task, local: Option<&Task>) -> Task {
    remote.with_mail_link(local.and_then(|l| l.input().mail_link.clone()))
}

/// Deux tâches de même contenu : horodatage (`DTSTAMP`) et date de
/// modification (`LAST-MODIFIED`), réécrits à chaque envoi, et lien vers
/// un mail, propre au poste, mis à part.
#[must_use]
pub fn same_task(a: &Task, b: &Task) -> bool {
    let comparable = |t: &Task| {
        let mut input = t.input().clone();
        input.mail_link = None;
        input.extra = OpaqueProperties::default();
        input
    };
    comparable(a) == comparable(b)
        && without_stamps(a.input().extra.as_str()) == without_stamps(b.input().extra.as_str())
}

/// Lignes de propriétés inconnues, sans `DTSTAMP` ni `LAST-MODIFIED`.
fn without_stamps(extra: &str) -> Vec<&str> {
    extra
        .split_inclusive('\n')
        .filter(|line| {
            let name = line.split([':', ';']).next().unwrap_or_default().trim();
            !name.eq_ignore_ascii_case("DTSTAMP") && !name.eq_ignore_ascii_case("LAST-MODIFIED")
        })
        .collect()
}

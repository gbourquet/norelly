//! Sous-tâches : une tâche désigne sa tâche parente par son `UID`
//! (`RELATED-TO;RELTYPE=PARENT`, RFC 5545 § 3.8.4.5), dans la même liste.
//!
//! Le plan d'une liste ([`TaskOutline`]) se tire des liens de ses tâches
//! ([`TaskLink`]) :
//! - un seul niveau de sous-tâches est affiché : les niveaux plus profonds
//!   reçus d'un fichier ou d'un serveur sont gardés tels quels, et
//!   affichés à plat sous la tâche du premier niveau dont ils descendent ;
//! - une tâche dont la parente est absente de la liste (supprimée, pas
//!   reçue, ou dans une autre liste) s'affiche au premier niveau ;
//! - une boucle (A parente de B, B parente de A, fichier ou serveur
//!   hostile) est rompue : la tâche de la boucle ajoutée la première
//!   s'affiche au premier niveau, les autres en descendent. Le lien reçu
//!   n'est pas modifié, seul l'affichage le rompt.
//!
//! Cocher une tâche propose de cocher aussi ses sous-tâches, sauf une tâche
//! répétée, dont les sous-tâches sont remises à faire quand elle avance
//! ([`super::repeat::subtasks_on_completion`]) ; supprimer une
//! tâche supprime ses sous-tâches, à tous les niveaux
//! ([`TaskOutline::descendants`]).

use std::collections::HashMap;

use super::edit::{TaskDraft, new_task};
use super::page::{
    StoredTask, TaskCursor, TaskDueKey, TaskId, TaskPageSize, TaskSortKey, TaskView,
};
use super::priority::priority_rank;
use super::task::{Task, TaskError};
use crate::ports::TimeZones;

/// Lien d'une tâche enregistrée vers sa parente, de quoi tracer le plan
/// d'une liste sans relire les tâches entières, avec de quoi filtrer et
/// trier ses tâches du premier niveau.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskLink {
    pub id: TaskId,
    pub uid: String,
    /// `UID` de la tâche parente.
    pub parent: Option<String>,
    /// Faite ([`Task::is_done`]).
    pub done: bool,
    /// Rang de priorité ([`priority_rank`]).
    pub rank: i64,
    /// Échéance ([`TaskDueKey`]).
    pub due: TaskDueKey,
}

impl TaskLink {
    /// Lien de la tâche `stored`, l'échéance résolue par `zones`.
    #[must_use]
    pub fn of(stored: &StoredTask, zones: &impl TimeZones) -> Self {
        Self {
            id: stored.id,
            uid: stored.task.uid().to_owned(),
            parent: stored.task.parent().map(str::to_owned),
            done: stored.task.is_done(),
            rank: priority_rank(stored.task.input().priority),
            due: TaskDueKey::of(&stored.task, zones),
        }
    }
}

/// Avancement d'une tâche : sous-tâches faites sur leur nombre (« 2 sur
/// 5 »).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubtaskProgress {
    pub done: usize,
    pub total: usize,
}

/// Sous-tâches montrées au plus sous une tâche du premier niveau : un
/// fichier ou un serveur hostile peut en apporter des dizaines de
/// milliers, l'écran n'en reçoit que les premières (par ordre d'ajout) et
/// le nombre des autres.
pub const MAX_SUBTASKS_SHOWN: usize = 200;

/// Sous-tâches montrées au plus dans toute une page, toutes tâches du
/// premier niveau confondues : avec [`MAX_TASK_PAGE`](super::page::MAX_TASK_PAGE)
/// tâches, titres et notes au plus long, ce qu'une page envoie à l'écran
/// reste de quelques mégaoctets.
pub const MAX_PAGE_SUBTASKS_SHOWN: usize = 1000;

/// Sous-tâche montrée et le nombre de sous-tâches qu'elle emporte si elle
/// est supprimée (niveaux plus profonds, affichés à plat).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownSubtask {
    pub id: TaskId,
    pub below: usize,
}

/// Sous-tâches d'une tâche du premier niveau, à plat : les
/// [`MAX_SUBTASKS_SHOWN`] premières par ordre d'ajout, le nombre des
/// autres (`hidden`), et l'avancement calculé sur toutes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubtaskGroup {
    pub progress: SubtaskProgress,
    pub shown: Vec<ShownSubtask>,
    pub hidden: usize,
}

/// Tâches du premier niveau d'une page, et où reprendre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopLevelPage {
    pub ids: Vec<TaskId>,
    pub next: Option<TaskCursor>,
}

/// Plan d'une liste de tâches.
#[derive(Debug, Clone, Default)]
pub struct TaskOutline {
    /// Faite, par tâche.
    done: HashMap<TaskId, bool>,
    /// Rang de priorité et échéance, par tâche.
    keys: HashMap<TaskId, (i64, TaskDueKey)>,
    /// Parente affichée, par tâche (boucles rompues).
    parent: HashMap<TaskId, TaskId>,
    /// Filles, par tâche, par ordre d'ajout.
    children: HashMap<TaskId, Vec<TaskId>>,
    /// Tâches par ordre d'ajout.
    order: Vec<TaskId>,
}

/// État d'une tâche pendant la recherche des boucles.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Walk {
    OnPath,
    Settled,
}

impl TaskOutline {
    /// Plan des tâches `links` d'une même liste. Un `UID` en double (base
    /// modifiée à la main) désigne la tâche ajoutée la première.
    #[must_use]
    pub fn new(mut links: Vec<TaskLink>) -> Self {
        links.sort_by_key(|link| link.id);
        let mut by_uid: HashMap<&str, TaskId> = HashMap::new();
        for link in &links {
            by_uid.entry(link.uid.as_str()).or_insert(link.id);
        }
        let mut parent: HashMap<TaskId, TaskId> = links
            .iter()
            .filter_map(|link| {
                let found = by_uid.get(link.parent.as_deref()?)?;
                (*found != link.id).then_some((link.id, *found))
            })
            .collect();
        break_cycles(&links, &mut parent);
        let mut children: HashMap<TaskId, Vec<TaskId>> = HashMap::new();
        for link in &links {
            if let Some(up) = parent.get(&link.id) {
                children.entry(*up).or_default().push(link.id);
            }
        }
        Self {
            done: links.iter().map(|link| (link.id, link.done)).collect(),
            keys: links
                .iter()
                .map(|link| (link.id, (link.rank, link.due)))
                .collect(),
            parent,
            children,
            order: links.iter().map(|link| link.id).collect(),
        }
    }

    /// Parente affichée de la tâche `id` (boucles rompues, parente absente
    /// ignorée).
    #[must_use]
    pub fn parent(&self, id: TaskId) -> Option<TaskId> {
        self.parent.get(&id).copied()
    }

    /// Tâche du premier niveau sous laquelle s'affiche `id` (elle-même au
    /// premier niveau) ; `None` pour une tâche inconnue.
    #[must_use]
    pub fn root(&self, id: TaskId) -> Option<TaskId> {
        if !self.done.contains_key(&id) {
            return None;
        }
        let mut current = id;
        // Sans boucle (rompues à la construction), la remontée s'arrête ;
        // la borne n'est qu'une garde.
        for _ in 0..=self.order.len() {
            match self.parent(current) {
                Some(up) => current = up,
                None => break,
            }
        }
        Some(current)
    }

    /// Sous-tâches de `id`, à tous les niveaux, par ordre d'ajout.
    #[must_use]
    pub fn descendants(&self, id: TaskId) -> Vec<TaskId> {
        let mut found = Vec::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(children) = self.children.get(&current) {
                found.extend(children.iter().copied());
                stack.extend(children.iter().copied());
            }
        }
        found.sort_unstable();
        found
    }

    /// Avancement de `id` : ses sous-tâches faites sur leur nombre.
    #[must_use]
    pub fn progress(&self, id: TaskId) -> SubtaskProgress {
        let below = self.descendants(id);
        SubtaskProgress {
            done: below.iter().filter(|child| self.is_done(**child)).count(),
            total: below.len(),
        }
    }

    /// Sous-tâches de `id` à montrer, avec ce que chacune emporte, et
    /// son avancement. Une seule passe sur ses sous-tâches : chacune est
    /// visitée une fois, et ce qu'elle emporte se cumule du bas vers le
    /// haut.
    #[must_use]
    pub fn group(&self, id: TaskId) -> SubtaskGroup {
        // Parcours en profondeur : une parente vient avant ses filles, le
        // parcours à rebours traite donc les filles d'abord.
        let mut visit = Vec::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(children) = self.children.get(&current) {
                visit.extend(children.iter().copied());
                stack.extend(children.iter().copied());
            }
        }
        let mut below: HashMap<TaskId, usize> = HashMap::with_capacity(visit.len());
        for sub in visit.iter().rev() {
            let count = self.children.get(sub).map_or(0, |children| {
                children
                    .iter()
                    .map(|child| 1 + below.get(child).copied().unwrap_or(0))
                    .sum()
            });
            below.insert(*sub, count);
        }
        let progress = SubtaskProgress {
            done: visit.iter().filter(|sub| self.is_done(**sub)).count(),
            total: visit.len(),
        };
        visit.sort_unstable();
        let hidden = visit.len().saturating_sub(MAX_SUBTASKS_SHOWN);
        visit.truncate(MAX_SUBTASKS_SHOWN);
        SubtaskGroup {
            progress,
            shown: visit
                .into_iter()
                .map(|sub| ShownSubtask {
                    id: sub,
                    below: below.get(&sub).copied().unwrap_or(0),
                })
                .collect(),
            hidden,
        }
    }

    /// Sous-tâches à montrer sous chacune des tâches `ids` d'une page
    /// ([`Self::group`]), dans l'ordre de la page, sur un budget de
    /// [`MAX_PAGE_SUBTASKS_SHOWN`] pour toute la page : au-delà, les
    /// suivantes sont comptées dans `hidden` ; l'avancement reste calculé
    /// sur toutes.
    #[must_use]
    pub fn page_groups(&self, ids: &[TaskId]) -> Vec<SubtaskGroup> {
        let mut left = MAX_PAGE_SUBTASKS_SHOWN;
        ids.iter()
            .map(|id| {
                let mut group = self.group(*id);
                let keep = group.shown.len().min(left);
                group.hidden += group.shown.len() - keep;
                group.shown.truncate(keep);
                left -= keep;
                group
            })
            .collect()
    }

    fn is_done(&self, id: TaskId) -> bool {
        self.done.get(&id).copied().unwrap_or(false)
    }

    /// Page des tâches du premier niveau que lit `view` (filtre et ordre,
    /// mêmes règles que [`TaskView::page_of`]), après `after` ; une tâche
    /// à faire ou faite quel que soit l'état de ses sous-tâches.
    #[must_use]
    pub fn top_level_page(
        &self,
        view: &TaskView,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> TopLevelPage {
        let mut keyed: Vec<(TaskSortKey, TaskId)> = self
            .order
            .iter()
            .copied()
            .filter(|id| !self.parent.contains_key(id))
            .filter_map(|id| {
                let (rank, due) = self.keys.get(&id).copied()?;
                view.filter
                    .keeps(self.is_done(id), due, &view.now)
                    .then(|| (view.order.key_of(rank, due, &view.now), id))
            })
            .filter(|entry| after.is_none_or(|cursor| *entry > (cursor.key(), cursor.last())))
            .collect();
        keyed.sort_unstable();
        let more = keyed.len() > size.get();
        keyed.truncate(size.get());
        let next = more
            .then(|| keyed.last().map(|(key, id)| TaskCursor::after(*key, *id)))
            .flatten();
        TopLevelPage {
            ids: keyed.into_iter().map(|(_, id)| id).collect(),
            next,
        }
    }
}

/// Rompt chaque boucle de `parent` : la tâche de la boucle ajoutée la
/// première (plus petit identifiant) perd sa parente. Chaque tâche n'est
/// parcourue qu'une fois.
fn break_cycles(links: &[TaskLink], parent: &mut HashMap<TaskId, TaskId>) {
    let mut state: HashMap<TaskId, Walk> = HashMap::new();
    for link in links {
        let mut path = Vec::new();
        let mut current = Some(link.id);
        while let Some(id) = current {
            match state.get(&id) {
                Some(Walk::Settled) => break,
                Some(Walk::OnPath) => {
                    // Boucle : de la première visite de `id` à la fin du
                    // chemin.
                    let start = path.iter().position(|seen| *seen == id).unwrap_or(0);
                    if let Some(first) = path.get(start..).and_then(|cycle| cycle.iter().min()) {
                        parent.remove(first);
                    }
                    break;
                }
                None => {
                    state.insert(id, Walk::OnPath);
                    path.push(id);
                    current = parent.get(&id).copied();
                }
            }
        }
        for id in path {
            state.insert(id, Walk::Settled);
        }
    }
}

/// Nouvelle sous-tâche `uid` de `parent`, à faire, tirée du brouillon
/// (mêmes règles que [`new_task`]).
pub fn new_subtask(
    uid: &str,
    draft: TaskDraft,
    parent: &Task,
    zones: &impl TimeZones,
) -> Result<Task, TaskError> {
    let mut input = new_task(uid, draft, zones)?.into_input();
    input.parent = Some(parent.uid().to_owned());
    Task::new(input, zones)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

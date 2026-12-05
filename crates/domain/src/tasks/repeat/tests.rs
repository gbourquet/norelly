use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::calendar::event::OpaqueProperties;
use crate::calendar::event::tests::ZoneTable;
use crate::calendar::expansion::{Expansion, Occurrence, OccurrenceSource};
use crate::calendar::recurrence::{Frequency, RecurrenceRuleInput, WeekdayNum};
use crate::calendar::repeat::{RepeatEnd, RepeatFrequency, SimpleRepeat};
use crate::calendar::time::{Date, DateTime, Time, Weekday};
use crate::tasks::import::next_sequence;
use crate::tasks::list::TaskListId;
use crate::tasks::page::{StoredTask, TaskId};
use crate::tasks::task::TaskInput;

/// Développement d'essai : les échéances `slots` (de la forme de
/// l'échéance de la tâche), chacune durant `span` secondes (un jour pour
/// une journée entière, comme le vrai calcul) ; compte ses appels.
struct Slots {
    slots: Vec<EventTime>,
    span: i64,
    calls: AtomicUsize,
}

impl Slots {
    fn new(slots: Vec<EventTime>, span: i64) -> Self {
        Self {
            slots,
            span,
            calls: AtomicUsize::new(0),
        }
    }
}

fn utc() -> TimeZoneId {
    TimeZoneId::utc()
}

fn instant(time: &EventTime) -> Instant {
    time.instant(&utc(), &ZoneTable).unwrap()
}

impl RecurrenceExpander for Slots {
    fn expand(
        &self,
        _object: &CalendarObject,
        range: ExpansionRange,
        limit: OccurrenceLimit,
        _floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let occurrences = self
            .slots
            .iter()
            .map(|slot| {
                let start = instant(slot);
                (slot, start, start.checked_add(self.span).unwrap())
            })
            .filter(|(_, start, end)| range.overlaps(*start, *end))
            .map(|(slot, start, end)| Occurrence {
                recurrence_id: Some(slot.clone()),
                start,
                end,
                source: OccurrenceSource::Master,
            })
            .collect();
        Ok(Expansion::bounded(occurrences, limit))
    }
}

/// Développement qui échoue.
struct Broken(ExpansionError);

impl RecurrenceExpander for Broken {
    fn expand(
        &self,
        _object: &CalendarObject,
        _range: ExpansionRange,
        _limit: OccurrenceLimit,
        _floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError> {
        Err(self.0)
    }
}

fn day(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap()
}

fn on(d: Date) -> EventTime {
    EventTime::Date(d)
}

fn paris(d: Date, h: u8) -> EventTime {
    EventTime::Zoned {
        local: DateTime::new(d, Time::new(h, 0, 0).unwrap()),
        zone: TimeZoneId::new("Europe/Paris").unwrap(),
    }
}

fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(seconds).unwrap()
}

fn rule(edit: impl FnOnce(&mut RecurrenceRuleInput)) -> RecurrenceRule {
    let mut input = RecurrenceRuleInput::new(Frequency::Daily);
    edit(&mut input);
    RecurrenceRule::new(input).unwrap()
}

/// « Sortir les poubelles », échéance `due`, répétée selon `rule`.
fn bins(due: EventTime, rule: Option<RecurrenceRule>) -> Task {
    let mut input = TaskInput::new("poubelles@norelly");
    input.title = "Sortir les poubelles".to_owned();
    input.notes = "Bac jaune".to_owned();
    input.due = Some(due);
    input.rule = rule;
    input.status = Some(TaskStatus::NeedsAction);
    input.extra = OpaqueProperties::new("PRIORITY:1\r\n".to_owned()).unwrap();
    Task::new(input, &ZoneTable).unwrap()
}

fn complete(task: &Task, expander: &impl RecurrenceExpander) -> Result<Completion, TaskError> {
    complete_task(
        task,
        at(1_000),
        "fait@norelly",
        &ZoneTable,
        expander,
        &utc(),
    )
}

fn june(d: u8) -> EventTime {
    on(day(2025, 6, d))
}

#[test]
fn tache_simple_cochee_sans_suivante() {
    let task = bins(june(10), None);
    let expander = Slots::new(vec![june(10), june(11)], SECONDS_PER_DAY);
    assert_eq!(
        complete(&task, &expander).unwrap(),
        Completion {
            done: task.completed_at(at(1_000)),
            next: None,
        }
    );
    assert_eq!(expander.calls.load(Ordering::Relaxed), 0);
}

#[test]
fn tache_repetee_cochee_puis_avancee_a_l_echeance_suivante() {
    let daily = rule(|_| {});
    let task = bins(june(10), Some(daily.clone()));
    let expander = Slots::new(vec![june(10), june(11), june(12)], SECONDS_PER_DAY);
    let completion = complete(&task, &expander).unwrap();

    // L'occurrence faite : nouvel UID, sans règle, à son échéance, faite.
    let done = completion.done.input();
    assert_eq!(done.uid, "fait@norelly");
    assert_eq!(done.rule, None);
    assert_eq!(done.due, Some(june(10)));
    assert_eq!(done.status, Some(TaskStatus::Completed));
    assert_eq!(done.completed, Some(at(1_000)));
    assert_eq!(done.title, "Sortir les poubelles");
    assert_eq!(done.notes, "Bac jaune");
    assert_eq!(done.extra, next_sequence(&task.input().extra));

    // La tâche répétée : même UID et règle, échéance suivante, à faire.
    let next = completion.next.unwrap();
    let next = next.input();
    assert_eq!(next.uid, "poubelles@norelly");
    assert_eq!(next.rule, Some(daily));
    assert_eq!(next.due, Some(june(11)));
    assert_eq!(next.status, Some(TaskStatus::NeedsAction));
    assert_eq!(next.completed, None);
    // Même ressource modifiée ici : sa révision augmente, pour qu'un
    // réimport de l'ancienne version ne l'écrase pas.
    assert_eq!(next.extra, next_sequence(&task.input().extra));
}

#[test]
fn tache_en_cours_avancee_repart_de_zero() {
    let mut input = bins(june(10), Some(rule(|_| {}))).into_input();
    input.status = Some(TaskStatus::InProcess);
    input.percent = crate::tasks::priority::TaskPercent::new(40);
    let task = Task::new(input, &ZoneTable).unwrap();
    let expander = Slots::new(vec![june(10), june(11)], SECONDS_PER_DAY);
    let next = complete(&task, &expander).unwrap().next.unwrap();
    assert_eq!(next.input().status, Some(TaskStatus::NeedsAction));
    assert_eq!(
        next.input().percent,
        None,
        "avancement de l'occurrence faite"
    );
}

#[test]
fn echeance_suivante_de_la_forme_de_l_echeance() {
    let task = bins(paris(day(2025, 6, 10), 9), Some(rule(|_| {})));
    let expander = Slots::new(
        vec![paris(day(2025, 6, 10), 9), paris(day(2025, 6, 11), 9)],
        0,
    );
    let next = complete(&task, &expander).unwrap().next.unwrap();
    assert_eq!(next.input().due, Some(paris(day(2025, 6, 11), 9)));
}

#[test]
fn regle_comptee_perd_une_occurrence_a_chaque_avance() {
    let task = bins(june(10), Some(rule(|r| r.end = RecurrenceEnd::Count(3))));
    let expander = Slots::new(vec![june(10), june(11), june(12)], SECONDS_PER_DAY);
    let next = complete(&task, &expander).unwrap().next.unwrap();
    assert_eq!(
        next.input().rule.as_ref().unwrap().end(),
        &RecurrenceEnd::Count(2)
    );

    // La dernière fois : la tâche elle-même est cochée, sans suivante.
    let last = bins(june(12), Some(rule(|r| r.end = RecurrenceEnd::Count(1))));
    let completion = complete(&last, &expander).unwrap();
    assert_eq!(completion.next, None);
    assert_eq!(completion.done, last.completed_at(at(1_000)));
}

#[test]
fn derniere_occurrence_atteinte_la_tache_reste_faite() {
    let task = bins(
        june(12),
        Some(rule(|r| r.end = RecurrenceEnd::Until(june(12)))),
    );
    let expander = Slots::new(vec![june(10), june(11), june(12)], SECONDS_PER_DAY);
    let completion = complete(&task, &expander).unwrap();
    assert_eq!(completion.next, None);
    assert_eq!(completion.done, task.completed_at(at(1_000)));
    assert_eq!(completion.done.uid(), "poubelles@norelly");
}

#[test]
fn recherche_de_l_echeance_suivante_bornee() {
    let yearly = rule(|r| r.frequency = Frequency::Yearly);
    // Trois ans plus tard : au-delà d'une période, trouvée.
    let task = bins(june(10), Some(yearly.clone()));
    let far = on(day(2028, 6, 10));
    let expander = Slots::new(vec![june(10), far.clone()], SECONDS_PER_DAY);
    assert_eq!(
        complete(&task, &expander)
            .unwrap()
            .next
            .unwrap()
            .input()
            .due,
        Some(far)
    );
    // Trop loin : la série est tenue pour finie, après un nombre borné
    // de périodes.
    let too_far = on(day(2045, 6, 10));
    let expander = Slots::new(vec![june(10), too_far], SECONDS_PER_DAY);
    assert_eq!(complete(&task, &expander).unwrap().next, None);
    assert_eq!(
        expander.calls.load(Ordering::Relaxed),
        usize::try_from(MAX_NEXT_DUE_SEARCH_WINDOWS).unwrap()
    );
}

#[test]
fn tache_deja_faite_reste_faite() {
    let task = bins(june(10), Some(rule(|_| {}))).completed_at(at(5));
    let expander = Slots::new(vec![june(10), june(11)], SECONDS_PER_DAY);
    let completion = complete(&task, &expander).unwrap();
    assert_eq!(completion.done, task);
    assert_eq!(completion.next, None);
}

#[test]
fn developpement_impossible_signale() {
    let task = bins(june(10), Some(rule(|_| {})));
    assert_eq!(
        complete(&task, &Broken(ExpansionError::UnknownTimeZone)),
        Err(TaskError::UnknownTimeZone)
    );
    assert_eq!(
        complete(&task, &Broken(ExpansionError::InvalidSeries)),
        Err(TaskError::InvalidRepeat)
    );
    // UID de la tâche faite refusé.
    let expander = Slots::new(vec![june(10), june(11)], SECONDS_PER_DAY);
    assert_eq!(
        complete_task(&task, at(1_000), " ", &ZoneTable, &expander, &utc()),
        Err(TaskError::NoUid)
    );
}

#[test]
fn repetition_presentee_comme_celle_d_un_evenement() {
    assert_eq!(
        task_repeat_view(&bins(june(10), None), &ZoneTable),
        RepeatView::Never
    );
    // Mardi 10 juin : « chaque semaine le mardi », jusqu'au 31 décembre.
    let weekly = rule(|r| {
        r.frequency = Frequency::Weekly;
        r.by_day = vec![WeekdayNum::every(Weekday::Tuesday)];
        r.end = RecurrenceEnd::Until(on(day(2025, 12, 31)));
    });
    assert_eq!(
        task_repeat_view(&bins(june(10), Some(weekly)), &ZoneTable),
        RepeatView::Simple(SimpleRepeat {
            frequency: RepeatFrequency::Weekly,
            interval: 1,
            weekdays: vec![],
            end: RepeatEnd::OnDate(day(2025, 12, 31)),
        })
    );
    let ranked = rule(|r| {
        r.frequency = Frequency::Monthly;
        r.by_day = vec![WeekdayNum::nth(-1, Weekday::Friday)];
    });
    assert_eq!(
        task_repeat_view(&bins(june(10), Some(ranked)), &ZoneTable),
        RepeatView::Custom {
            frequency: Some(Frequency::Monthly),
            interval: 1,
            end: RepeatEnd::Never,
        }
    );
}

/// Sous-tâche `uid` (identifiant `id`) de « Sortir les poubelles », dans
/// l'état `status`.
fn step(id: i64, uid: &str, status: TaskStatus) -> StoredTask {
    let mut input = TaskInput::new(uid);
    input.title = uid.to_owned();
    input.parent = Some("poubelles@norelly".to_owned());
    input.status = Some(status);
    if status == TaskStatus::Completed {
        input.completed = Some(at(500));
    }
    if status == TaskStatus::InProcess {
        input.percent = crate::tasks::priority::TaskPercent::new(50);
    }
    StoredTask {
        id: TaskId::new(id).unwrap(),
        list: TaskListId::new(1).unwrap(),
        task: Task::new(input, &ZoneTable).unwrap(),
    }
}

fn steps() -> Vec<StoredTask> {
    vec![
        step(2, "trier", TaskStatus::Completed),
        step(3, "rincer", TaskStatus::InProcess),
        step(4, "sortir", TaskStatus::NeedsAction),
    ]
}

fn ids(changed: &[StoredTask]) -> Vec<i64> {
    changed.iter().map(|stored| stored.id.get()).collect()
}

#[test]
fn tache_repetee_avancee_remet_ses_sous_taches_a_faire() {
    let task = bins(june(10), Some(rule(|_| {})));
    let expander = Slots::new(vec![june(10), june(11)], SECONDS_PER_DAY);
    let completion = complete(&task, &expander).unwrap();
    // Même réponse que l'on demande de cocher les sous-tâches ou non : la
    // question n'a pas lieu d'être pour une tâche répétée.
    for with_subtasks in [false, true] {
        let changed = subtasks_on_completion(&completion, steps(), with_subtasks, at(1_000));
        assert_eq!(ids(&changed), vec![2, 3], "seules les entamées changent");
        for sub in &changed {
            let input = sub.task.input();
            assert_eq!(input.status, Some(TaskStatus::NeedsAction));
            assert_eq!(input.completed, None);
            assert_eq!(input.percent, None);
            // Toujours rattachée à la tâche répétée, qui garde son UID.
            assert_eq!(input.parent.as_deref(), Some("poubelles@norelly"));
        }
        // Révision augmentée : une ressource changée pour le serveur.
        assert_eq!(
            changed[0].task.input().extra,
            next_sequence(&steps()[0].task.input().extra)
        );
    }
}

#[test]
fn tache_non_repetee_cochee_avec_ses_sous_taches_sur_demande() {
    let task = bins(june(10), None);
    let completion = complete(&task, &Slots::new(vec![], SECONDS_PER_DAY)).unwrap();
    let changed = subtasks_on_completion(&completion, steps(), true, at(1_000));
    assert_eq!(ids(&changed), vec![3, 4], "celles encore à faire");
    assert_eq!(changed[0].task, steps()[1].task.completed_at(at(1_000)));
    assert!(changed.iter().all(|sub| sub.task.is_done()));
    assert!(subtasks_on_completion(&completion, steps(), false, at(1_000)).is_empty());
}

#[test]
fn derniere_occurrence_cochee_comme_une_tache_non_repetee() {
    let task = bins(
        june(12),
        Some(rule(|r| r.end = RecurrenceEnd::Until(june(12)))),
    );
    let expander = Slots::new(vec![june(12)], SECONDS_PER_DAY);
    let completion = complete(&task, &expander).unwrap();
    assert_eq!(
        ids(&subtasks_on_completion(
            &completion,
            steps(),
            true,
            at(1_000)
        )),
        vec![3, 4]
    );
    assert!(subtasks_on_completion(&completion, steps(), false, at(1_000)).is_empty());
}

-- Version 42 : tâches dans l'agenda et leurs rappels.
--
-- tasks.due_day : jour de l'échéance tel qu'écrit (jours depuis le
-- 1er janvier 1970 : la date, ou le jour de l'heure murale), NULL sans
-- échéance ; de quoi lire les tâches d'une période de l'agenda par un
-- index. Rempli pour les tâches déjà là d'après leur JSON (data.due :
-- {"d": jours}, ou {"f"|"u": secondes}, ou {"z": [secondes, fuseau]}).
ALTER TABLE tasks ADD COLUMN due_day INTEGER;

UPDATE tasks SET due_day = CASE
    WHEN json_type(data, '$.due.d') = 'integer' THEN json_extract(data, '$.due.d')
    WHEN json_type(data, '$.due.f') = 'integer' THEN json_extract(data, '$.due.f') / 86400
    WHEN json_type(data, '$.due.u') = 'integer' THEN json_extract(data, '$.due.u') / 86400
    WHEN json_type(data, '$.due.z[0]') = 'integer' THEN json_extract(data, '$.due.z[0]') / 86400
END
WHERE json_valid(data);

CREATE INDEX tasks_by_due_day ON tasks (due_day) WHERE due_day IS NOT NULL;

-- task_reminders : rappels dus des tâches pas encore acquittés, un par
-- tâche et échéance (secondes Unix), comme calendar_reminders pour les
-- occurrences ; supprimés avec leur tâche. Le dernier passage du
-- planificateur reste calendar_reminder_mark, commun aux deux.
CREATE TABLE task_reminders (
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    uid TEXT NOT NULL,
    due INTEGER NOT NULL,
    fire_at INTEGER NOT NULL,
    snoozed_until INTEGER,
    PRIMARY KEY (task_id, uid, due)
) WITHOUT ROWID;

CREATE INDEX task_reminders_by_fire_at ON task_reminders (fire_at);

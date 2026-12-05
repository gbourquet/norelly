-- Version 40 : tâches (VTODO).
--
-- task_lists : une liste de tâches. Une seule liste par défaut
-- (is_default, « Mes tâches »), créée d'office par l'application et
-- jamais supprimée.
CREATE TABLE task_lists (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1))
);

CREATE UNIQUE INDEX task_lists_one_default ON task_lists (is_default) WHERE is_default = 1;

-- tasks : une tâche, désignée par son identifiant (croissant dans l'ordre
-- d'ajout, jamais repris : AUTOINCREMENT) ; son UID est unique dans sa
-- liste. done vaut 1 pour une tâche faite (Task::is_done du domaine), de
-- quoi lire à part les tâches à faire et les tâches faites. data : la
-- tâche en JSON (titre, notes, échéance, état, fin), revalidée par le
-- domaine à la lecture ; extra : propriétés inconnues, réécrites telles
-- quelles.
CREATE TABLE tasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    list_id INTEGER NOT NULL REFERENCES task_lists (id) ON DELETE CASCADE,
    uid TEXT NOT NULL,
    done INTEGER NOT NULL CHECK (done IN (0, 1)),
    data TEXT NOT NULL,
    extra TEXT NOT NULL DEFAULT '',
    UNIQUE (list_id, uid)
);

CREATE INDEX tasks_by_list ON tasks (list_id, done, id);

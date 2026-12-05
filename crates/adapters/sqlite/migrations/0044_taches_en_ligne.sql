-- Version 44 : listes de tâches d'un agenda en ligne, synchronisées par
-- CalDAV (ADR-019, complément du 2026-12-04).
--
-- tasks.revision et tasks.modified_at : révision (augmentée de 1) et date
-- (secondes Unix) de la dernière écriture d'une tâche, posées par
-- déclencheur quel que soit le chemin d'écriture (saisie, cochée,
-- synchronisation). La révision dit qu'une tâche a changé ici depuis la
-- dernière synchronisation ; la date départage un conflit (la dernière
-- modification gagne). Les tâches d'avant la migration valent 0.
--
-- caldav_task_lists : une liste de tâches locale reliée à une collection
-- du serveur qui accepte les VTODO, oubliée avec la liste locale ou avec
-- l'agenda en ligne du compte (déliaison, suppression du compte) ; la
-- liste et ses tâches restent alors ici. Adresse (collection), droit
-- d'écriture (0 : aucune écriture du poste n'est envoyée), sync-collection
-- annoncé, jeton de synchronisation et étiquette (getctag) de la dernière
-- synchronisation réussie.
--
-- caldav_task_resources : ressources d'une liste du serveur connues depuis
-- la dernière synchronisation, par adresse, comme caldav_resources pour
-- un agenda : task_id renseigné, reliée à cette tâche ; NULL avec
-- deleted_at, sa tâche a été supprimée ici à cette date (déclencheur avant
-- suppression, puis ON DELETE SET NULL) ; NULL sans deleted_at, ressource
-- que la liste ne reprend pas. synced_revision : révision de la tâche à la
-- dernière synchronisation.

ALTER TABLE tasks ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tasks ADD COLUMN modified_at INTEGER NOT NULL DEFAULT 0;

CREATE TRIGGER tasks_modified_on_insert AFTER INSERT ON tasks
BEGIN
    UPDATE tasks
    SET revision = revision + 1, modified_at = unixepoch()
    WHERE id = NEW.id;
END;

CREATE TRIGGER tasks_modified_on_update
AFTER UPDATE OF list_id, uid, done, data, extra, parent_uid ON tasks
BEGIN
    UPDATE tasks
    SET revision = revision + 1, modified_at = unixepoch()
    WHERE id = NEW.id;
END;

CREATE TABLE caldav_task_lists (
    list_id INTEGER PRIMARY KEY REFERENCES task_lists (id) ON DELETE CASCADE,
    account_id INTEGER NOT NULL
        REFERENCES caldav_accounts (account_id) ON DELETE CASCADE,
    url TEXT NOT NULL,
    writable INTEGER NOT NULL CHECK (writable IN (0, 1)),
    supports_sync INTEGER NOT NULL CHECK (supports_sync IN (0, 1)),
    sync_token TEXT,
    ctag TEXT,
    UNIQUE (account_id, url)
) STRICT;

CREATE INDEX caldav_task_lists_by_account ON caldav_task_lists (account_id);

CREATE TABLE caldav_task_resources (
    list_id INTEGER NOT NULL
        REFERENCES caldav_task_lists (list_id) ON DELETE CASCADE,
    href TEXT NOT NULL,
    etag TEXT NOT NULL,
    uid TEXT,
    task_id INTEGER UNIQUE REFERENCES tasks (id) ON DELETE SET NULL,
    deleted_at INTEGER,
    synced_revision INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (list_id, href)
) STRICT;

CREATE TRIGGER caldav_task_resources_task_deleted BEFORE DELETE ON tasks
BEGIN
    UPDATE caldav_task_resources SET deleted_at = unixepoch() WHERE task_id = OLD.id;
END;

-- Version 32 : rappels de l'agenda (ADR-018).
--
-- calendar_reminders : rappels dus pas encore acquittés, un par
-- occurrence (agenda, UID, début de l'occurrence en secondes Unix).
-- fire_at : échéance du rappel (le plus tardif de l'occurrence) ;
-- snoozed_until : fin du report, NULL s'il n'est pas reporté. Supprimés
-- avec leur agenda ; un rappel acquitté est supprimé.
CREATE TABLE calendar_reminders (
    calendar_id INTEGER NOT NULL REFERENCES calendars (id) ON DELETE CASCADE,
    uid TEXT NOT NULL,
    occurrence_start INTEGER NOT NULL,
    fire_at INTEGER NOT NULL,
    snoozed_until INTEGER,
    PRIMARY KEY (calendar_id, uid, occurrence_start)
) WITHOUT ROWID;

CREATE INDEX calendar_reminders_by_fire_at ON calendar_reminders (fire_at);

-- calendar_reminder_mark : une seule ligne, l'instant (secondes Unix)
-- jusqu'auquel le planificateur a cherché les rappels dus ; au
-- lancement, les rappels manqués sont cherchés depuis cet instant.
CREATE TABLE calendar_reminder_mark (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    last_run INTEGER NOT NULL
);

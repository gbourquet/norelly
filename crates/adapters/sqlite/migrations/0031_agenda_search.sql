-- Version 31 : recherche dans l'agenda (ADR-003, ADR-018).
--
-- calendar_texts porte le texte cherchable de chaque événement
-- (calendar_events : événement principal ou occurrence modifiée) : titre,
-- lieu, description, lus dans son JSON. calendar_search est un index
-- FTS5 à contenu externe sur cette table, normalisé comme celui du
-- courrier (accents et casse indifférents) : le texte n'est stocké
-- qu'une fois.
--
-- Les deux sont tenus à jour par des déclencheurs, dans la transaction de
-- chaque écriture et quel que soit son chemin (création, remplacement,
-- suppression d'un objet, suppressions en cascade d'un agenda ou d'un
-- compte). Un JSON illisible (base modifiée à la main) est indexé vide
-- plutôt que de faire échouer l'écriture.

CREATE TABLE calendar_texts (
    id          INTEGER PRIMARY KEY,
    object_id   INTEGER NOT NULL,
    position    INTEGER NOT NULL,
    title       TEXT    NOT NULL,
    location    TEXT    NOT NULL,
    description TEXT    NOT NULL,
    UNIQUE (object_id, position)
) STRICT;

CREATE VIRTUAL TABLE calendar_search USING fts5 (
    title, location, description,
    content = 'calendar_texts',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2',
    prefix = '2 3'
);

CREATE TRIGGER calendar_texts_after_insert AFTER INSERT ON calendar_texts BEGIN
    INSERT INTO calendar_search (rowid, title, location, description)
    VALUES (new.id, new.title, new.location, new.description);
END;

CREATE TRIGGER calendar_texts_after_delete AFTER DELETE ON calendar_texts BEGIN
    INSERT INTO calendar_search (calendar_search, rowid, title, location, description)
    VALUES ('delete', old.id, old.title, old.location, old.description);
END;

CREATE TRIGGER calendar_texts_after_update AFTER UPDATE ON calendar_texts BEGIN
    INSERT INTO calendar_search (calendar_search, rowid, title, location, description)
    VALUES ('delete', old.id, old.title, old.location, old.description);
    INSERT INTO calendar_search (rowid, title, location, description)
    VALUES (new.id, new.title, new.location, new.description);
END;

-- Texte d'un événement : titre, lieu, description lus dans son JSON
-- (texte vide pour un champ absent, ou un JSON illisible).
CREATE TRIGGER calendar_events_texts_after_insert AFTER INSERT ON calendar_events BEGIN
    INSERT INTO calendar_texts (object_id, position, title, location, description)
    VALUES (
        new.object_id,
        new.position,
        coalesce(json_extract(CASE WHEN json_valid(new.data) THEN new.data ELSE '{}' END, '$.title') || '', ''),
        coalesce(json_extract(CASE WHEN json_valid(new.data) THEN new.data ELSE '{}' END, '$.location') || '', ''),
        coalesce(json_extract(CASE WHEN json_valid(new.data) THEN new.data ELSE '{}' END, '$.description') || '', '')
    );
END;

CREATE TRIGGER calendar_events_texts_after_delete AFTER DELETE ON calendar_events BEGIN
    DELETE FROM calendar_texts
    WHERE object_id = old.object_id AND position = old.position;
END;

CREATE TRIGGER calendar_events_texts_after_update
AFTER UPDATE OF object_id, position, data ON calendar_events BEGIN
    DELETE FROM calendar_texts
    WHERE object_id = old.object_id AND position = old.position;
    INSERT INTO calendar_texts (object_id, position, title, location, description)
    VALUES (
        new.object_id,
        new.position,
        coalesce(json_extract(CASE WHEN json_valid(new.data) THEN new.data ELSE '{}' END, '$.title') || '', ''),
        coalesce(json_extract(CASE WHEN json_valid(new.data) THEN new.data ELSE '{}' END, '$.location') || '', ''),
        coalesce(json_extract(CASE WHEN json_valid(new.data) THEN new.data ELSE '{}' END, '$.description') || '', '')
    );
END;

-- Événements déjà présents (base antérieure à la version 31).
INSERT INTO calendar_texts (object_id, position, title, location, description)
SELECT
    e.object_id,
    e.position,
    coalesce(json_extract(CASE WHEN json_valid(e.data) THEN e.data ELSE '{}' END, '$.title') || '', ''),
    coalesce(json_extract(CASE WHEN json_valid(e.data) THEN e.data ELSE '{}' END, '$.location') || '', ''),
    coalesce(json_extract(CASE WHEN json_valid(e.data) THEN e.data ELSE '{}' END, '$.description') || '', '')
FROM calendar_events AS e;

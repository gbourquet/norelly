-- Version 37 : agenda en ligne d'un compte mail, synchronisé par CalDAV
-- (ADR-019).
--
-- calendar_objects.revision et calendar_objects.modified_at : révision
-- (augmentée de 1) et date (secondes Unix) de la dernière écriture d'un
-- objet, posées par déclencheur quel que soit le chemin d'écriture
-- (saisie, import, invitation, synchronisation) : toute écriture réécrit
-- la plage de l'objet (norelly_sqlite::calendar). La révision dit qu'un
-- objet a changé ici depuis la dernière synchronisation ; la date
-- départage un conflit (la dernière modification gagne). Les objets
-- d'avant la migration valent 0 : à la première synchronisation, la
-- version du serveur l'emporte.
--
-- caldav_accounts : l'agenda en ligne d'un compte (un au plus), supprimé
-- avec le compte : service (« caldav »), adresse du serveur où la
-- découverte a trouvé le compte, identifiant. Le mot de passe est au
-- trousseau (clé « caldav:<compte>:password »), jamais ici. last_sync_at,
-- pulled, pushed, skipped, failure : la dernière synchronisation (date,
-- bilan ou code d'échec).
--
-- caldav_calendars : un agenda local relié à un agenda du serveur, oublié
-- avec l'agenda local ou le compte : adresse (collection), droit
-- d'écriture (0 : agenda en lecture seule ici), sync-collection annoncé,
-- jeton de synchronisation et étiquette (getctag) de la dernière
-- synchronisation réussie.
--
-- caldav_resources : ressources (objets) d'un agenda du serveur connues
-- depuis la dernière synchronisation, par adresse. uid : UID de l'objet
-- (NULL s'il est illisible). object_id renseigné : reliée à cet objet
-- local ; NULL avec deleted_at : son objet a été supprimé ici, à cette
-- date (déclencheur avant suppression, puis ON DELETE SET NULL) ; NULL
-- sans deleted_at : objet que l'agenda ne reprend pas. synced_revision :
-- révision de l'objet local à la dernière synchronisation.

ALTER TABLE calendar_objects ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE calendar_objects ADD COLUMN modified_at INTEGER NOT NULL DEFAULT 0;

CREATE TRIGGER calendar_objects_modified_on_insert AFTER INSERT ON calendar_objects
BEGIN
    UPDATE calendar_objects
    SET revision = revision + 1, modified_at = unixepoch()
    WHERE id = NEW.id;
END;

CREATE TRIGGER calendar_objects_modified_on_update
AFTER UPDATE OF span_start, span_end, long_span ON calendar_objects
BEGIN
    UPDATE calendar_objects
    SET revision = revision + 1, modified_at = unixepoch()
    WHERE id = NEW.id;
END;

CREATE TABLE caldav_accounts (
    account_id INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    service TEXT NOT NULL,
    server TEXT NOT NULL,
    username TEXT NOT NULL,
    last_sync_at INTEGER,
    pulled INTEGER NOT NULL DEFAULT 0,
    pushed INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    failure TEXT
) STRICT;

CREATE TABLE caldav_calendars (
    calendar_id INTEGER PRIMARY KEY REFERENCES calendars (id) ON DELETE CASCADE,
    account_id INTEGER NOT NULL
        REFERENCES caldav_accounts (account_id) ON DELETE CASCADE,
    url TEXT NOT NULL,
    writable INTEGER NOT NULL CHECK (writable IN (0, 1)),
    supports_sync INTEGER NOT NULL CHECK (supports_sync IN (0, 1)),
    sync_token TEXT,
    ctag TEXT,
    UNIQUE (account_id, url)
) STRICT;

CREATE INDEX caldav_calendars_by_account ON caldav_calendars (account_id);

CREATE TABLE caldav_resources (
    calendar_id INTEGER NOT NULL
        REFERENCES caldav_calendars (calendar_id) ON DELETE CASCADE,
    href TEXT NOT NULL,
    etag TEXT NOT NULL,
    uid TEXT,
    object_id INTEGER UNIQUE REFERENCES calendar_objects (id) ON DELETE SET NULL,
    deleted_at INTEGER,
    synced_revision INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (calendar_id, href)
) STRICT;

CREATE TRIGGER caldav_resources_object_deleted BEFORE DELETE ON calendar_objects
BEGIN
    UPDATE caldav_resources SET deleted_at = unixepoch() WHERE object_id = OLD.id;
END;

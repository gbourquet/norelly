-- Version 30 : agenda (ADR-018).
--
-- calendars : un agenda, rattaché à un compte (account_id) ou « Sur cet
-- ordinateur » (account_id NULL) ; supprimé avec son compte. Chaque
-- propriétaire a au plus un agenda principal (is_primary), créé d'office
-- par l'application. color : #rrggbb.
CREATE TABLE calendars (
    id INTEGER PRIMARY KEY,
    account_id INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    color TEXT NOT NULL,
    visible INTEGER NOT NULL DEFAULT 1 CHECK (visible IN (0, 1)),
    is_primary INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1))
);

-- Un agenda principal au plus par propriétaire (0 : cet ordinateur).
CREATE UNIQUE INDEX calendars_one_primary
    ON calendars (coalesce(account_id, 0)) WHERE is_primary = 1;
CREATE INDEX calendars_by_account ON calendars (account_id);

-- calendar_objects : un objet d'agenda (événement seul, ou série et ses
-- occurrences modifiées), désigné par son UID dans son agenda. Les séries
-- sont gardées comme règle et exceptions : les occurrences sont calculées
-- à la lecture. span_start et span_end bornent, en secondes Unix, la plage
-- où peuvent tomber ses occurrences (CalendarObject::span du domaine) ;
-- span_end NULL : sans fin. long_span vaut 1 pour une plage sans fin ou
-- plus longue que la borne de l'adaptateur (séries, longs événements) :
-- la lecture par période cherche les autres objets par un intervalle
-- étroit de span_start.
CREATE TABLE calendar_objects (
    id INTEGER PRIMARY KEY,
    calendar_id INTEGER NOT NULL REFERENCES calendars (id) ON DELETE CASCADE,
    uid TEXT NOT NULL,
    span_start INTEGER NOT NULL,
    span_end INTEGER,
    long_span INTEGER NOT NULL CHECK (long_span IN (0, 1)),
    UNIQUE (calendar_id, uid)
);

CREATE INDEX calendar_objects_by_period ON calendar_objects (long_span, span_start);

-- calendar_events : les événements d'un objet. position 0 : l'événement
-- principal (série ou événement seul) ; 1, 2… : les occurrences modifiées
-- (RECURRENCE-ID), dans leur ordre. data : l'événement en JSON (début,
-- fin, textes, règle, RDATE, EXDATE, RECURRENCE-ID), revalidé par le
-- domaine à la lecture ; extra : propriétés inconnues, réécrites telles
-- quelles.
CREATE TABLE calendar_events (
    object_id INTEGER NOT NULL REFERENCES calendar_objects (id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    data TEXT NOT NULL,
    extra TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (object_id, position)
) WITHOUT ROWID;

-- Version 39 : date de liaison d'un agenda en ligne (ADR-019).
--
-- caldav_calendars.linked_at : date (secondes Unix, unixepoch() comme
-- calendar_objects.modified_at) à laquelle l'agenda local a été relié à
-- l'agenda du serveur. Quand le serveur envoie lui-même les invitations,
-- seules les réunions modifiées ici après cette date lui sont confiées ;
-- celles déjà là partent avec SCHEDULE-AGENT=CLIENT, pour que le serveur
-- ne renvoie pas des invitations déjà envoyées par mail. Les agendas
-- reliés avant cette version valent 0 (date inconnue).

ALTER TABLE caldav_calendars ADD COLUMN linked_at INTEGER NOT NULL DEFAULT 0;

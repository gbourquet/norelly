-- Version 37 : le lien d'un abonnement quitte la base (ADR-018).
--
-- L'adresse complète d'un flux porte souvent un jeton d'accès : c'est un
-- secret, rangé au trousseau du système par l'application (clé
-- « calendar-feed:<agenda> »), jamais dans SQLite. La table des
-- abonnements ne garde que :
-- origin : origine du flux (https://hôte[:port]), pour l'affichage ;
-- fingerprint : empreinte SHA-256 (hexadécimal) de l'adresse mise en
--   forme, unique : un même lien ne s'abonne qu'une fois, même par deux
--   demandes simultanées ;
-- etag, last_modified, last_attempt, last_success, failure : comme en
--   version 36.
--
-- Les abonnements de la version 36 (jamais livrée hors des versions de
-- développement) avaient leur lien en clair, impossible à déplacer au
-- trousseau depuis SQL : ils sont supprimés avec leur agenda et ses
-- événements (on s'y réabonne par le même lien).
--
-- calendar_feed_links_to_forget : agendas abonnés supprimés dont le lien
-- reste à effacer du trousseau. Rempli par déclencheur à toute
-- suppression d'un abonnement (désabonnement, suppression de l'agenda, en
-- cascade) ; vidé par l'application une fois le lien effacé, au plus tard
-- au démarrage suivant.
DELETE FROM calendars
WHERE id IN (SELECT calendar_id FROM calendar_subscriptions);

DROP TABLE calendar_subscriptions;

CREATE TABLE calendar_subscriptions (
    calendar_id INTEGER PRIMARY KEY REFERENCES calendars (id) ON DELETE CASCADE,
    origin TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    etag TEXT,
    last_modified TEXT,
    last_attempt INTEGER,
    last_success INTEGER,
    failure TEXT
) STRICT;

CREATE UNIQUE INDEX calendar_subscriptions_fingerprint
ON calendar_subscriptions (fingerprint);

CREATE TABLE calendar_feed_links_to_forget (
    calendar_id INTEGER PRIMARY KEY
) STRICT;

CREATE TRIGGER calendar_subscriptions_link_to_forget
AFTER DELETE ON calendar_subscriptions
BEGIN
    INSERT OR IGNORE INTO calendar_feed_links_to_forget (calendar_id)
    VALUES (OLD.calendar_id);
END;

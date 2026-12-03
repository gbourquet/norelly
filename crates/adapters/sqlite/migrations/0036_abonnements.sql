-- Version 36 : abonnements aux agendas publiés par lien (ADR-018).
--
-- calendar_subscriptions : l'agenda (« Sur cet ordinateur ») rempli par
-- un flux iCalendar ; supprimé avec son agenda. Un agenda abonné est en
-- lecture seule : ses objets ne sont écrits que par le rafraîchissement,
-- qui remplace tout son contenu.
--
-- L'adresse complète d'un flux porte souvent un jeton d'accès : c'est un
-- secret, rangé au trousseau du système par l'application, jamais dans
-- SQLite. La ligne ne garde que :
-- id : identifiant du lien au trousseau (clé
--   « calendar-feed-link:<id> »), jamais repris (AUTOINCREMENT), au
--   contraire de celui d'un agenda : un nouvel abonnement ne lit jamais
--   le lien d'un abonnement supprimé ;
-- calendar_id : l'agenda abonné ;
-- origin : origine du flux (https://hôte[:port]), pour l'affichage ;
-- fingerprint : empreinte SHA-256 (hexadécimal) de l'adresse mise en
--   forme, unique : un même lien ne s'abonne qu'une fois, même par deux
--   demandes simultanées ;
-- etag et last_modified : validateurs du dernier flux reçu, renvoyés au
--   rafraîchissement suivant ;
-- last_attempt et last_success : secondes Unix du dernier essai et du
--   dernier succès ;
-- failure : code de la cause du dernier échec, NULL après un succès.
--
-- calendar_feed_links_to_forget : liens des abonnements supprimés qui
-- restent à effacer du trousseau. Rempli par déclencheur à toute
-- suppression d'un abonnement (désabonnement, suppression de l'agenda, en
-- cascade) ; vidé par l'application une fois le lien effacé, au plus tard
-- au démarrage suivant.
CREATE TABLE calendar_subscriptions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    calendar_id INTEGER NOT NULL UNIQUE
        REFERENCES calendars (id) ON DELETE CASCADE,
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
    link_id INTEGER PRIMARY KEY
) STRICT;

CREATE TRIGGER calendar_subscriptions_link_to_forget
AFTER DELETE ON calendar_subscriptions
BEGIN
    INSERT OR IGNORE INTO calendar_feed_links_to_forget (link_id)
    VALUES (OLD.id);
END;

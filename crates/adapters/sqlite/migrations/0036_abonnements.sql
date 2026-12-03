-- Version 36 : abonnements aux agendas publiés par lien (ADR-018).
--
-- calendar_subscriptions : l'agenda (« Sur cet ordinateur ») rempli par
-- un flux iCalendar ; supprimé avec son agenda. url : adresse HTTPS
-- complète du flux, jeton éventuel compris (jamais journalisée) ; etag
-- et last_modified : validateurs du dernier flux reçu, renvoyés au
-- rafraîchissement suivant ; last_attempt et last_success : secondes
-- Unix du dernier essai et du dernier succès ; failure : code de la cause
-- du dernier échec, NULL après un succès. Un agenda abonné est en lecture
-- seule : ses objets ne sont écrits que par le rafraîchissement, qui
-- remplace tout son contenu.
CREATE TABLE calendar_subscriptions (
    calendar_id INTEGER PRIMARY KEY REFERENCES calendars (id) ON DELETE CASCADE,
    url TEXT NOT NULL,
    etag TEXT,
    last_modified TEXT,
    last_attempt INTEGER,
    last_success INTEGER,
    failure TEXT
) STRICT;

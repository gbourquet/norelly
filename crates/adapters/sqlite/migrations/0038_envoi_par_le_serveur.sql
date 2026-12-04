-- Version 38 : invitations envoyées par le serveur de l'agenda en ligne
-- (RFC 6638, ADR-019).
--
-- caldav_scheduling : ce que le serveur de l'agenda en ligne d'un compte
-- annonce, lu à chaque synchronisation, oublié quand le compte est délié
-- ou supprimé (ON DELETE CASCADE depuis caldav_accounts) :
-- auto_schedule (1 : le serveur annonce calendar-auto-schedule), adresses
-- de la boîte de réception (schedule-inbox-URL) et d'envoi
-- (schedule-outbox-URL), revalidées par le domaine, adresses mail du
-- compte sur le serveur (calendar-user-address-set), une par ligne.

CREATE TABLE caldav_scheduling (
    account_id INTEGER PRIMARY KEY
        REFERENCES caldav_accounts (account_id) ON DELETE CASCADE,
    auto_schedule INTEGER NOT NULL CHECK (auto_schedule IN (0, 1)),
    inbox TEXT,
    outbox TEXT,
    addresses TEXT NOT NULL
) STRICT;

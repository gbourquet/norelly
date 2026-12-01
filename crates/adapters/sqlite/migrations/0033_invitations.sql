-- Version 33 : invitations reçues par mail (iMIP, RFC 6047).
--
-- message_invitations : l'invitation portée par un message, enregistrée
-- à la synchronisation de son corps (lien message ↔ invitation) ;
-- supprimée avec le message. method : méthode iTIP (REQUEST, REPLY,
-- CANCEL…), uid : UID de l'événement, icalendar : texte iCalendar
-- d'origine (borné par le domaine, relu par le traducteur à chaque
-- usage). applied vaut 1 une fois son effet sur l'agenda décidé.
CREATE TABLE message_invitations (
    message_id INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    method TEXT NOT NULL,
    uid TEXT NOT NULL,
    icalendar BLOB NOT NULL,
    applied INTEGER NOT NULL DEFAULT 0 CHECK (applied IN (0, 1))
) STRICT;

-- Invitations à appliquer, dans l'ordre des messages.
CREATE INDEX message_invitations_unapplied
    ON message_invitations (message_id) WHERE applied = 0;

-- Messages d'un même événement (réponses, mises à jour, annulations).
CREATE INDEX message_invitations_by_uid ON message_invitations (uid);

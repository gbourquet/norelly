-- Version 35 : réponse de l'utilisateur aux invitations reçues (iTIP
-- REPLY, RFC 5546).
--
-- invitation_responses : la réponse donnée à l'invitation portée par un
-- message (accepted, tentative, declined) et le commentaire envoyé avec
-- elle (vide sans message de réponse) ; une invitation refusée quitte
-- l'agenda, sa réponse reste montrée sur la carte du message. Supprimée
-- avec le message.
CREATE TABLE invitation_responses (
    message_id INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    response TEXT NOT NULL CHECK (response IN ('accepted', 'tentative', 'declined')),
    comment TEXT NOT NULL DEFAULT ''
) STRICT;

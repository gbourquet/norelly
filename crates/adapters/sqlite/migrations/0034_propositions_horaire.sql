-- Version 34 : suite donnée aux propositions d'horaire reçues (iTIP
-- COUNTER, RFC 5546).
--
-- counter_decisions : la suite que l'organisateur a donnée à la
-- proposition portée par un message (accepted : réunion déplacée et
-- participants prévenus ; declined : refus envoyé au participant) ;
-- supprimée avec le message.
CREATE TABLE counter_decisions (
    message_id INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    decision TEXT NOT NULL CHECK (decision IN ('accepted', 'declined'))
) STRICT;

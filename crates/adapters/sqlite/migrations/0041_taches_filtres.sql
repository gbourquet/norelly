-- Version 41 : filtres et tris des tâches.
--
-- Clés calculées par le domaine à chaque écriture d'une tâche, de quoi
-- filtrer (aujourd'hui, en retard) et trier (échéance, priorité) en SQL
-- sans relire le JSON :
-- - priority_rank : priorité de 1 (la plus haute) à 9, 10 sans priorité
--   (absente ou 0) ;
-- - due_local : échéance en date seule (dernière seconde du jour) ou à
--   une heure flottante, en heure murale de l'utilisateur, secondes comme
--   si elle était en UTC ;
-- - due_at : échéance à une heure UTC ou d'un fuseau, secondes Unix.
-- Une tâche sans échéance a les deux à NULL. Les tâches de la version 40,
-- jamais publiée, n'ont ni priorité ni clé d'échéance avant leur
-- prochaine écriture.
ALTER TABLE tasks ADD COLUMN priority_rank INTEGER NOT NULL DEFAULT 10
    CHECK (priority_rank BETWEEN 1 AND 10);
ALTER TABLE tasks ADD COLUMN due_local INTEGER;
ALTER TABLE tasks ADD COLUMN due_at INTEGER;

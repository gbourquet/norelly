-- Version 44 : sous-tâches.
--
-- tasks.parent_uid : UID de la tâche parente (RELATED-TO;RELTYPE=PARENT),
-- dans la même liste ; NULL pour une tâche sans parente. Le plan de la
-- liste (un seul niveau affiché, boucles rompues, parente absente au
-- premier niveau) est tracé par le domaine à partir de ces liens.
ALTER TABLE tasks ADD COLUMN parent_uid TEXT;

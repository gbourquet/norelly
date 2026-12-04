# Tâches : noter, cocher et ranger ses tâches

[← Fonctionnalités](README.md)

## But

Noter les choses à faire au même endroit que son courrier et son agenda :
une liste de tâches simple, qu'on remplit en tapant un titre, qu'on coche
quand c'est fait, et qu'on range dans plusieurs listes (courses, travail,
association). Une tâche peut porter des notes et une échéance.

Les tâches restent sur cet ordinateur.

## Comportement attendu

### Ouvrir les tâches

- Le bouton **Tâches**, en haut du panneau de gauche à côté de
  **Courrier** et **Agenda**, affiche les tâches à la place du courrier.
  Le bouton de la vue affichée est enfoncé.
- À la première ouverture, la liste **Mes tâches** existe déjà : elle est
  créée d'office, avec son nom dans la langue de l'interface.
- Le panneau de gauche montre les listes de tâches, **Mes tâches**
  d'abord, chacune avec son nombre de tâches à faire. Un clic sur une
  liste l'affiche à droite.

### Ajouter et cocher

- En haut de la liste affichée, le champ **Ajouter une tâche** : taper un
  titre puis **Entrée**, ou cliquer **Ajouter**. La tâche s'ajoute en bas
  de la liste. Un titre vide n'ajoute rien.
- Chaque tâche a une case : la cocher marque la tâche comme faite, qui
  quitte la liste des tâches à faire.
- Sous la liste, **Afficher les tâches faites (n)** déplie les tâches
  faites, barrées ; **Masquer les tâches faites** les replie. Décocher une
  tâche faite la remet à faire, à sa place dans l'ordre d'ajout.
- Les tâches s'affichent dans l'ordre où elles ont été ajoutées. Une
  longue liste se lit par morceaux : **Afficher plus** montre la suite.

### Ouvrir, modifier, supprimer une tâche

- Chaque tâche a deux boutons visibles : **Modifier** et **Supprimer**.
  Un clic sur le titre ouvre aussi la tâche.
- **Modifier** ouvre la fenêtre **Tâche** :
  - **Titre** (obligatoire) ;
  - **Notes**, sur plusieurs lignes ;
  - **Échéance (facultatif)** : un jour ; **Heure (facultatif)** : une
    heure ce jour-là. Sans heure, l'échéance est la journée.
    **Retirer l'échéance** l'efface.
  - **Enregistrer** garde les changements ; **Annuler** les abandonne.
- Sous le titre d'une tâche, son échéance (« Échéance : 3 juin 2025 à
  18:00 ») et le début de ses notes.
- **Supprimer** supprime la tâche aussitôt.

### Ranger dans des listes

- **Nouvelle liste**, sous les listes, demande un nom puis crée la liste
  et l'affiche.
- Le menu **⋯** d'une liste propose **Renommer la liste…** et
  **Supprimer la liste…**. **Mes tâches** se renomme mais ne se supprime
  pas : son menu ne propose pas la suppression.
- Supprimer une liste demande confirmation et dit combien de tâches
  partent avec elle.

### Créer une tâche depuis un mail

- **Créer une tâche** se trouve dans le menu **Plus…** du mail ouvert et
  dans le menu du clic droit sur une conversation de la liste (et dans la
  palette de commandes). Il vise le dernier message de la conversation.
- Les tâches s'affichent, avec la fenêtre **Nouvelle tâche** préremplie :
  - le **titre** reprend le sujet du mail, sans ses « Re : », « Fwd : »,
    « TR : » et semblables ;
  - les **notes** citent l'expéditeur et la date du mail, puis le début
    de son texte (texte brut, coupé proprement entre deux mots s'il est
    long) ;
  - aucune échéance : rien n'est deviné dans le texte du mail.
- Tout reste modifiable avant d'enregistrer ; **Enregistrer** ajoute la
  tâche à la liste affichée, **Annuler** ne crée rien.
- La tâche garde un lien vers le mail d'où elle vient : sa fenêtre
  propose **Ouvrir le mail d'origine**, qui revient au courrier, sur le
  dossier du mail, et l'ouvre. Le lien suit le mail s'il est rangé dans
  un autre dossier. Si le mail a été supprimé, la fenêtre l'indique à la
  place du lien, sans erreur.
- Ce lien ne sert qu'à Norelly sur cet ordinateur : il ne quitte jamais
  l'ordinateur, ni à l'export ni à la synchronisation des tâches.
- Si le mail n'est pas encore disponible sur l'ordinateur, la commande
  l'explique et ne crée rien.

## Règles

- Une seule liste par défaut, **Mes tâches**, toujours présente.
- Deux listes ne peuvent pas porter le même nom (sans tenir compte des
  majuscules).
- Le titre d'une tâche est obligatoire ; les blancs autour sont retirés.
- Une échéance avec heure est une heure de l'endroit où se trouve
  l'utilisateur ; une échéance sans heure est un jour, le même partout.
- Une tâche modifiée garde son état (à faire ou faite).
- Les tâches s'échangent avec les autres agendas au format standard
  (iCalendar) : une tâche reçue garde ce que Norelly ne sait pas encore
  afficher (priorité, rappel…), qui est réécrit tel quel.

## Cas limites

- Nom de liste vide, ou déjà pris : la fenêtre l'explique, rien n'est
  créé ni renommé.
- Titre vide dans la fenêtre **Tâche** : **Enregistrer** reste grisé ;
  date impossible : la fenêtre l'explique, rien n'est changé.
- Tâche supprimée entre-temps : l'action est refusée avec un message.

## Messages affichés

- « Rien à faire. Tapez un titre ci-dessus pour ajouter une tâche. »
- « Une liste de tâches porte déjà ce nom. »
- « La liste de tâches par défaut ne peut pas être supprimée. »
- « Supprimer la liste « Courses » ? » — « Ses tâches (3) seront
  supprimées aussi. »
- « Valeur refusée : échéance de la tâche. »
- « Le mail d'origine n'est plus disponible (supprimé ou déplacé hors de
  Norelly). »

## Raccourcis

| Action | Touche |
|---|---|
| Ouvrir les tâches | `Ctrl+3` |
| Nouvelle liste de tâches | palette de commandes |
| Créer une tâche (depuis le mail ouvert ou visé) | palette de commandes |
| Ajouter la tâche tapée | `Entrée` dans le champ **Ajouter une tâche** |

# Agenda : vues jour et semaine

[← Fonctionnalités](README.md)

## But

Voir ses rendez-vous à côté de son courrier, dans la même fenêtre : la
semaine en cours d'un coup d'œil, ou une seule journée en détail ; passer
d'une période à l'autre et revenir à aujourd'hui ; sauter à une date
précise. Les heures sont celles de l'endroit où l'on se trouve, et
l'agenda se lit sans connaître aucun raccourci.

L'agenda reste **sur l'ordinateur**. On y range ses rendez-vous dans
plusieurs agendas (travail, famille, sport…), chacun de sa couleur, qu'on
crée, renomme, colore, masque ou supprime à la souris depuis la liste des
agendas.

## Comportement attendu

### Passer du courrier à l'agenda

- En haut du panneau de gauche, deux boutons côte à côte, **Courrier** et
  **Agenda**, montrent ce qui est affiché et permettent de passer de l'un
  à l'autre.
- **Agenda** ouvre la **semaine en cours**. L'agenda occupe toute la
  largeur à droite du panneau de gauche ; le panneau de gauche montre un
  mini-calendrier et la liste des agendas.
- **Courrier** revient aux dossiers, là où on les avait laissés.
- Les mêmes gestes existent dans la palette de commandes (« Ouvrir
  l'agenda », « Ouvrir le courrier ») et en raccourcis (voir l'aide des
  raccourcis).
- Pendant que l'agenda est affiché, les actions du courrier (archiver,
  supprimer, répondre…) ne visent rien.

### Agendas créés d'office

- Un agenda **« Sur cet ordinateur »** existe toujours, même sans compte.
- Chaque compte de messagerie a son propre agenda principal (« Agenda »),
  créé dès l'ajout du compte. Supprimer le compte supprime ses agendas.
- Les noms de ces agendas sont écrits dans la langue de l'interface au
  moment de leur création.
- Chaque agenda a sa couleur ; ses événements s'affichent de cette
  couleur.

### Gérer ses agendas

- La liste **Agendas**, dans le panneau de gauche sous le mini-calendrier,
  range les agendas par propriétaire : **Sur cet ordinateur** d'abord,
  puis chaque compte sous son adresse ; l'agenda principal en tête de son
  groupe.
- Chaque agenda a une **case à sa couleur** : cochée, ses événements sont
  affichés ; décochée, ils disparaissent de la grille aussitôt (l'agenda et
  ses événements restent enregistrés). Le choix est gardé d'une fois sur
  l'autre.
- Un bouton **Nouvel agenda**, sous la liste, ouvre une fenêtre : le nom,
  le propriétaire (**Sur cet ordinateur** ou l'un des comptes) et la
  couleur, à choisir parmi une palette lisible en thème clair comme en
  thème sombre. Le nouvel agenda est affiché. La même action existe dans
  la palette de commandes.
- Chaque agenda a un menu **⋯** : **Renommer…** et **Changer la
  couleur…** ouvrent la même fenêtre, sans le choix du propriétaire ;
  **Supprimer…** demande confirmation en disant combien d'événements
  disparaîtront avec l'agenda (« Cet agenda ne contient aucun
  événement. », « Ses 12 événements seront supprimés eux aussi. »).
- Un agenda **principal** (celui de cet ordinateur, celui de chaque
  compte) se renomme et se colore, mais ne se supprime pas : son menu ne
  propose pas **Supprimer…**.
- Un propriétaire n'a pas deux agendas du même nom, majuscules comprises
  (« Sport » et « sport » sont le même nom) : la fenêtre le dit et reste
  ouverte. Deux propriétaires différents peuvent avoir chacun un agenda
  du même nom.
- Un nom ne peut pas être vide ; il est enregistré sans les espaces du
  début et de la fin.

### Semaine et jour

- La barre du haut porte, de gauche à droite : **Aujourd'hui**, la
  période précédente et la période suivante (flèches, dont l'infobulle
  dit « Semaine précédente », « Jour suivant »…), le titre de la période
  affichée, puis le choix de l'affichage **Jour** ou **Semaine** (celui en
  cours est mis en évidence).
- **Semaine** affiche sept jours ; la semaine commence le jour habituel de
  la langue de l'interface (le lundi en français, le dimanche en anglais).
- **Jour** affiche la journée de la période affichée ; dans la semaine en
  cours, c'est aujourd'hui.
- Le titre donne la période en toutes lettres : la journée (« mardi
  1 décembre 2026 ») ou les bornes de la semaine.
- Les heures s'écrivent dans le format de la langue : sur 24 heures en
  français, sur 12 heures en anglais.

### Aujourd'hui et l'heure actuelle

- Le jour d'aujourd'hui est repéré dans l'en-tête des jours (date sur fond
  de couleur) et dans le mini-calendrier.
- Une ligne rouge marque l'heure actuelle dans la colonne d'aujourd'hui ;
  elle avance d'elle-même. À l'ouverture, la grille montre l'heure
  actuelle (ou le début de la matinée pour un autre jour).
- **Aujourd'hui** ramène à la période qui contient aujourd'hui, dans
  l'affichage en cours.

### Événements

- Un événement s'affiche à sa place dans la grille des heures, de la
  hauteur de sa durée, avec son titre, ses heures et son lieu. Un
  événement très court garde une hauteur lisible.
- Les événements **sur la journée entière**, et ceux qui durent 24 heures
  ou plus, sont dans un bandeau en haut, au-dessus des heures, en barres
  qui s'étendent sur leurs jours. Une barre qui commence avant la période
  affichée ou continue après est coupée net de ce côté.
- Un événement qui passe minuit (sans durer 24 heures) apparaît dans
  chacun de ses jours.
- Quand des événements **se chevauchent**, ils se partagent la largeur du
  jour, côte à côte, sans se masquer ; un événement s'étend sur les
  colonnes restées libres pendant toute sa durée. Des événements qui se
  suivent sans se chevaucher gardent toute la largeur.
- Un événement sans titre s'affiche « (Sans titre) ». Le texte d'un
  événement est toujours affiché tel quel, jamais interprété.
- Les heures sont celles du **fuseau horaire de l'ordinateur** : un
  rendez-vous fixé à 9 h 30 à Paris s'affiche à 3 h 30 sur un ordinateur
  réglé sur New York. Une journée entière reste la même date partout.
- Un événement répété apparaît à chacune de ses dates de la période.
- Si un événement ne peut pas être affiché (fuseau horaire inconnu,
  répétition illisible), un bandeau l'indique au-dessus de la grille, avec
  leur nombre. Si un événement se répète trop souvent sur la période,
  seules ses premières dates sont affichées et un bandeau le signale.

### Mini-calendrier

- Le mini-calendrier, dans le panneau de gauche, montre un mois entier :
  aujourd'hui y est repéré, et les jours affichés à droite sont surlignés.
- Ses flèches changent de mois sans changer la période affichée.
- Un clic sur un jour affiche la période qui le contient, dans l'affichage
  en cours (la semaine de ce jour, ou ce jour).

### Erreurs

- Si l'agenda ne peut pas être lu, un message l'explique au-dessus de la
  grille ; il disparaît dès qu'une lecture réussit.

## Cas limites

- Sans aucun compte, l'agenda s'ouvre avec l'agenda « Sur cet
  ordinateur », et un nouvel agenda ne peut être rattaché qu'à cet
  ordinateur.
- Un compte supprimé pendant qu'on crée un agenda pour lui : la création
  est refusée et la fenêtre l'explique.
- Une période change pendant une lecture lente : seule la dernière
  période demandée s'affiche.
- Le passage à l'heure d'été ou d'hiver ne décale pas les jours : une
  journée commence toujours à minuit, heure de l'ordinateur.

## Hors périmètre (pour l'instant)

- Créer, modifier ou supprimer un événement ; inviter des personnes.
- Déplacer un agenda d'un propriétaire à un autre ; changer l'ordre des
  agendas.
- Vues mois et planning ; tâches.
- Synchronisation avec un serveur d'agenda.

//! Tâches (VTODO, RFC 5545 § 3.6.2), sans E/S.
//!
//! Module à part de [`crate::calendar`] : une tâche n'a ni occurrence ni
//! période, mais elle en reprend les types civils (dates, heures, fuseaux,
//! ADR-018), les règles de texte et les propriétés inconnues gardées
//! telles quelles, si bien qu'un VTODO lu d'un fichier ou d'un serveur
//! d'agenda se réécrit fidèlement.
//!
//! - [`task`] : tâche validée (titre, notes, échéance, état, fin,
//!   répétition, rappels) ;
//! - [`agenda`] : tâches à échéance dans l'agenda, et leurs rappels ;
//! - [`edit`] : saisie d'une tâche (création, modification), cochée ou
//!   décochée ;
//! - [`from_mail`] : tâche créée depuis un mail, préremplie, avec un lien
//!   vers ce mail ;
//! - [`list`] : listes de tâches, « Mes tâches » créée d'office ;
//! - [`page`] : tâches d'une liste lues par pages (curseur), filtrées et
//!   triées ;
//! - [`priority`] : priorité en trois niveaux, avancement ;
//! - [`import`] : import des tâches d'un fichier iCalendar ;
//! - [`export`] : export d'une liste dans un fichier iCalendar ;
//! - [`subtasks`] : sous-tâches (`RELATED-TO;RELTYPE=PARENT`), un seul
//!   niveau affiché, boucles et parentes absentes neutralisées ;
//! - [`repeat`] : tâches répétées, cochées puis avancées à l'échéance
//!   suivante.
//!
//! Les propriétés d'un VTODO que le modèle ne lit pas encore (rappels
//! `VALARM` rapportés au début…) restent opaques et sont réécrites telles
//! quelles.

pub mod agenda;
pub mod edit;
pub mod export;
pub mod from_mail;
pub mod import;
pub mod list;
pub mod page;
pub mod priority;
pub mod repeat;
pub mod subtasks;
pub mod task;

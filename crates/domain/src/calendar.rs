//! Agenda (ADR-018) : dates civiles, fuseaux, événements, récurrences et
//! agendas, sans E/S.
//!
//! - [`time`] : date, heure, instant UTC, identifiant de fuseau IANA ;
//! - [`zone`] : heure locale d'un fuseau, heure dans un trou ou en double ;
//! - [`event`] : événement validé (journée entière, flottant, fuseau) ;
//! - [`recurrence`] : règle de récurrence validée (`RRULE`) ;
//! - [`repeat`] : répétition présentée en choix simple, ou personnalisée ;
//! - [`object`] : un événement, ou une série et ses occurrences modifiées ;
//! - [`edit`] : saisie d'un événement simple (création, modification) ;
//! - [`mail_link`] : événement créé depuis un mail, lien vers ce mail ;
//! - [`reply`] : réponse de l'utilisateur à une invitation reçue ;
//! - [`itip`] : invitations par mail (organisateur, participants,
//!   réponses, méthode iTIP, vérification de l'organisateur, conflits) ;
//! - [`counter`] : proposition d'un autre horaire reçue par
//!   l'organisateur, acceptée ou refusée ;
//! - [`proposal`] : proposer un autre horaire à l'organisateur, refus reçu ;
//! - [`expansion`] : occurrences d'une série sur une période, bornées ;
//! - [`freebusy`] : disponibilités des participants demandées au serveur
//!   d'agenda (requête `VFREEBUSY`, réponses) ;
//! - [`codec`] : bornes de la lecture et de l'écriture iCalendar ;
//! - [`import`] : plan d'import d'un agenda (ajoutés, mis à jour, ignorés) ;
//! - [`export`] : export d'un agenda dans un fichier, événement envoyé par mail ;
//! - [`attachment`] : fichier d'agenda joint à un mail, à ajouter à l'agenda ;
//! - [`availability`] : disponibilités, moments libres et créneaux proposés
//!   pour une réunion ;
//! - [`period`] : jours affichés par une vue, dans le fuseau de l'utilisateur ;
//! - [`planning`] : prochaines occurrences, lues par pages (curseur) ;
//! - [`agenda`] : agenda (nom, couleur, affiché, compte ou cet ordinateur) ;
//! - [`search`] : recherche d'événements (requête, ordre, pages) ;
//! - [`reminder`] : rappels d'un événement, échéances, manqués, report ;
//! - [`remote`] : agenda en ligne d'un compte mail (CalDAV : réglages,
//!   découverte, choix des agendas, plan de synchronisation) ;
//! - [`subscription`] : abonnement à un agenda publié par lien (lien du
//!   flux, validateurs, échéances, lecture seule).
//!
//! Le domaine ne lit jamais l'horloge ni la base des fuseaux : l'instant
//! courant est reçu en paramètre, les fuseaux passent par le port
//! [`crate::ports::TimeZones`], le calcul des occurrences par
//! [`crate::ports::RecurrenceExpander`], la lecture et l'écriture
//! iCalendar par [`crate::ports::CalendarCodec`].

pub mod agenda;
pub mod attachment;
pub mod availability;
pub mod codec;
pub mod cost;
pub mod counter;
pub mod edit;
pub mod event;
pub mod expansion;
pub mod export;
pub mod freebusy;
pub mod imip;
pub mod import;
pub mod itip;
pub mod mail_link;
pub mod notices;
pub mod object;
pub mod period;
pub mod planning;
pub mod proposal;
pub mod recurrence;
pub mod reminder;
pub mod remote;
pub mod repeat;
pub mod reply;
pub mod search;
pub mod series;
pub mod subscription;
pub mod time;
pub mod zone;

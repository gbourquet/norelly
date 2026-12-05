//! Outils de test de Norelly :
//! - [`containers`] : serveurs réels (Dovecot, Mailpit) via testcontainers ;
//! - [`certs`] : CA et certificats de test générés par `rcgen` ;
//! - [`fake_server`] : faux serveurs IMAP et SMTP scriptés ;
//! - [`fake_imap`] : faux serveur IMAP en mémoire (synchronisation) ;
//! - [`contracts`] : suites de contrat des ports et faux en mémoire ;
//! - [`calendar_contracts`] : agenda (fuseaux, récurrences, iCalendar) ;
//! - [`calendar_scheduling_contracts`] : invitations envoyées par le
//!   serveur de l'agenda en ligne (stockage, client, suites de contrat) ;
//! - [`calendar_store_contracts`] : stockage de l'agenda (agendas, objets,
//!   lecture par période) ;
//! - [`calendar_subscription_contracts`] et [`feed_server`] : abonnements
//!   aux agendas publiés par lien (stockage, faux client et faux serveur de
//!   flux, suites de contrat) ;
//! - [`mail_contracts`] : idem pour le stockage des messages ;
//! - [`reading_contracts`] : conversations et préférences de lecture ;
//! - [`reminder_contracts`] : état des rappels de l'agenda ;
//! - [`search_contracts`] : recherche plein texte ;
//! - [`contacts_contracts`] : carnet d'adresses ;
//! - [`contact_lists_contracts`] : listes de diffusion du carnet ;
//! - [`contact_dismissals_contracts`] : groupes de doublons écartés ;
//! - [`contact_import_contracts`] : import du carnet (NFC, fichiers) ;
//! - [`caldav_sharing`] : partage d'un agenda en ligne (faux, contrats) ;
//! - [`freebusy_contracts`] : disponibilités des participants (modèle du
//!   serveur, faux client, suite de contrat) ;
//! - [`carddav_server`] et [`carddav_contracts`] : faux serveur CardDAV,
//!   faux client et état de synchronisation, suites de contrat ;
//! - [`contact_photo_contracts`] : photos de contact (réencodage, magasin) ;
//! - [`tasks_contracts`] : tâches (faux stockage, exemples, contrats du
//!   stockage et de la lecture et de l'écriture iCalendar des tâches) ;
//! - [`synthetic`] : générateur de boîtes synthétiques (bench) ;
//! - [`imap_control`] et [`session_contract`] : contrat de la session IMAP
//!   (faux serveur et Dovecot).
//!
//! Les tests qui utilisent les conteneurs vivent dans des fichiers
//! `tests/integration*.rs` : ils sont exclus du profil nextest par défaut et
//! lancés par `cargo nextest run --workspace --profile integration`.

pub mod actions_contracts;
pub mod caldav_server;
pub mod caldav_sharing;
pub mod calendar_contracts;
pub mod calendar_scheduling_contracts;
pub mod calendar_search_contracts;
pub mod calendar_store_contracts;
pub mod calendar_subscription_contracts;
pub mod calendar_sync_contracts;
pub mod carddav_contracts;
pub mod carddav_server;
pub mod certs;
pub mod compose_contracts;
pub mod contact_dismissals_contracts;
pub mod contact_import_contracts;
pub mod contact_lists_contracts;
pub mod contact_photo_contracts;
pub mod contacts_contracts;
pub mod containers;
pub mod contracts;
pub mod fake_imap;
pub mod fake_server;
pub mod fakes;
pub mod feed_server;
pub mod freebusy_contracts;
pub mod imap_control;
pub mod imip_contracts;
pub mod labels_contracts;
pub mod mail_contracts;
pub mod reading_contracts;
pub mod reminder_contracts;
pub mod search_contracts;
pub mod session_contract;
pub mod synthetic;
pub mod task_sync_contracts;
pub mod tasks_contracts;

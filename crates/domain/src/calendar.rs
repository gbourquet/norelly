//! Agenda (ADR-018) : dates civiles, fuseaux, événements, récurrences et
//! agendas, sans E/S.
//!
//! - [`time`] : date, heure, instant UTC, identifiant de fuseau IANA ;
//! - [`zone`] : heure locale d'un fuseau, heure dans un trou ou en double.

pub mod time;
pub mod zone;

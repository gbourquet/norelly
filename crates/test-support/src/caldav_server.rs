//! Faux serveur CalDAV (ADR-019) : agendas en mémoire ([`CalDavModel`]),
//! lus directement par le faux client
//! ([`crate::calendar_sync_contracts::FakeCalDavClient`]) ou servis en
//! HTTPS (certificat d'une autorité de test).
//!
//! Le modèle suit un serveur réel : agendas (collections) sous
//! `/dav/calendars/<user>/`, objets par chemin, ETag changée à chaque
//! écriture, étiquette `getctag` et jeton `sync-token` de chaque agenda,
//! écritures conditionnelles (`If-Match`, `If-None-Match: *`).

use std::collections::BTreeMap;

pub use crate::carddav_server::ModelError;

/// Objet d'un faux agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredObject {
    pub etag: String,
    pub data: String,
}

/// Faux agenda.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelCalendar {
    pub name: String,
    /// Couleur Apple (`#RRGGBBAA`), si donnée.
    pub color: Option<String>,
    /// Composants acceptés (`VEVENT`, `VTODO`).
    pub components: Vec<String>,
    pub writable: bool,
    /// Objets, par chemin absolu.
    pub objects: BTreeMap<String, StoredObject>,
    /// Numéro de la dernière écriture de chaque chemin (supprimé compris).
    history: BTreeMap<String, u64>,
    /// Dernière écriture dans l'agenda (`getctag`, `sync-token`).
    version: u64,
}

/// Jeton de synchronisation refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidToken;

/// Changements depuis un jeton : chemins changés (et leur ETag), chemins
/// supprimés, nouveau jeton.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelChanges {
    pub changed: Vec<(String, String)>,
    pub removed: Vec<String>,
    pub token: String,
}

/// Agendas distants en mémoire, partagés par le faux serveur et le faux
/// client.
#[derive(Debug, Default)]
pub struct CalDavModel {
    /// Agendas, par chemin de collection (terminé par `/`).
    pub calendars: BTreeMap<String, ModelCalendar>,
    /// Agenda par défaut (`schedule-default-calendar-URL`).
    pub default_calendar: Option<String>,
    /// Le serveur annonce `sync-collection`.
    pub supports_sync: bool,
    /// Jetons d'avant ce numéro refusés (`valid-sync-token`).
    pub token_floor: u64,
    next: u64,
}

const TOKEN_PREFIX: &str = "https://norelly.test/sync/";

impl CalDavModel {
    /// Modèle vide, `sync-collection` annoncé.
    #[must_use]
    pub fn new() -> Self {
        Self {
            supports_sync: true,
            ..Self::default()
        }
    }

    /// Ajoute un agenda vide au chemin `path` (collection).
    pub fn add_calendar(&mut self, path: &str, name: &str, events: bool, writable: bool) {
        let components = if events {
            vec!["VEVENT".to_owned(), "VTODO".to_owned()]
        } else {
            vec!["VTODO".to_owned()]
        };
        self.calendars.insert(
            path.to_owned(),
            ModelCalendar {
                name: name.to_owned(),
                components,
                writable,
                ..ModelCalendar::default()
            },
        );
    }

    /// Chemin de l'agenda qui contient `path`.
    fn calendar_of(&self, path: &str) -> Option<String> {
        self.calendars
            .keys()
            .find(|c| path.len() > c.len() && path.starts_with(c.as_str()))
            .cloned()
    }

    fn bump(&mut self, calendar: &str, path: &str) {
        self.next += 1;
        let n = self.next;
        if let Some(c) = self.calendars.get_mut(calendar) {
            c.history.insert(path.to_owned(), n);
            c.version = n;
        }
    }

    /// Ajoute ou remplace un objet sans condition ; renvoie son ETag
    /// (`None` hors d'un agenda).
    pub fn put(&mut self, path: &str, data: &str) -> Option<String> {
        let calendar = self.calendar_of(path)?;
        self.bump(&calendar, path);
        let etag = format!("\"e{}\"", self.next);
        self.calendars.get_mut(&calendar)?.objects.insert(
            path.to_owned(),
            StoredObject {
                etag: etag.clone(),
                data: data.to_owned(),
            },
        );
        Some(etag)
    }

    /// Objet au chemin `path`.
    #[must_use]
    pub fn object(&self, path: &str) -> Option<&StoredObject> {
        let calendar = self.calendar_of(path)?;
        self.calendars.get(&calendar)?.objects.get(path)
    }

    /// Écriture conditionnelle : `if_match` (version attendue) ou, sans
    /// elle, objet absent exigé.
    pub fn put_if(
        &mut self,
        path: &str,
        if_match: Option<&str>,
        data: &str,
    ) -> Result<String, ModelError> {
        let current = self.object(path).map(|o| o.etag.as_str());
        match (if_match, current) {
            (None, None) => {}
            (Some(expected), Some(current)) if expected == current => {}
            (Some(_), None) => return Err(ModelError::NotFound),
            _ => return Err(ModelError::Precondition),
        }
        self.put(path, data).ok_or(ModelError::NotFound)
    }

    /// Supprime sans condition (sans effet si absent).
    pub fn remove(&mut self, path: &str) {
        if let Some(calendar) = self.calendar_of(path)
            && self
                .calendars
                .get_mut(&calendar)
                .and_then(|c| c.objects.remove(path))
                .is_some()
        {
            self.bump(&calendar, path);
        }
    }

    /// Suppression conditionnelle.
    pub fn delete_if(&mut self, path: &str, if_match: &str) -> Result<(), ModelError> {
        match self.object(path) {
            None => Err(ModelError::NotFound),
            Some(o) if o.etag != if_match => Err(ModelError::Precondition),
            Some(_) => {
                self.remove(path);
                Ok(())
            }
        }
    }

    /// Objets de l'agenda `calendar` et leur ETag.
    #[must_use]
    pub fn list(&self, calendar: &str) -> Vec<(String, String)> {
        self.calendars
            .get(calendar)
            .map(|c| {
                c.objects
                    .iter()
                    .map(|(p, o)| (p.clone(), o.etag.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Étiquette `getctag` de l'agenda.
    #[must_use]
    pub fn ctag(&self, calendar: &str) -> Option<String> {
        self.calendars
            .get(calendar)
            .map(|c| format!("\"c{}\"", c.version))
    }

    /// Jeton actuel de l'agenda.
    #[must_use]
    pub fn token(&self, calendar: &str) -> Option<String> {
        self.calendars
            .get(calendar)
            .map(|_| format!("{TOKEN_PREFIX}{}", self.next))
    }

    /// Changements de l'agenda depuis `token`.
    pub fn changes_since(&self, calendar: &str, token: &str) -> Result<ModelChanges, InvalidToken> {
        let since: u64 = token
            .strip_prefix(TOKEN_PREFIX)
            .and_then(|n| n.parse().ok())
            .filter(|n| *n >= self.token_floor && *n <= self.next)
            .ok_or(InvalidToken)?;
        let c = self.calendars.get(calendar).ok_or(InvalidToken)?;
        let mut out = ModelChanges {
            token: format!("{TOKEN_PREFIX}{}", self.next),
            ..ModelChanges::default()
        };
        for (path, at) in &c.history {
            if *at <= since {
                continue;
            }
            match c.objects.get(path) {
                Some(o) => out.changed.push((path.clone(), o.etag.clone())),
                None => out.removed.push(path.clone()),
            }
        }
        Ok(out)
    }

    /// Refuse désormais tous les jetons donnés jusqu'ici.
    pub fn expire_tokens(&mut self) {
        self.token_floor = self.next + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_follow_etags_and_tokens() {
        let mut model = CalDavModel::new();
        model.add_calendar("/dav/calendars/u/home/", "Maison", true, true);
        let start = model.token("/dav/calendars/u/home/").unwrap_or_default();
        let a = model
            .put_if("/dav/calendars/u/home/a.ics", None, "A")
            .unwrap_or_default();
        assert_eq!(
            model.put_if("/dav/calendars/u/home/a.ics", None, "A"),
            Err(ModelError::Precondition)
        );
        assert_eq!(
            model.put_if("/dav/calendars/u/home/b.ics", Some("\"x\""), "B"),
            Err(ModelError::NotFound)
        );
        assert!(model.put("/elsewhere/x.ics", "X").is_none());
        model.put("/dav/calendars/u/home/b.ics", "B");
        assert_eq!(
            model.delete_if("/dav/calendars/u/home/a.ics", "\"autre\""),
            Err(ModelError::Precondition)
        );
        assert!(model.delete_if("/dav/calendars/u/home/a.ics", &a).is_ok());
        let changes = model
            .changes_since("/dav/calendars/u/home/", &start)
            .unwrap_or_default();
        assert_eq!(changes.removed, ["/dav/calendars/u/home/a.ics"]);
        assert_eq!(changes.changed.len(), 1);
        model.expire_tokens();
        assert_eq!(
            model.changes_since("/dav/calendars/u/home/", &changes.token),
            Err(InvalidToken)
        );
    }
}

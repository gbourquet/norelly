//! Cas d'usage du partage d'un agenda en ligne : prise en charge par
//! agenda ([`CalendarSharingUseCases::support`]), personnes qui ont accès,
//! invitation et retrait ([`CalendarSharingUseCases::shares`],
//! [`CalendarSharingUseCases::share`], [`CalendarSharingUseCases::unshare`]),
//! invitations reçues et réponse ([`CalendarSharingUseCases::invitations`],
//! [`CalendarSharingUseCases::reply`]).
//!
//! Les règles sont celles du domaine (`calendar::remote::sharing`) ; ce
//! module relit à chaque action l'état du serveur, ne désigne jamais une
//! adresse fournie par l'interface et relie au compte l'agenda d'une
//! invitation acceptée : le passage de synchronisation suivant le remplit.

use super::online::allowed;
use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::remote::sharing::{
    InviteUid, ShareAccess, ShareError, ShareInvitation, Sharee, SharingUnavailable,
    accepted_calendar, invite, pending_invitations, removal, server_sharing, shared_calendar_name,
    sharing_available,
};
use norelly_domain::calendar::remote::{
    DavCredentials, LinkTarget, ProposedCalendar, RemoteCalendarLink, plan_links,
};
use norelly_domain::ports::{
    AccountRepository, AccountStoreError, CalDavClient, CalDavError, CalendarQuery,
    CalendarShareStore, CalendarSharing, CalendarSyncStore, CalendarSyncStoreError, SecretKey,
    SecretStore, SecretStoreError, StoreError,
};

#[cfg(test)]
mod tests;

/// Échec d'une action de partage, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SharingError {
    #[error(transparent)]
    Unavailable(SharingUnavailable),
    #[error(transparent)]
    Share(ShareError),
    /// Mot de passe de l'agenda en ligne absent du trousseau.
    #[error("mot de passe absent")]
    NoPassword,
    /// Invitation qui n'est pas (ou plus) en attente.
    #[error("invitation inconnue")]
    UnknownInvitation,
    /// Changement de partage refusé par le serveur, alors que le partage
    /// se lisait avec les mêmes identifiants : l'action est interdite
    /// (souvent un agenda partagé avec l'utilisateur, que seul son
    /// propriétaire peut partager), le mot de passe n'est pas en cause.
    #[error("partage refusé par le serveur")]
    Refused,
    #[error(transparent)]
    Server(CalDavError),
    #[error(transparent)]
    Keyring(SecretStoreError),
    #[error(transparent)]
    Store(StoreError),
    #[error(transparent)]
    Link(CalendarSyncStoreError),
}

impl From<StoreError> for SharingError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl From<CalDavError> for SharingError {
    fn from(e: CalDavError) -> Self {
        Self::Server(e)
    }
}

impl From<AccountStoreError> for SharingError {
    fn from(e: AccountStoreError) -> Self {
        Self::Store(StoreError(e.to_string()))
    }
}

/// Échec d'un changement de partage envoyé juste après une lecture du
/// partage réussie avec les mêmes identifiants : un accès refusé (401,
/// 403) est un refus de l'action ([`SharingError::Refused`]), pas un mot
/// de passe faux.
fn change_refused(e: CalDavError) -> SharingError {
    match e {
        CalDavError::Unauthorized => SharingError::Refused,
        other => SharingError::Server(other),
    }
}

/// Possibilité de partager un agenda, telle que l'interface la présente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharingState {
    /// « Partager… » est proposé.
    Available,
    /// L'action est remplacée par son explication.
    Unavailable(SharingUnavailable),
    /// Serveur injoignable : l'action n'est pas proposée pour le moment.
    Unknown,
}

/// Possibilité de partager l'agenda `calendar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarSharingState {
    pub calendar: CalendarId,
    pub state: SharingState,
}

/// Personnes qui ont accès à un agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharingView {
    pub sharees: Vec<Sharee>,
    /// Personnes que le serveur liste mais qui ne sont pas présentées.
    pub omitted: usize,
}

/// Invitation reçue par un compte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedInvitation {
    pub account: AccountId,
    pub invitation: ShareInvitation,
}

/// Effet d'une réponse à une invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyOutcome {
    Declined,
    /// Acceptée ; l'agenda du compte qui la reflète, rempli au passage de
    /// synchronisation suivant.
    Linked(CalendarId),
    /// Acceptée, mais le serveur n'a pas désigné l'agenda (ou le compte en
    /// a déjà trop) : il sera proposé en reliant de nouveau l'agenda en
    /// ligne.
    AcceptedNotLinked,
}

/// Cas d'usage du partage.
#[derive(Debug)]
pub struct CalendarSharingUseCases<'a, C, H, S, A, K> {
    pub caldav: &'a C,
    pub sharing: &'a H,
    pub store: &'a S,
    pub accounts: &'a A,
    pub secrets: &'a K,
}

impl<C, H, S, A, K> CalendarSharingUseCases<'_, C, H, S, A, K>
where
    C: CalDavClient,
    H: CalendarSharing,
    S: CalendarSyncStore + CalendarShareStore + CalendarQuery,
    A: AccountRepository,
    K: SecretStore,
{
    /// Identifiants de l'agenda en ligne du compte.
    async fn credentials(&self, account: AccountId) -> Result<DavCredentials, SharingError> {
        let settings = self
            .store
            .settings(account)
            .await?
            .ok_or(SharingError::Unavailable(
                SharingUnavailable::NotSynchronized,
            ))?;
        let password = self
            .secrets
            .get(&SecretKey::for_caldav(account))
            .await
            .map_err(SharingError::Keyring)?
            .ok_or(SharingError::NoPassword)?;
        Ok(DavCredentials {
            username: settings.username().clone(),
            password,
        })
    }

    /// Agenda relié `calendar` et son compte ; aucun si son adresse, relue
    /// en base, n'est pas de l'origine des réglages du compte (elle ne
    /// recevrait jamais le secret).
    async fn find_link(
        &self,
        calendar: CalendarId,
    ) -> Result<Option<(AccountId, RemoteCalendarLink)>, SharingError> {
        for account in self.store.linked_accounts().await? {
            if let Some(link) = self
                .store
                .remote_calendars(account)
                .await?
                .into_iter()
                .find(|l| l.calendar == calendar)
            {
                let origin = self.store.settings(account).await?.map(|s| s.origin());
                let allowed = origin
                    .is_some_and(|origin| allowed(&origin, &link.url, account, "agenda partagé"));
                return Ok(allowed.then_some((account, link)));
            }
        }
        Ok(None)
    }

    /// Agenda partageable : relié, modifiable ; ses identifiants.
    async fn shareable(
        &self,
        calendar: CalendarId,
    ) -> Result<(AccountId, RemoteCalendarLink, DavCredentials), SharingError> {
        let found = self.find_link(calendar).await?;
        sharing_available(found.as_ref().map(|(_, l)| l)).map_err(SharingError::Unavailable)?;
        let (account, link) = found.ok_or(SharingError::Unavailable(
            SharingUnavailable::NotSynchronized,
        ))?;
        let credentials = self.credentials(account).await?;
        Ok((account, link, credentials))
    }

    /// Possibilité de partager chaque agenda : un agenda relié et
    /// modifiable est vérifié auprès de son serveur.
    pub async fn support(&self) -> Result<Vec<CalendarSharingState>, SharingError> {
        let mut out = Vec::new();
        for summary in self.store.calendars().await? {
            let calendar = summary.stored.id;
            let found = self.find_link(calendar).await?;
            let state = match sharing_available(found.as_ref().map(|(_, l)| l)) {
                Err(reason) => SharingState::Unavailable(reason),
                Ok(()) => match found {
                    None => SharingState::Unavailable(SharingUnavailable::NotSynchronized),
                    Some((account, link)) => self.server_state(account, &link).await,
                },
            };
            out.push(CalendarSharingState { calendar, state });
        }
        Ok(out)
    }

    async fn server_state(&self, account: AccountId, link: &RemoteCalendarLink) -> SharingState {
        let Ok(credentials) = self.credentials(account).await else {
            return SharingState::Unknown;
        };
        match self.sharing.shares(&link.url, &credentials).await {
            Ok(shares) => match server_sharing(&shares) {
                Ok(_) => SharingState::Available,
                Err(reason) => SharingState::Unavailable(reason),
            },
            Err(e) => {
                tracing::warn!(error = %e, "partage : agenda injoignable");
                SharingState::Unknown
            }
        }
    }

    /// Personnes qui ont accès à l'agenda.
    pub async fn shares(&self, calendar: CalendarId) -> Result<SharingView, SharingError> {
        let (_, link, credentials) = self.shareable(calendar).await?;
        let shares = self.sharing.shares(&link.url, &credentials).await?;
        server_sharing(&shares).map_err(SharingError::Unavailable)?;
        Ok(SharingView {
            sharees: shares.sharees,
            omitted: shares.omitted,
        })
    }

    /// Invite `address` avec le droit `access` (ou change son droit).
    pub async fn share(
        &self,
        calendar: CalendarId,
        address: &EmailAddress,
        access: ShareAccess,
    ) -> Result<SharingView, SharingError> {
        let (account, link, credentials) = self.shareable(calendar).await?;
        let shares = self.sharing.shares(&link.url, &credentials).await?;
        let dialect = server_sharing(&shares).map_err(SharingError::Unavailable)?;
        let mut own = Vec::new();
        if let Some(a) = self.accounts.get(account).await? {
            own.push(a.draft().address().clone());
        }
        if let Ok(username) = EmailAddress::parse(credentials.username.as_str()) {
            own.push(username);
        }
        let change = invite(&shares, &own, address, access).map_err(SharingError::Share)?;
        self.sharing
            .update_share(&link.url, &credentials, dialect, &change)
            .await
            .map_err(change_refused)?;
        self.shares(calendar).await
    }

    /// Retire le partage de la personne `sharee` (forme canonique reçue de
    /// l'interface, cherchée parmi celles que le serveur liste).
    pub async fn unshare(
        &self,
        calendar: CalendarId,
        sharee: &str,
    ) -> Result<SharingView, SharingError> {
        let (_, link, credentials) = self.shareable(calendar).await?;
        let shares = self.sharing.shares(&link.url, &credentials).await?;
        let dialect = server_sharing(&shares).map_err(SharingError::Unavailable)?;
        let change = removal(&shares, sharee).map_err(SharingError::Share)?;
        self.sharing
            .update_share(&link.url, &credentials, dialect, &change)
            .await
            .map_err(change_refused)?;
        self.shares(calendar).await
    }

    /// Invitations en attente du compte, et adresse où répondre.
    async fn pending(
        &self,
        account: AccountId,
    ) -> Result<(Vec<ShareInvitation>, Option<ReplyTarget>), SharingError> {
        let settings = self
            .store
            .settings(account)
            .await?
            .ok_or(SharingError::Unavailable(
                SharingUnavailable::NotSynchronized,
            ))?;
        let credentials = self.credentials(account).await?;
        let origin = settings.origin();
        let service = self
            .caldav
            .discover(settings.server(), &origin, &credentials)
            .await?;
        let inbox = self
            .sharing
            .inbox(&service.principal, &origin, &credentials)
            .await?;
        let target = inbox.home.map(|home| ReplyTarget {
            home,
            start: settings.server().clone(),
            origin,
            credentials,
            service,
        });
        Ok((pending_invitations(inbox.invitations), target))
    }

    /// Invitations en attente de tous les comptes reliés ; un compte
    /// injoignable est omis.
    pub async fn invitations(&self) -> Result<Vec<ReceivedInvitation>, SharingError> {
        let mut out = Vec::new();
        for account in self.store.linked_accounts().await? {
            match self.pending(account).await {
                Ok((invitations, _)) => {
                    out.extend(
                        invitations
                            .into_iter()
                            .map(|invitation| ReceivedInvitation {
                                account,
                                invitation,
                            }),
                    )
                }
                Err(e) => tracing::warn!(error = %e, "partage : invitations illisibles"),
            }
        }
        Ok(out)
    }

    /// Accepte ou refuse l'invitation `uid` du compte, relue sur le
    /// serveur ; acceptée, relie l'agenda au compte, nommé comme sur le
    /// serveur (sinon comme l'invitation, sinon d'après l'invitant,
    /// [`shared_calendar_name`]).
    pub async fn reply(
        &self,
        account: AccountId,
        uid: &str,
        accept: bool,
    ) -> Result<ReplyOutcome, SharingError> {
        let uid = InviteUid::parse(uid).ok_or(SharingError::UnknownInvitation)?;
        let (pending, target) = self.pending(account).await?;
        let invitation = pending
            .into_iter()
            .find(|i| i.uid == uid)
            .ok_or(SharingError::UnknownInvitation)?;
        // Nom formé avant toute réponse au serveur.
        let fallback = shared_calendar_name(&invitation).ok_or(SharingError::UnknownInvitation)?;
        let target = target.ok_or(SharingError::UnknownInvitation)?;
        let shared_as = self
            .sharing
            .reply(
                &target.home,
                &target.origin,
                &target.credentials,
                &invitation,
                accept,
            )
            .await?;
        if !accept {
            return Ok(ReplyOutcome::Declined);
        }
        let service = self
            .caldav
            .discover(&target.start, &target.origin, &target.credentials)
            .await
            .unwrap_or(target.service);
        let linked = self.store.remote_calendars(account).await?;
        let Some(mut remote) = accepted_calendar(&service, shared_as.as_ref(), &linked) else {
            return Ok(ReplyOutcome::AcceptedNotLinked);
        };
        if remote.name.is_empty() {
            remote.name.clone_from(&invitation.name);
        }
        let existing: Vec<_> = self
            .store
            .calendars()
            .await?
            .into_iter()
            .map(|s| s.stored)
            .collect();
        let planned = plan_links(
            account,
            &[ProposedCalendar {
                remote,
                default: false,
            }],
            &existing,
            &fallback,
        );
        let Some(planned) = planned
            .into_iter()
            .find(|p| matches!(p.target, LinkTarget::New(_)))
        else {
            return Ok(ReplyOutcome::AcceptedNotLinked);
        };
        let link = self
            .store
            .link_shared(account, &planned)
            .await
            .map_err(SharingError::Link)?;
        Ok(ReplyOutcome::Linked(link.calendar))
    }
}

/// Où et comment répondre à une invitation.
#[derive(Debug)]
struct ReplyTarget {
    home: norelly_domain::calendar::remote::DavUrl,
    /// Adresse de découverte du compte.
    start: norelly_domain::calendar::remote::DavUrl,
    origin: norelly_domain::calendar::remote::SecretOrigin,
    credentials: DavCredentials,
    service: norelly_domain::calendar::remote::CalDavService,
}

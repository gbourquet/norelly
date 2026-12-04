//! Instance unique de Norelly par utilisateur (ADR-006, complément du
//! 2026-12-04).
//!
//! - **Verrou** : un fichier du répertoire de données, verrouillé
//!   exclusivement avant l'ouverture de la base et tenu toute la vie du
//!   processus. Le système le libère à la fin du processus, même après un
//!   plantage. C'est la garantie : deux processus n'ouvrent jamais la même
//!   base.
//! - **Canal local** : l'instance qui tient le verrou écoute sur un point
//!   propre à l'utilisateur (socket Unix, canal nommé sous Windows). Un
//!   second lancement y envoie une ligne fixe et se termine ; l'instance
//!   ne fait alors qu'une chose : ramener sa fenêtre. Rien d'autre n'est
//!   lu, interprété ni journalisé (ni arguments, ni chemins).

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub use imp::Endpoint;

/// Nom du fichier verrou, dans le répertoire de données.
pub const LOCK_FILE: &str = "norelly.lock";

/// Seule demande reconnue : « ramener la fenêtre ». Une ligne fixe, sans
/// aucune donnée du second lancement.
pub const SHOW_REQUEST: &[u8] = b"NORELLY SHOW 1\n";

/// Accusé de l'instance principale : sa fenêtre a été ramenée.
pub const SHOWN: u8 = b'+';

/// Octets lus au plus sur une connexion.
const MAX_REQUEST: usize = 64;

/// Délai accordé à une connexion pour envoyer sa demande : les connexions
/// sont traitées une à une, une connexion muette ne retient donc la
/// suivante que ce délai.
pub const READ_TIMEOUT: Duration = Duration::from_millis(500);

/// Délai du second lancement pour joindre l'instance principale et
/// recevoir son accusé.
pub const NOTIFY_TIMEOUT: Duration = Duration::from_secs(2);

/// Attente du verrou quand aucune instance ne répond (instance en train de
/// se fermer : scénario e2e suivant, relance après une mise à jour).
pub const LOCK_WAIT: Duration = Duration::from_secs(5);

/// Intervalle entre deux essais du verrou pendant cette attente.
const LOCK_POLL: Duration = Duration::from_millis(100);

/// Verrou de l'instance principale, tenu tant que la valeur vit (gardée
/// dans l'état de l'application).
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

/// Issue du lancement.
#[derive(Debug)]
pub enum Launch {
    /// Ce processus est l'instance principale : il tient le verrou et
    /// écoute sur `endpoint`.
    Primary {
        lock: InstanceLock,
        endpoint: Endpoint,
    },
    /// Une autre instance tourne : ce processus se termine sans rien
    /// ouvrir. `answered` : sa fenêtre a été ramenée (sinon, elle n'a pas
    /// répondu et tient toujours le verrou).
    Secondary { answered: bool },
}

/// Code journalisé quand le verrou ne peut pas être pris.
pub const LOCK_FAILED_CODE: &str = "instance_lock_failed";

/// Code journalisé quand l'instance qui tient le verrou n'a pas répondu.
pub const NO_ANSWER_CODE: &str = "instance_no_answer";

/// Issue du démarrage à journaliser : aucune fenêtre ni base n'existe, le
/// journal est le seul témoin (Rust n'affiche aucun texte, ADR-011).
#[derive(Debug)]
pub enum StartupNotice {
    /// Verrou impossible à prendre (droits, système de fichiers sans
    /// verrous) : cause brute, sans secret.
    LockFailed(String),
    /// L'instance qui tient le verrou n'a pas répondu dans les délais.
    NoAnswer,
}

/// Écrit `notice` dans le journal de `data_dir`, sans installer de
/// collecteur global ni rien ouvrir d'autre (ni base, ni fenêtre). Ajout
/// seul : ce journal peut être celui de l'instance principale, jamais
/// tourné ni vidé ici. Journal inutilisable ou déjà plein : rien n'est
/// écrit.
pub fn log_startup(data_dir: &Path, notice: &StartupNotice) {
    let Ok(subscriber) = crate::logs::append_only_subscriber(data_dir) else {
        return;
    };
    tracing::subscriber::with_default(subscriber, || match notice {
        StartupNotice::LockFailed(detail) => {
            tracing::error!(code = LOCK_FAILED_CODE, detail = %detail, "instance unique : démarrage impossible");
        }
        StartupNotice::NoAnswer => {
            tracing::warn!(
                code = NO_ANSWER_CODE,
                "instance unique : l'instance lancée ne répond pas"
            );
        }
    });
}

/// Intervalle minimal entre deux journalisations d'une erreur répétée de
/// l'écoute.
pub const ERROR_LOG_INTERVAL: Duration = Duration::from_secs(60);

/// Pause entre deux essais de l'écoute après une erreur : jamais de boucle
/// serrée.
pub const RETRY_PAUSE: Duration = Duration::from_millis(100);

/// Erreur répétée de l'écoute : journalisée la première fois, puis au plus
/// une fois par [`ERROR_LOG_INTERVAL`].
#[derive(Debug, Default)]
pub struct RepeatedError {
    last: Option<Instant>,
}

impl RepeatedError {
    /// L'erreur survenue à `now` doit-elle être journalisée ?
    pub fn should_log(&mut self, now: Instant) -> bool {
        let due = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= ERROR_LOG_INTERVAL);
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// Réessaie `attempt` jusqu'au succès, avec `pause` entre deux échecs ;
/// `report` reçoit les erreurs que `errors` laisse journaliser : la
/// première, puis au plus une par [`ERROR_LOG_INTERVAL`]. `errors` est
/// gardé par l'appelant d'un appel à l'autre, pour que cette limite vaille
/// aussi pour des échecs séparés par des succès.
pub async fn retry<T, F, Fut>(
    mut attempt: F,
    pause: Duration,
    errors: &mut RepeatedError,
    mut report: impl FnMut(&io::Error),
) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = io::Result<T>>,
{
    loop {
        match attempt().await {
            Ok(value) => return value,
            Err(e) => {
                if errors.should_log(Instant::now()) {
                    report(&e);
                }
                tokio::time::sleep(pause).await;
            }
        }
    }
}

/// Prend le verrou de l'instance unique, avant toute ouverture de la base.
/// Si une autre instance le tient, lui demande de ramener sa fenêtre ; sans
/// réponse, réessaie le verrou pendant [`LOCK_WAIT`].
///
/// # Errors
/// Répertoire de données ou fichier verrou inutilisable (droits, système
/// de fichiers sans verrous) : cause brute, sans secret, à journaliser
/// ([`log_startup`]).
pub fn start(data_dir: &Path) -> Result<Launch, String> {
    start_with(data_dir, LOCK_WAIT)
}

/// [`start`], le verrou étant réessayé pendant `wait` sans réponse.
pub(crate) fn start_with(data_dir: &Path, wait: Duration) -> Result<Launch, String> {
    crate::state::create_private_dir(data_dir)
        .map_err(|e| format!("{}: {e}", data_dir.display()))?;
    let endpoint = Endpoint::for_data_dir(data_dir);
    let path = data_dir.join(LOCK_FILE);
    let mut answered = false;
    let lock = claim(
        &path,
        || {
            answered = tauri::async_runtime::block_on(request_show(&endpoint, NOTIFY_TIMEOUT));
            answered
        },
        wait,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(match lock {
        Some(file) => Launch::Primary {
            lock: InstanceLock { _file: file },
            endpoint,
        },
        None => Launch::Secondary { answered },
    })
}

/// Écoute le point local de l'instance principale. `show` ramène la
/// fenêtre et dit si elle a pu l'être. Un point local indisponible est
/// seulement journalisé : le verrou protège toujours la base.
pub fn listen(endpoint: Endpoint, show: impl Fn() -> bool + Send + Sync + 'static) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = imp::serve_endpoint(endpoint, show, READ_TIMEOUT).await {
            tracing::warn!(error = %e, "instance unique : point local indisponible");
        }
    });
}

/// La ligne reçue est-elle exactement la demande attendue ?
#[must_use]
pub fn is_show_request(line: &[u8]) -> bool {
    line == SHOW_REQUEST
}

/// Empreinte stable (FNV-1a 64 bits) du répertoire de données : nomme le
/// point local, propre à ce répertoire, donc à l'utilisateur. Indépendante
/// de la version de Rust, pour qu'une instance et la version suivante
/// s'accordent.
#[must_use]
pub fn data_dir_fingerprint(data_dir: &Path) -> u64 {
    data_dir
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

/// Ouvre (ou crée) le fichier verrou et tente de le verrouiller.
/// `Ok(None)` : déjà verrouillé par une autre instance.
///
/// # Errors
/// Fichier impossible à ouvrir ou à verrouiller pour une autre raison
/// (droits, système de fichiers).
pub fn try_lock(path: &Path) -> io::Result<Option<File>> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Prend le verrou ; s'il est tenu, `notify` prévient l'instance qui le
/// tient. Si elle a répondu, `Ok(None)`. Sinon (instance en train de se
/// fermer ou figée), le verrou est réessayé pendant `wait` au plus.
///
/// # Errors
/// Celles de [`try_lock`].
pub fn claim(
    path: &Path,
    notify: impl FnOnce() -> bool,
    wait: Duration,
) -> io::Result<Option<File>> {
    if let Some(file) = try_lock(path)? {
        return Ok(Some(file));
    }
    if notify() {
        return Ok(None);
    }
    let deadline = Instant::now() + wait;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Ok(None);
        }
        std::thread::sleep(LOCK_POLL.min(deadline - now));
        if let Some(file) = try_lock(path)? {
            return Ok(Some(file));
        }
    }
}

/// Lit une demande : au plus [`MAX_REQUEST`] octets, jusqu'au premier
/// saut de ligne. Tout le reste est ignoré.
async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<bool> {
    let mut buf = [0u8; MAX_REQUEST];
    let mut len = 0;
    while len < buf.len() {
        let read = stream.read(&mut buf[len..]).await?;
        if read == 0 {
            return Ok(false);
        }
        let end = len + read;
        if let Some(newline) = buf[len..end].iter().position(|&b| b == b'\n') {
            return Ok(is_show_request(&buf[..=len + newline]));
        }
        len = end;
    }
    Ok(false)
}

/// Traite une connexion : demande exacte reçue dans le délai, alors
/// `show` ; accusé envoyé seulement si la fenêtre a été ramenée. Renvoie
/// si `show` a été appelé.
pub async fn answer<S, F>(mut stream: S, show: &F, read_timeout: Duration) -> bool
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: Fn() -> bool + ?Sized,
{
    let asked = matches!(
        tokio::time::timeout(read_timeout, read_request(&mut stream)).await,
        Ok(Ok(true))
    );
    if !asked {
        return false;
    }
    if show() {
        let _ = tokio::time::timeout(read_timeout, async {
            stream.write_all(&[SHOWN]).await?;
            stream.flush().await
        })
        .await;
    }
    true
}

/// Envoie la demande sur une connexion et attend l'accusé.
async fn ask<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S) -> bool {
    if stream.write_all(SHOW_REQUEST).await.is_err() || stream.flush().await.is_err() {
        return false;
    }
    let mut ack = [0u8; 1];
    stream.read_exact(&mut ack).await.is_ok() && ack[0] == SHOWN
}

/// Second lancement : demande à l'instance principale de ramener sa
/// fenêtre. `false` si elle ne répond pas dans `timeout`.
/// Chaque point possible est essayé dans l'ordre, jusqu'au premier accusé.
pub async fn request_show(endpoint: &Endpoint, timeout: Duration) -> bool {
    tokio::time::timeout(timeout, async {
        for point in endpoint.points() {
            if let Ok(stream) = imp::connect(point).await
                && ask(stream).await
            {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false)
}

#[cfg(unix)]
mod imp {
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use tokio::net::{UnixListener, UnixStream};

    /// Point local : chemins possibles de la socket Unix, dans l'ordre
    /// (`XDG_RUNTIME_DIR` s'il est privé, puis le répertoire de données).
    /// L'instance principale écoute au premier où la socket peut être
    /// créée ; un second lancement les essaie tous : l'environnement des
    /// deux lancements peut différer.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Endpoint {
        pub(super) paths: Vec<PathBuf>,
    }

    impl Endpoint {
        /// Socket dans `XDG_RUNTIME_DIR` s'il est privé, puis dans le
        /// répertoire de données.
        #[must_use]
        pub fn for_data_dir(data_dir: &Path) -> Self {
            Self::with_runtime_dir(data_dir, std::env::var_os("XDG_RUNTIME_DIR").as_deref())
        }

        /// Socket dans `runtime_dir` s'il est privé (chemin absolu d'un
        /// vrai répertoire, au propriétaire du répertoire de données, sans
        /// droit pour les autres), puis dans le répertoire de données.
        #[must_use]
        pub fn with_runtime_dir(data_dir: &Path, runtime_dir: Option<&OsStr>) -> Self {
            let owner = std::fs::metadata(data_dir).map(|m| m.uid()).ok();
            let private = runtime_dir.map(Path::new).filter(|dir| {
                dir.is_absolute()
                    && std::fs::symlink_metadata(dir).is_ok_and(|m| {
                        m.is_dir() && Some(m.uid()) == owner && m.mode() & 0o077 == 0
                    })
            });
            let runtime = private.map(|dir| {
                dir.join(format!(
                    "norelly-{:016x}.sock",
                    super::data_dir_fingerprint(data_dir)
                ))
            });
            Self {
                paths: runtime
                    .into_iter()
                    .chain([data_dir.join("norelly.sock")])
                    .collect(),
            }
        }

        /// Chemins à essayer, dans l'ordre.
        pub(super) fn points(&self) -> &[PathBuf] {
            &self.paths
        }
    }

    /// Crée la socket au premier emplacement possible : toute erreur à un
    /// emplacement (chemin trop long pour une adresse de socket, droits)
    /// passe au suivant.
    pub(super) fn bind(endpoint: &Endpoint) -> io::Result<UnixListener> {
        bind_with(endpoint, owner_only)
    }

    /// [`bind`], `restrict` rendant privée la socket créée.
    pub(super) fn bind_with(
        endpoint: &Endpoint,
        restrict: impl Fn(&Path) -> io::Result<()>,
    ) -> io::Result<UnixListener> {
        let mut last = io::Error::new(io::ErrorKind::NotFound, "aucun emplacement de socket");
        for path in &endpoint.paths {
            match bind_at(path, &restrict) {
                Ok(listener) => return Ok(listener),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Droits 0600 : la socket n'est accessible qu'à l'utilisateur.
    fn owner_only(path: &Path) -> io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }

    /// Crée la socket `path`, accessible au seul utilisateur (son
    /// répertoire est déjà en 0700). Une socket restée d'un plantage est
    /// remplacée : le verrou, tenu, garantit qu'aucune autre instance ne
    /// l'utilise.
    fn bind_at(
        path: &Path,
        restrict: impl Fn(&Path) -> io::Result<()>,
    ) -> io::Result<UnixListener> {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(path)?;
        if let Err(e) = restrict(path) {
            // Socket créée mais pas privée : retirée avant de passer à
            // l'emplacement suivant (le verrou, tenu, garantit qu'elle est
            // la nôtre).
            drop(listener);
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        Ok(listener)
    }

    /// Traite les connexions une à une, sans fin.
    pub(super) async fn serve(
        listener: UnixListener,
        show: impl Fn() -> bool + Send + Sync + 'static,
        read_timeout: Duration,
    ) {
        let mut errors = super::RepeatedError::default();
        loop {
            let (stream, _) = super::retry(
                || listener.accept(),
                super::RETRY_PAUSE,
                &mut errors,
                |e| tracing::warn!(error = %e, "instance unique : connexion refusée"),
            )
            .await;
            super::answer(stream, &show, read_timeout).await;
        }
    }

    pub(super) async fn serve_endpoint(
        endpoint: Endpoint,
        show: impl Fn() -> bool + Send + Sync + 'static,
        read_timeout: Duration,
    ) -> io::Result<()> {
        serve(bind(&endpoint)?, show, read_timeout).await;
        Ok(())
    }

    pub(super) async fn connect(path: &Path) -> io::Result<UnixStream> {
        UnixStream::connect(path).await
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::path::Path;
    use std::time::Duration;

    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };

    /// `ERROR_PIPE_BUSY` : toutes les instances du canal sont occupées.
    const ERROR_PIPE_BUSY: i32 = 231;

    /// Point local : nom du canal nommé.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Endpoint {
        pub(super) name: String,
    }

    impl Endpoint {
        /// Canal propre au répertoire de données, donc à l'utilisateur.
        #[must_use]
        pub fn for_data_dir(data_dir: &Path) -> Self {
            Self {
                name: format!(
                    r"\\.\pipe\norelly-{:016x}",
                    super::data_dir_fingerprint(data_dir)
                ),
            }
        }

        /// Noms à essayer : un seul.
        pub(super) fn points(&self) -> &[String] {
            std::slice::from_ref(&self.name)
        }
    }

    /// Instance du canal, locale seulement. La première exige que le nom
    /// soit libre : un canal déjà créé par un autre processus est refusé.
    pub(super) fn create(name: &str, first: bool) -> io::Result<NamedPipeServer> {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create(name)
    }

    /// Traite les connexions une à une, sans fin. L'instance suivante est
    /// créée avant de traiter la connexion, pour que le nom reste tenu ;
    /// impossible à créer, elle est réessayée (pause, erreur journalisée
    /// au plus une fois par intervalle) sans arrêter l'écoute.
    pub(super) async fn serve_endpoint(
        endpoint: Endpoint,
        show: impl Fn() -> bool + Send + Sync + 'static,
        read_timeout: Duration,
    ) -> io::Result<()> {
        let mut server = create(&endpoint.name, true)?;
        let mut errors = super::RepeatedError::default();
        loop {
            let connected = server.connect().await;
            let next = super::retry(
                || std::future::ready(create(&endpoint.name, false)),
                super::RETRY_PAUSE,
                &mut errors,
                |e| tracing::warn!(error = %e, "instance unique : canal suivant indisponible"),
            )
            .await;
            if connected.is_ok() {
                super::answer(server, &show, read_timeout).await;
            }
            server = next;
        }
    }

    /// Ouvre le canal (niveau d'usurpation « identification », défaut de
    /// `tokio`) ; réessaie tant que toutes ses instances sont occupées.
    pub(super) async fn connect(name: &str) -> io::Result<NamedPipeClient> {
        loop {
            match ClientOptions::new().open(name) {
                Ok(client) => return Ok(client),
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests;

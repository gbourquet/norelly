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
    /// Une autre instance tourne (sa fenêtre a été ramenée, ou elle ne
    /// répond pas) : ce processus se termine sans rien ouvrir.
    Secondary,
}

/// Prend le verrou de l'instance unique, avant toute ouverture de la base.
/// Si une autre instance le tient, lui demande de ramener sa fenêtre ; sans
/// réponse, réessaie le verrou pendant [`LOCK_WAIT`].
///
/// # Errors
/// Répertoire de données ou fichier verrou inutilisable (droits, système
/// de fichiers) : message à afficher, sans secret.
pub fn start(data_dir: &Path) -> Result<Launch, String> {
    crate::state::create_private_dir(data_dir)
        .map_err(|e| format!("{}: {e}", data_dir.display()))?;
    let endpoint = Endpoint::for_data_dir(data_dir);
    let path = data_dir.join(LOCK_FILE);
    let lock = claim(
        &path,
        || tauri::async_runtime::block_on(request_show(&endpoint, NOTIFY_TIMEOUT)),
        LOCK_WAIT,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(match lock {
        Some(file) => Launch::Primary {
            lock: InstanceLock { _file: file },
            endpoint,
        },
        None => Launch::Secondary,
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
pub async fn request_show(endpoint: &Endpoint, timeout: Duration) -> bool {
    tokio::time::timeout(timeout, async {
        match imp::connect(endpoint).await {
            Ok(stream) => ask(stream).await,
            Err(_) => false,
        }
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

    /// Point local : chemin de la socket Unix.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Endpoint {
        pub(super) path: PathBuf,
    }

    impl Endpoint {
        /// Socket dans `XDG_RUNTIME_DIR` s'il est privé, sinon dans le
        /// répertoire de données.
        #[must_use]
        pub fn for_data_dir(data_dir: &Path) -> Self {
            Self::with_runtime_dir(data_dir, std::env::var_os("XDG_RUNTIME_DIR").as_deref())
        }

        /// Socket dans `runtime_dir` s'il est privé (chemin absolu d'un
        /// vrai répertoire, au propriétaire du répertoire de données, sans
        /// droit pour les autres), sinon dans le répertoire de données.
        #[must_use]
        pub fn with_runtime_dir(data_dir: &Path, runtime_dir: Option<&OsStr>) -> Self {
            let owner = std::fs::metadata(data_dir).map(|m| m.uid()).ok();
            let private = runtime_dir.map(Path::new).filter(|dir| {
                dir.is_absolute()
                    && std::fs::symlink_metadata(dir).is_ok_and(|m| {
                        m.is_dir() && Some(m.uid()) == owner && m.mode() & 0o077 == 0
                    })
            });
            let path = match private {
                Some(dir) => dir.join(format!(
                    "norelly-{:016x}.sock",
                    super::data_dir_fingerprint(data_dir)
                )),
                None => data_dir.join("norelly.sock"),
            };
            Self { path }
        }
    }

    /// Crée la socket, accessible au seul utilisateur. Une socket restée
    /// d'un plantage est remplacée : le verrou, tenu, garantit qu'aucune
    /// autre instance ne l'utilise.
    pub(super) fn bind(endpoint: &Endpoint) -> io::Result<UnixListener> {
        match std::fs::remove_file(&endpoint.path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(&endpoint.path)?;
        std::fs::set_permissions(&endpoint.path, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    /// Traite les connexions une à une, sans fin.
    pub(super) async fn serve(
        listener: UnixListener,
        show: impl Fn() -> bool + Send + Sync + 'static,
        read_timeout: Duration,
    ) {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    super::answer(stream, &show, read_timeout).await;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "instance unique : connexion refusée");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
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

    pub(super) async fn connect(endpoint: &Endpoint) -> io::Result<UnixStream> {
        UnixStream::connect(&endpoint.path).await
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
    }

    /// Instance du canal, locale seulement. La première exige que le nom
    /// soit libre : un canal déjà créé par un autre processus est refusé.
    fn create(name: &str, first: bool) -> io::Result<NamedPipeServer> {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create(name)
    }

    /// Traite les connexions une à une, sans fin. L'instance suivante est
    /// créée avant de traiter la connexion, pour que le nom reste tenu.
    pub(super) async fn serve_endpoint(
        endpoint: Endpoint,
        show: impl Fn() -> bool + Send + Sync + 'static,
        read_timeout: Duration,
    ) -> io::Result<()> {
        let mut server = create(&endpoint.name, true)?;
        loop {
            let connected = server.connect().await;
            let next = create(&endpoint.name, false)?;
            if connected.is_ok() {
                super::answer(server, &show, read_timeout).await;
            }
            server = next;
        }
    }

    /// Ouvre le canal (niveau d'usurpation « identification », défaut de
    /// `tokio`) ; réessaie tant que toutes ses instances sont occupées.
    pub(super) async fn connect(endpoint: &Endpoint) -> io::Result<NamedPipeClient> {
        loop {
            match ClientOptions::new().open(&endpoint.name) {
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

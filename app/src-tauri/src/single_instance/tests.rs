use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

/// Répertoire de test propre (créé vide, accessible au seul utilisateur).
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("norelly-si-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = crate::state::create_private_dir(&dir) {
        panic!("répertoire de test {} : {e}", dir.display());
    }
    dir
}

/// `show` qui compte ses appels et répond `shown`.
fn counter(shown: bool) -> (Arc<AtomicUsize>, impl Fn() -> bool + Send + Sync + 'static) {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    (calls, move || {
        seen.fetch_add(1, Ordering::SeqCst);
        shown
    })
}

#[test]
fn second_lock_fails_while_first_is_held_and_succeeds_after_release() {
    let dir = scratch("lock");
    let path = dir.join(LOCK_FILE);
    let first = try_lock(&path).ok().flatten();
    assert!(first.is_some(), "la première prise réussit");
    assert!(
        matches!(try_lock(&path), Ok(None)),
        "une seconde prise échoue tant que la première est tenue"
    );
    drop(first);
    assert!(
        matches!(try_lock(&path), Ok(Some(_))),
        "la prise réussit une fois le verrou libéré"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lock_in_a_missing_directory_is_an_error_not_a_panic() {
    let dir = scratch("lock-missing");
    let path = dir.join("absent").join(LOCK_FILE);
    assert!(try_lock(&path).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn claim_takes_a_free_lock_without_notifying() {
    let dir = scratch("claim-free");
    let path = dir.join(LOCK_FILE);
    let notified = AtomicUsize::new(0);
    let got = claim(
        &path,
        || {
            notified.fetch_add(1, Ordering::SeqCst);
            true
        },
        Duration::from_secs(1),
    );
    assert!(matches!(got, Ok(Some(_))));
    assert_eq!(notified.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn claim_stops_at_once_when_the_running_instance_answers() {
    let dir = scratch("claim-answered");
    let path = dir.join(LOCK_FILE);
    let held = try_lock(&path).ok().flatten();
    assert!(held.is_some());
    let started = Instant::now();
    let got = claim(&path, || true, Duration::from_secs(10));
    assert!(matches!(got, Ok(None)));
    assert!(started.elapsed() < Duration::from_secs(1), "aucune attente");
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn claim_waits_for_a_closing_instance_to_release_the_lock() {
    let dir = scratch("claim-closing");
    let path = dir.join(LOCK_FILE);
    let held = try_lock(&path).ok().flatten();
    assert!(held.is_some());
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        drop(held);
    });
    let got = claim(&path, || false, Duration::from_secs(5));
    assert!(
        matches!(got, Ok(Some(_))),
        "verrou repris après sa libération"
    );
    let _ = release.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn claim_gives_up_after_the_wait_when_the_lock_stays_held() {
    let dir = scratch("claim-frozen");
    let path = dir.join(LOCK_FILE);
    let held = try_lock(&path).ok().flatten();
    assert!(held.is_some());
    let started = Instant::now();
    let got = claim(&path, || false, Duration::from_millis(300));
    let elapsed = started.elapsed();
    assert!(matches!(got, Ok(None)));
    assert!(
        elapsed >= Duration::from_millis(300),
        "attente faite : {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "attente bornée : {elapsed:?}"
    );
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_exact_fixed_line_is_a_show_request() {
    assert!(is_show_request(SHOW_REQUEST));
    assert!(!is_show_request(b""));
    assert!(!is_show_request(b"NORELLY SHOW 1"));
    assert!(!is_show_request(b"NORELLY SHOW 2\n"));
    assert!(!is_show_request(b"norelly show 1\n"));
    assert!(!is_show_request(b"NORELLY SHOW 1 /etc/passwd\n"));
}

#[test]
fn fingerprint_is_stable_and_specific_to_the_data_dir() {
    let a = Path::new("/home/alice/.local/share/io.github.gbourquet.Norelly");
    let b = Path::new("/home/bob/.local/share/io.github.gbourquet.Norelly");
    assert_eq!(data_dir_fingerprint(a), data_dir_fingerprint(a));
    assert_ne!(data_dir_fingerprint(a), data_dir_fingerprint(b));
    // FNV-1a 64 bits de la chaîne vide : la valeur ne dépend pas de la
    // version de Rust (l'ancienne instance et la nouvelle doivent
    // s'accorder après une mise à jour).
    assert_eq!(data_dir_fingerprint(Path::new("")), 0xcbf2_9ce4_8422_2325);
    assert_eq!(data_dir_fingerprint(Path::new("a")), 0xaf63_dc4c_8601_ec8c);
}

/// Joue `client` contre `answer` sur un tuyau en mémoire ; renvoie si
/// `show` a été appelé et l'accusé reçu par le client.
async fn exchange(payload: &[u8], close: bool, shown: bool) -> (usize, Option<u8>) {
    let (calls, show) = counter(shown);
    let (mut client, server) = tokio::io::duplex(256);
    let serving =
        tokio::spawn(async move { answer(server, &show, Duration::from_millis(200)).await });
    let _ = client.write_all(payload).await;
    if close {
        let _ = client.shutdown().await;
    }
    let _ = serving.await;
    let mut ack = [0u8; 1];
    let got = match tokio::time::timeout(Duration::from_millis(100), client.read(&mut ack)).await {
        Ok(Ok(1)) => Some(ack[0]),
        _ => None,
    };
    (calls.load(Ordering::SeqCst), got)
}

#[tokio::test]
async fn expected_request_brings_the_window_back_once_and_is_acknowledged() {
    assert_eq!(exchange(SHOW_REQUEST, false, true).await, (1, Some(SHOWN)));
}

#[tokio::test]
async fn no_acknowledgement_when_there_is_no_window_to_bring_back() {
    assert_eq!(exchange(SHOW_REQUEST, false, false).await, (1, None));
}

#[tokio::test]
async fn bytes_after_the_request_line_are_ignored() {
    let mut payload = SHOW_REQUEST.to_vec();
    payload.extend_from_slice(b"--profile /tmp/x\n");
    assert_eq!(exchange(&payload, true, true).await, (1, Some(SHOWN)));
}

#[tokio::test]
async fn other_requests_trigger_nothing() {
    assert_eq!(exchange(b"NORELLY QUIT 1\n", true, true).await, (0, None));
    assert_eq!(
        exchange(b"NORELLY SHOW 1 --x\n", true, true).await,
        (0, None)
    );
}

#[tokio::test]
async fn empty_connection_triggers_nothing() {
    assert_eq!(exchange(b"", true, true).await, (0, None));
}

#[tokio::test]
async fn request_without_end_of_line_triggers_nothing() {
    assert_eq!(exchange(b"NORELLY SHOW 1", true, true).await, (0, None));
}

#[tokio::test]
async fn too_long_request_triggers_nothing() {
    let long = vec![b'A'; 10_000];
    assert_eq!(exchange(&long, false, true).await, (0, None));
}

#[tokio::test]
async fn silent_connection_gives_up_after_the_read_timeout() {
    let (calls, show) = counter(true);
    let (_client, server) = tokio::io::duplex(64);
    let started = Instant::now();
    let shown = answer(server, &show, Duration::from_millis(200)).await;
    assert!(!shown);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn request_show_needs_the_acknowledgement() {
    let (client, mut server) = tokio::io::duplex(64);
    let serving = tokio::spawn(async move {
        let mut line = [0u8; SHOW_REQUEST.len()];
        let _ = server.read_exact(&mut line).await;
        let _ = server.write_all(&[SHOWN]).await;
        line
    });
    assert!(ask(client).await);
    assert_eq!(
        serving.await.ok().as_ref().map(|l| l.as_slice()),
        Some(SHOW_REQUEST)
    );

    let (client, server) = tokio::io::duplex(64);
    drop(server);
    assert!(!ask(client).await, "connexion fermée sans accusé");
}

#[test]
fn repeated_errors_are_logged_once_then_at_a_bounded_rate() {
    let start = Instant::now();
    let mut log = RepeatedError::default();
    assert!(log.should_log(start), "première erreur journalisée");
    assert!(!log.should_log(start + Duration::from_millis(100)));
    assert!(!log.should_log(start + ERROR_LOG_INTERVAL - Duration::from_millis(1)));
    assert!(
        log.should_log(start + ERROR_LOG_INTERVAL),
        "une fois par intervalle"
    );
    assert!(!log.should_log(start + ERROR_LOG_INTERVAL + Duration::from_secs(1)));
}

#[tokio::test]
async fn retry_waits_between_failures_and_reports_once() {
    let attempts = AtomicUsize::new(0);
    let reports = AtomicUsize::new(0);
    let started = Instant::now();
    let got = retry(
        || {
            let n = attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                if n < 3 {
                    Err(io::Error::other("instance du canal refusée"))
                } else {
                    Ok(n)
                }
            }
        },
        Duration::from_millis(30),
        &mut RepeatedError::default(),
        |_| {
            reports.fetch_add(1, Ordering::SeqCst);
        },
    )
    .await;
    assert_eq!(got, 3, "l'écoute continue après les échecs");
    assert_eq!(attempts.load(Ordering::SeqCst), 4);
    assert_eq!(reports.load(Ordering::SeqCst), 1, "journalisé une fois");
    assert!(
        started.elapsed() >= Duration::from_millis(90),
        "pas de boucle serrée : {:?}",
        started.elapsed()
    );
}

/// Une erreur qui revient après un succès (connexion acceptée entre deux
/// échecs) reste limitée à une journalisation par intervalle.
#[tokio::test]
async fn retry_keeps_the_rate_limit_across_successes() {
    let reports = AtomicUsize::new(0);
    let mut errors = RepeatedError::default();
    for _ in 0..3 {
        let failed = AtomicUsize::new(0);
        retry(
            || {
                let first = failed.fetch_add(1, Ordering::SeqCst) == 0;
                async move {
                    if first {
                        Err(io::Error::other("connexion refusée"))
                    } else {
                        Ok(())
                    }
                }
            },
            Duration::from_millis(1),
            &mut errors,
            |_| {
                reports.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await;
    }
    assert_eq!(
        reports.load(Ordering::SeqCst),
        1,
        "une seule journalisation dans l'intervalle"
    );
}

#[test]
fn a_second_launch_without_answer_is_reported_as_such() {
    let dir = scratch("start-silent");
    let held = try_lock(&dir.join(LOCK_FILE)).ok().flatten();
    assert!(held.is_some());
    let got = start_with(&dir, Duration::from_millis(200));
    assert!(
        matches!(got, Ok(Launch::Secondary { answered: false })),
        "{got:?}"
    );
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn startup_notices_go_to_the_log_and_nothing_else_is_created() {
    let dir = scratch("notice");
    log_startup(
        &dir,
        &StartupNotice::LockFailed("verrou refusé (ENOLCK)".into()),
    );
    log_startup(&dir, &StartupNotice::NoAnswer);
    let text = std::fs::read_to_string(dir.join(crate::logs::LOG_FILE_NAME)).unwrap_or_default();
    assert!(text.contains(LOCK_FAILED_CODE), "{text}");
    assert!(text.contains("verrou refusé (ENOLCK)"), "{text}");
    assert!(text.contains(NO_ANSWER_CODE), "{text}");
    // Ni base, ni autre fichier : seul le journal.
    let names: Vec<String> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(names, vec![crate::logs::LOG_FILE_NAME.to_owned()]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le journal est celui de l'instance principale, qui le tient ouvert :
/// un second lancement près de la borne n'y fait qu'un ajout, sans le
/// faire tourner ni le vider.
#[test]
fn a_second_launch_never_rotates_the_log_of_the_running_instance() {
    use std::io::Write;

    use crate::logs::{BoundedLog, LOG_FILE_MAX_BYTES, LOG_FILE_NAME};
    let dir = scratch("notice-full");
    let path = dir.join(LOG_FILE_NAME);
    let near = usize::try_from(LOG_FILE_MAX_BYTES - 40).unwrap_or_default();
    if let Err(e) = std::fs::write(&path, vec![b'.'; near]) {
        panic!("{e}");
    }
    let mut primary = match BoundedLog::open(&path, LOG_FILE_MAX_BYTES) {
        Ok(log) => log,
        Err(e) => panic!("{e}"),
    };
    let _ = primary.write_all(b"principale avant\n");
    log_startup(&dir, &StartupNotice::NoAnswer);
    let _ = primary.write_all(b"principale apres\n");
    let _ = primary.flush();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(text.contains("principale avant"), "journal vidé ou tourné");
    assert!(text.contains(NO_ANSWER_CODE), "avis ajouté au journal");
    assert!(
        !dir.join(format!("{LOG_FILE_NAME}.1")).exists(),
        "archive créée par le second lancement"
    );
    // Journal déjà plein : le second lancement renonce à écrire.
    let before = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    log_startup(&dir, &StartupNotice::NoAnswer);
    assert_eq!(
        std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
        before,
        "rien n'est écrit au-delà de la borne"
    );
    assert!(!dir.join(format!("{LOG_FILE_NAME}.1")).exists());
    drop(primary);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path)
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or_default()
    }

    #[test]
    fn socket_goes_to_a_private_runtime_dir() {
        let data = scratch("rt-data");
        let runtime = scratch("rt-runtime");
        let endpoint = Endpoint::with_runtime_dir(&data, Some(runtime.as_os_str()));
        // D'abord `XDG_RUNTIME_DIR`, puis le répertoire de données.
        assert_eq!(
            endpoint.paths,
            vec![
                runtime.join(format!("norelly-{:016x}.sock", data_dir_fingerprint(&data))),
                data.join("norelly.sock"),
            ]
        );
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[test]
    fn socket_falls_back_to_the_data_dir_when_the_runtime_dir_is_not_private() {
        let data = scratch("rt-fallback");
        let fallback = data.join("norelly.sock");
        let open = scratch("rt-open");
        let _ = std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755));
        for runtime in [
            None,
            Some(std::ffi::OsString::from("relatif/run")),
            Some(data.join("absent").into_os_string()),
            Some(open.clone().into_os_string()),
        ] {
            let endpoint = Endpoint::with_runtime_dir(&data, runtime.as_deref());
            assert_eq!(endpoint.paths, vec![fallback.clone()], "{runtime:?}");
        }
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&open);
    }

    #[tokio::test]
    async fn bound_socket_is_private_and_replaces_a_stale_one() {
        let data = scratch("bind");
        let endpoint = Endpoint::with_runtime_dir(&data, None);
        let _ = std::fs::write(&endpoint.paths[0], b"reste d'un plantage");
        let listener = imp::bind(&endpoint);
        assert!(listener.is_ok(), "{:?}", listener.err());
        assert_eq!(mode(&data), 0o700);
        assert_eq!(mode(&endpoint.paths[0]), 0o600);
        drop(listener);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Socket créée mais impossible à rendre privée : supprimée avant de
    /// passer à l'emplacement suivant.
    #[tokio::test]
    async fn a_socket_that_cannot_be_made_private_is_removed() {
        let data = scratch("bind-restrict");
        let runtime = scratch("bind-restrict-runtime");
        let endpoint = Endpoint::with_runtime_dir(&data, Some(runtime.as_os_str()));
        assert_eq!(endpoint.paths.len(), 2);
        let refused = endpoint.paths[0].clone();
        let listener = imp::bind_with(&endpoint, |path| {
            if path == refused {
                Err(io::Error::other("droits refusés"))
            } else {
                Ok(())
            }
        });
        assert!(listener.is_ok(), "{:?}", listener.err());
        assert!(
            std::fs::symlink_metadata(&refused).is_err(),
            "socket non privée laissée en place"
        );
        assert!(std::fs::symlink_metadata(&endpoint.paths[1]).is_ok());
        drop(listener);
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn serving_brings_the_window_back_and_a_silent_client_does_not_block_others() {
        let data = scratch("serve");
        let endpoint = Endpoint::with_runtime_dir(&data, None);
        let listener = match imp::bind(&endpoint) {
            Ok(l) => l,
            Err(e) => panic!("socket : {e}"),
        };
        let (calls, show) = counter(true);
        let server = tokio::spawn(imp::serve(listener, show, Duration::from_millis(200)));
        // Connexion muette, gardée ouverte : elle ne retient la suivante
        // que le délai de lecture.
        let silent = tokio::net::UnixStream::connect(&endpoint.paths[0]).await;
        assert!(silent.is_ok());
        let started = Instant::now();
        assert!(request_show(&endpoint, Duration::from_secs(2)).await);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // Demande différente : rien.
        if let Ok(mut other) = tokio::net::UnixStream::connect(&endpoint.paths[0]).await {
            let _ = other.write_all(b"NORELLY SHOW 9\n").await;
            let mut ack = [0u8; 1];
            let read = tokio::time::timeout(Duration::from_secs(1), other.read(&mut ack)).await;
            assert!(matches!(read, Ok(Ok(0))), "fermée sans accusé : {read:?}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        server.abort();
        drop(silent);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Sert `endpoint` (instance principale) ; tâche à arrêter.
    fn serving(endpoint: &Endpoint) -> (Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let listener = match imp::bind(endpoint) {
            Ok(l) => l,
            Err(e) => panic!("socket : {e}"),
        };
        let (calls, show) = counter(true);
        let server = tokio::spawn(imp::serve(listener, show, Duration::from_millis(200)));
        (calls, server)
    }

    #[tokio::test]
    async fn a_second_launch_with_another_runtime_dir_still_reaches_the_instance() {
        let data = scratch("rt-other-data");
        let runtime = scratch("rt-other-runtime");
        // L'instance principale a été lancée sans `XDG_RUNTIME_DIR`.
        let primary = Endpoint::with_runtime_dir(&data, None);
        let (calls, server) = serving(&primary);
        let second = Endpoint::with_runtime_dir(&data, Some(runtime.as_os_str()));
        assert!(request_show(&second, Duration::from_secs(2)).await);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        server.abort();
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[tokio::test]
    async fn a_too_long_runtime_socket_path_falls_back_to_the_data_dir() {
        let data = scratch("rt-long-data");
        let runtime = scratch("rt-long-runtime").join("r".repeat(120));
        if let Err(e) = crate::state::create_private_dir(&runtime) {
            panic!("répertoire {} : {e}", runtime.display());
        }
        let endpoint = Endpoint::with_runtime_dir(&data, Some(runtime.as_os_str()));
        assert_eq!(endpoint.paths.len(), 2);
        let (calls, server) = serving(&endpoint);
        assert!(
            data.join("norelly.sock").exists(),
            "socket dans les données"
        );
        assert!(request_show(&endpoint, Duration::from_secs(2)).await);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        server.abort();
        let _ = std::fs::remove_dir_all(&data);
        if let Some(parent) = runtime.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }

    #[test]
    fn a_second_launch_that_brought_the_window_back_is_reported_as_answered() {
        let data = scratch("start-answered");
        let held = try_lock(&data.join(LOCK_FILE)).ok().flatten();
        assert!(held.is_some());
        let runtime = match tokio::runtime::Runtime::new() {
            Ok(r) => r,
            Err(e) => panic!("runtime : {e}"),
        };
        // Instance principale servie dans le répertoire de données, jamais
        // dans le vrai `XDG_RUNTIME_DIR` ; le second lancement (`start_with`)
        // y essaie seulement de se connecter, puis la trouve ici.
        let endpoint = Endpoint::with_runtime_dir(&data, None);
        let (calls, server) = runtime.block_on(async { serving(&endpoint) });
        let got = start_with(&data, Duration::from_millis(200));
        assert!(
            matches!(got, Ok(Launch::Secondary { answered: true })),
            "{got:?}"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        server.abort();
        drop(held);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[tokio::test]
    async fn second_launch_gives_up_when_nobody_listens() {
        let data = scratch("nobody");
        let endpoint = Endpoint::with_runtime_dir(&data, None);
        let started = Instant::now();
        assert!(!request_show(&endpoint, Duration::from_secs(2)).await);
        assert!(started.elapsed() < Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[tokio::test]
    async fn second_launch_gives_up_within_the_delay_when_the_instance_is_frozen() {
        let data = scratch("frozen");
        let endpoint = Endpoint::with_runtime_dir(&data, None);
        // Socket liée mais jamais servie : instance figée.
        let listener = imp::bind(&endpoint);
        assert!(listener.is_ok());
        let started = Instant::now();
        assert!(!request_show(&endpoint, Duration::from_millis(300)).await);
        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(300) && elapsed < Duration::from_secs(2),
            "{elapsed:?}"
        );
        drop(listener);
        let _ = std::fs::remove_dir_all(&data);
    }
}

#[cfg(windows)]
mod windows {
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

    use super::*;

    /// Ouvre le canal dès que l'instance principale l'a créé.
    async fn open_when_ready(name: &str) -> NamedPipeClient {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match ClientOptions::new().open(name) {
                Ok(client) => return client,
                Err(e) if Instant::now() >= deadline => panic!("canal {name} : {e}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    }

    #[tokio::test]
    async fn a_second_server_claiming_the_first_instance_is_refused() {
        let data = scratch("pipe-first");
        let endpoint = Endpoint::for_data_dir(&data);
        let first = imp::create(&endpoint.name, true);
        assert!(first.is_ok(), "{:?}", first.err());
        assert!(
            imp::create(&endpoint.name, true).is_err(),
            "nom déjà tenu : refusé"
        );
        drop(first);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[tokio::test]
    async fn serving_acknowledges_the_request_and_a_silent_client_only_delays_others() {
        let data = scratch("pipe-serve");
        let endpoint = Endpoint::for_data_dir(&data);
        let (calls, show) = counter(true);
        let server = tokio::spawn(imp::serve_endpoint(
            endpoint.clone(),
            show,
            Duration::from_millis(500),
        ));
        // Client muet, gardé ouvert : il ne retient la suite que 500 ms.
        let silent = open_when_ready(&endpoint.name).await;
        let started = Instant::now();
        assert!(request_show(&endpoint, Duration::from_secs(2)).await);
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_millis(1500), "{elapsed:?}");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "accusé pour la ligne attendue"
        );
        // Ligne différente : fermée sans accusé.
        let mut other = open_when_ready(&endpoint.name).await;
        let _ = other.write_all(b"NORELLY SHOW 9\n").await;
        let mut ack = [0u8; 1];
        let read = tokio::time::timeout(Duration::from_secs(2), other.read(&mut ack)).await;
        assert!(
            matches!(read, Ok(Ok(0) | Err(_))),
            "fermée sans accusé : {read:?}"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        server.abort();
        drop(silent);
        let _ = std::fs::remove_dir_all(&data);
    }
}

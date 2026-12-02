//! Passes d'un travail de fond, une à la fois : un déclenchement reçu
//! pendant une passe en demande une autre, à sa suite ; plusieurs
//! déclenchements reçus pendant une même passe n'en demandent qu'une.
//!
//! Le déclencheur ne bloque jamais celui qui l'appelle (par exemple la
//! boucle qui relaie les événements de synchronisation).

use std::future::Future;

use tokio::sync::mpsc;

/// Déclencheur des passes rendues par [`passes`].
#[derive(Debug, Clone)]
pub struct PassTrigger(mpsc::Sender<()>);

impl PassTrigger {
    /// Demande une passe, sans attendre : fusionnée avec celle déjà
    /// demandée qui n'a pas commencé.
    pub fn trigger(&self) {
        let _ = self.0.try_send(());
    }
}

/// Déclencheur et tâche (à lancer) qui exécute `pass` à chaque
/// déclenchement, une passe à la fois ; la tâche se termine quand tous
/// les déclencheurs sont abandonnés et la dernière passe demandée faite.
pub fn passes<F, Fut>(mut pass: F) -> (PassTrigger, impl Future<Output = ()> + Send)
where
    F: FnMut() -> Fut + Send,
    Fut: Future<Output = ()> + Send,
{
    let (sender, mut requests) = mpsc::channel(1);
    let run = async move {
        while requests.recv().await.is_some() {
            pass().await;
        }
    };
    (PassTrigger(sender), run)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::{Semaphore, mpsc};

    use super::*;

    #[tokio::test]
    async fn declenchements_pendant_une_passe_fusionnes_en_une_seule() {
        let count = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new(Semaphore::new(0));
        let (started_tx, mut started) = mpsc::unbounded_channel();
        let (trigger, run) = {
            let count = Arc::clone(&count);
            let gate = Arc::clone(&gate);
            passes(move || {
                let count = Arc::clone(&count);
                let gate = Arc::clone(&gate);
                let started_tx = started_tx.clone();
                async move {
                    count.fetch_add(1, Ordering::SeqCst);
                    let _ = started_tx.send(());
                    if let Ok(permit) = gate.acquire().await {
                        permit.forget();
                    }
                }
            })
        };
        let task = tokio::spawn(run);
        trigger.trigger();
        started
            .recv()
            .await
            .unwrap_or_else(|| panic!("passe non lancée"));
        // Pendant la passe : trois déclenchements, une seule passe de plus.
        trigger.trigger();
        trigger.trigger();
        trigger.trigger();
        gate.add_permits(10);
        drop(trigger);
        task.await.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn sans_declenchement_aucune_passe() {
        let count = Arc::new(AtomicUsize::new(0));
        let (trigger, run) = {
            let count = Arc::clone(&count);
            passes(move || {
                let count = Arc::clone(&count);
                async move {
                    count.fetch_add(1, Ordering::SeqCst);
                }
            })
        };
        drop(trigger);
        run.await;
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }
}

//! Détection *best-effort* des champs de mot de passe actuellement focalisés,
//! via le bus d'accessibilité (AT-SPI) — pour les flouter automatiquement
//! dans les captures, en plus du remplacement manuel du texte saisi
//! (cf. [`crate::model::Action::Text`] et sa rédaction par l'éditeur).
//!
//! Fiable pour les applications GTK/Qt, qui exposent correctement leur rôle
//! et leurs coordonnées écran par ce bus. **Pas garanti** pour certaines
//! applications Electron/web, dont le pont d'accessibilité ne fournit pas
//! toujours des coordonnées écran correctes (notamment sous Wayland) : un
//! champ non détecté reste alors non flouté. C'est pourquoi ceci s'ajoute au
//! remplacement manuel du texte saisi plutôt que de le remplacer.

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use atspi::connection::AccessibilityConnection;
use atspi::events::object::StateChangedEvent;
use atspi::proxy::accessible::ObjectRefExt;
use atspi::proxy::proxy_ext::ProxyExt;
use atspi::{AtspiError, CoordType, Event, Role, State};
use futures_lite::StreamExt;

/// Au-delà de cet âge, le rectangle connu n'est plus utilisé : le focus a dû
/// changer sans qu'un événement ne nous parvienne (perte de connexion,
/// fenêtre fermée…) — mieux vaut ne rien flouter qu'un endroit qui n'est plus
/// un champ de mot de passe.
const STALE_AFTER: Duration = Duration::from_secs(10);

/// Surveille le bus d'accessibilité pendant qu'il vit et expose le rectangle
/// écran du champ de mot de passe actuellement focalisé, s'il y en a un.
pub struct PasswordFieldWatcher {
    rect: Arc<Mutex<Option<((i32, i32, i32, i32), Instant)>>>,
    stop: Option<async_channel::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl PasswordFieldWatcher {
    /// Démarre la surveillance dans un thread dédié. N'échoue jamais : si le
    /// bus d'accessibilité n'est pas disponible, le thread s'arrête
    /// silencieusement et [`current`](Self::current) renvoie toujours `None`
    /// — la fonctionnalité est une amélioration, pas une dépendance dure.
    pub fn start() -> Self {
        let rect = Arc::new(Mutex::new(None));
        let (stop_tx, stop_rx) = async_channel::bounded(1);
        let rect_thread = rect.clone();
        let thread = std::thread::Builder::new()
            .name("ssr-a11y".into())
            .spawn(move || {
                if let Err(e) = pollster::block_on(run(rect_thread, stop_rx)) {
                    eprintln!("ssr: détection des champs de mot de passe indisponible ({e})");
                }
            })
            .ok();
        Self {
            rect,
            stop: Some(stop_tx),
            thread,
        }
    }

    /// Rectangle écran (x, y, largeur, hauteur) du champ de mot de passe
    /// actuellement focalisé, s'il y en a un et qu'il est encore frais.
    pub fn current(&self) -> Option<(i32, i32, i32, i32)> {
        let guard = self.rect.lock().ok()?;
        let (rect, at) = (*guard)?;
        (at.elapsed() <= STALE_AFTER).then_some(rect)
    }
}

impl Drop for PasswordFieldWatcher {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.try_send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

enum Next {
    Event(Option<Result<Event, AtspiError>>),
    Stop,
}

async fn run(
    rect: Arc<Mutex<Option<((i32, i32, i32, i32), Instant)>>>,
    stop_rx: async_channel::Receiver<()>,
) -> Result<(), AtspiError> {
    if matches!(atspi::connection::read_session_accessibility().await, Ok(false)) {
        let _ = atspi::connection::set_session_accessibility(true).await;
    }
    let conn = AccessibilityConnection::new().await?;
    conn.register_event::<StateChangedEvent>().await?;
    let events = conn.event_stream();
    futures_lite::pin!(events);

    loop {
        let next = futures_lite::future::or(
            async { Next::Event(events.next().await) },
            async {
                let _ = stop_rx.recv().await;
                Next::Stop
            },
        )
        .await;
        let Next::Event(Some(Ok(event))) = next else {
            return Ok(());
        };
        let Ok(changed) = StateChangedEvent::try_from(event) else {
            continue;
        };
        if changed.state != State::Focused || !changed.enabled {
            continue;
        }
        let found = password_field_extents(&conn, changed.item).await;
        if let Ok(mut guard) = rect.lock() {
            *guard = found.map(|r| (r, Instant::now()));
        }
    }
}

/// `Some(extents écran)` si l'objet nouvellement focalisé est un champ de mot
/// de passe dont les coordonnées écran ont pu être lues ; `None` sinon
/// (autre rôle, ou interface `Component` indisponible pour cet objet).
async fn password_field_extents(
    conn: &AccessibilityConnection,
    item: atspi::ObjectRefOwned,
) -> Option<(i32, i32, i32, i32)> {
    let accessible = item.as_accessible_proxy(conn.connection()).await.ok()?;
    if accessible.get_role().await.ok()? != Role::PasswordText {
        return None;
    }
    let component = accessible.proxies().await.ok()?.component().await.ok()?;
    component.get_extents(CoordType::Screen).await.ok()
}

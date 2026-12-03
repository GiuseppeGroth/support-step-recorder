//! Boucle de capture : sélectionne un backend d'entrées, consomme ses
//! événements dans un thread dédié et alimente la session.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::capture::Screen;
use crate::click_feed::{ClickFeed, ClickHit};
use crate::i18n::Lang;
use crate::input::{self, Button, InputEvent, InputHandle, Keycode};
use crate::progress::Progress;
use crate::session::Session;
use crate::text;
use crate::writer::{Job, Writer};

/// Détection best-effort des champs de mot de passe (AT-SPI), Linux
/// uniquement — `()` ailleurs, pour que `consume`/`on_click` restent
/// inchangés sur les autres plateformes.
#[cfg(target_os = "linux")]
type PasswordWatcher = crate::sensitive::PasswordFieldWatcher;
#[cfg(not(target_os = "linux"))]
type PasswordWatcher = ();

#[cfg(target_os = "linux")]
fn start_password_watcher() -> PasswordWatcher {
    crate::sensitive::PasswordFieldWatcher::start()
}
#[cfg(not(target_os = "linux"))]
fn start_password_watcher() -> PasswordWatcher {}

/// Rectangle écran du champ de mot de passe actuellement focalisé, s'il y en
/// a un (toujours `None` hors Linux).
#[cfg(target_os = "linux")]
fn password_rect(w: &PasswordWatcher) -> Option<(i32, i32, i32, i32)> {
    w.current()
}
#[cfg(not(target_os = "linux"))]
fn password_rect(_w: &PasswordWatcher) -> Option<(i32, i32, i32, i32)> {
    None
}

/// Délai entre le clic et le second cliché (« après ») : assez pour qu'un
/// champ rempli, une page qui charge ou un dialogue qui s'ouvre ait fini son
/// animation, sans faire traîner la capture suivante.
const AFTER_CAPTURE_DELAY: Duration = Duration::from_millis(600);

/// Nombre maximal de secondes clichés encore en vol (clic passé, capture
/// différée pas encore écrite) avant qu'on arrête d'en programmer de
/// nouveaux. Sous une rafale de clics (rebond de souris, double-clic massif,
/// script…), des milliers de threads "ssr-after" peuvent sinon s'accumuler
/// plus vite qu'ils ne se terminent, jusqu'à épuiser les ressources du bus
/// d'accessibilité/D-Bus et geler l'application (cf. `shutdown`). Au-delà, le
/// clic garde son cliché "avant" ; seul le second est simplement sauté.
const MAX_PENDING_AFTER: usize = 16;

/// Délai maximal accordé à un `join()` dans [`Recorder::shutdown`]. Un thread
/// qui ne répond pas dans ce délai est abandonné (pas de `join()` bloquant)
/// plutôt que de geler l'IHM qui attend l'arrêt de l'enregistrement : mieux
/// vaut relâcher la main et laisser l'utilisateur enregistrer autre chose que
/// de rester bloqué indéfiniment sur un thread en mauvais état.
const SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

/// Joint `handle` en laissant au plus `timeout` ; abandonne (détache) sinon.
fn join_with_timeout(handle: JoinHandle<()>, timeout: Duration, what: &str) {
    let deadline = Instant::now() + timeout;
    while !handle.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    if handle.is_finished() {
        let _ = handle.join();
    } else {
        eprintln!("ssr: {what} ne répond pas, abandon sans bloquer");
    }
}

/// Région de capture (en pixels, dans l'espace de coordonnées renvoyé par
/// `Screen::region_check_pos` — écran absolu pour `Xcap`, frame brute du
/// portail pour `Portal`) à laquelle les clics sont restreints : hors de ce
/// rectangle, un clic ne crée pas d'étape. `None` (par défaut) : tout clic
/// compte, comme avant cette fonctionnalité.
///
/// Partagée (et non figée au démarrage de l'enregistrement) : l'IHM peut la
/// poser ou la changer à tout moment, y compris pendant un enregistrement en
/// cours, par exemple après avoir vu la prévisualisation (cf.
/// `Recorder::preview`).
type Rect = (i32, i32, i32, i32);

#[derive(Clone, Default)]
pub struct CaptureRegion(Arc<Mutex<Option<Rect>>>);

impl CaptureRegion {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pose la région (x, y, largeur, hauteur).
    pub fn set(&self, rect: Rect) {
        if let Ok(mut g) = self.0.lock() {
            *g = Some(rect);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.0.lock() {
            *g = None;
        }
    }

    pub fn get(&self) -> Option<Rect> {
        self.0.lock().ok().and_then(|g| *g)
    }
}

/// Poignée d'enregistrement : tant qu'elle vit, les événements sont capturés.
pub struct Recorder {
    /// Session partagée avec l'IHM (lecture seule côté IHM).
    pub session: Arc<Mutex<Session>>,
    /// Source de capture d'écran active — cf. `Screen::preview` (prévisualisation
    /// pour choisir une région pendant que l'enregistrement tourne déjà).
    screen: Arc<Screen>,
    backend_name: &'static str,
    // `None` après stop()/drop : sa destruction arrête le backend et ferme le canal.
    input: Option<InputHandle>,
    consumer: Option<JoinHandle<()>>,
    // File d'écriture asynchrone. Détruite APRÈS le consumer (cf. `shutdown`)
    // pour drainer les captures encore en attente d'encodage.
    writer: Option<Writer>,
    // Threads du second cliché différé (cf. `schedule_after_capture`) : à
    // joindre AVANT de détruire `writer`, sans quoi le dernier clic de
    // l'enregistrement pourrait perdre son « après » (canal fermé trop tôt).
    pending_after: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl Recorder {
    /// Démarre la capture dans le dossier `dir` (backend choisi automatiquement).
    ///
    /// `progress` reçoit l'action longue en cours (attente de capture, sauvegarde
    /// de l'image) pour affichage par l'IHM.
    pub fn start(
        dir: PathBuf,
        progress: Progress,
        lang: Lang,
        region: CaptureRegion,
        clicks: ClickFeed,
    ) -> std::io::Result<Self> {
        let session = Arc::new(Mutex::new(Session::new(dir, lang)?));
        let backend = input::select();
        let backend_name = backend.name();

        // Source de capture d'écran (sous Wayland : dialogue de consentement du
        // portail à cet instant). Dans un `Arc` : le second cliché différé
        // (cf. `schedule_after_capture`) en a besoin au-delà de la durée d'un
        // seul `on_click`.
        let screen = Arc::new(Screen::new());

        // Détection best-effort des champs de mot de passe (AT-SPI, Linux) :
        // cf. `crate::sensitive`. Même raison de l'`Arc` que `screen`.
        let password_watcher = Arc::new(start_password_watcher());

        // File d'écriture asynchrone : encodage WebP + sauvegarde hors du chemin
        // du clic.
        let writer = Writer::new(progress.clone(), lang);
        let jobs = writer.sender();

        let pending_after = Arc::new(Mutex::new(Vec::new()));

        let (tx, rx) = channel::<InputEvent>();
        let input = backend.start(tx)?;

        let consumer = {
            let session = session.clone();
            let pending_after = pending_after.clone();
            let screen = screen.clone();
            std::thread::Builder::new()
                .name("ssr-consumer".into())
                .spawn(move || {
                    consume(
                        rx,
                        session,
                        progress,
                        screen,
                        password_watcher,
                        jobs,
                        lang,
                        pending_after,
                        region,
                        clicks,
                    )
                })
                .map_err(std::io::Error::other)?
        };

        Ok(Self {
            session,
            screen,
            backend_name,
            input: Some(input),
            consumer: Some(consumer),
            writer: Some(writer),
            pending_after,
        })
    }

    /// Image de prévisualisation de la source de capture active (et son
    /// origine, cf. `Screen::preview`), pour choisir une région sans
    /// interrompre l'enregistrement en cours.
    pub fn preview(&self) -> Option<(image::RgbaImage, i32, i32)> {
        self.screen.preview()
    }

    /// Nom du backend d'entrées actif (diagnostic).
    pub fn backend_name(&self) -> &'static str {
        self.backend_name
    }

    /// Suspend la capture (clics et texte tapé ne créent plus d'étape).
    pub fn pause(&self) {
        if let Ok(mut s) = self.session.lock() {
            s.pause();
        }
    }

    /// Reprend la capture après une pause.
    pub fn resume(&self) {
        if let Ok(mut s) = self.session.lock() {
            s.resume();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.session.lock().map(|s| s.paused).unwrap_or(false)
    }

    /// Arrête la capture et renvoie la session figée.
    pub fn stop(mut self) -> Arc<Mutex<Session>> {
        // Marque l'arrêt AVANT de drainer les événements restants : ainsi le clic
        // sur « Arrêter » (encore en vol dans le canal) n'est pas capturé.
        if let Ok(mut s) = self.session.lock() {
            s.recording = false;
        }
        self.shutdown();
        if let Ok(mut s) = self.session.lock() {
            s.stop();
        }
        self.session.clone()
    }

    fn shutdown(&mut self) {
        // Détruire la poignée ferme le canal -> le consumer sort de sa boucle.
        self.input = None;
        if let Some(c) = self.consumer.take() {
            join_with_timeout(c, SHUTDOWN_JOIN_TIMEOUT, "le thread consommateur");
        }
        // Le consumer est arrêté, mais ses derniers clics peuvent avoir laissé
        // un second cliché différé encore en vol (cf. `schedule_after_capture`) :
        // on attend qu'ils aient déposé leur job avant de fermer le writer.
        let drained = match self.pending_after.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(_) => Vec::new(),
        };
        for handle in drained {
            join_with_timeout(handle, SHUTDOWN_JOIN_TIMEOUT, "un second cliché différé");
        }
        // Plus aucun job ne sera émis : on détruit le writer, ce qui draine
        // les captures restantes puis joint son thread.
        self.writer = None;
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Boucle du thread consommateur : applique chaque événement à la session.
#[allow(clippy::too_many_arguments)]
fn consume(
    rx: Receiver<InputEvent>,
    session: Arc<Mutex<Session>>,
    progress: Progress,
    screen: Arc<Screen>,
    password_watcher: Arc<PasswordWatcher>,
    jobs: Sender<Job>,
    lang: Lang,
    pending_after: Arc<Mutex<Vec<JoinHandle<()>>>>,
    region: CaptureRegion,
    clicks: ClickFeed,
) {
    while let Ok(event) = rx.recv() {
        match event {
            InputEvent::MouseUp { button, pos } => on_click(
                &session,
                button,
                pos,
                &progress,
                &screen,
                &password_watcher,
                &jobs,
                lang,
                &pending_after,
                &region,
                &clicks,
            ),
            InputEvent::KeyDown(key) => on_key_down(&session, key),
            InputEvent::KeyUp(key) => on_key_up(&session, key),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn on_click(
    session: &Arc<Mutex<Session>>,
    button: Button,
    pos: Option<(i32, i32)>,
    progress: &Progress,
    screen: &Arc<Screen>,
    password_watcher: &Arc<PasswordWatcher>,
    jobs: &Sender<Job>,
    lang: Lang,
    pending_after: &Arc<Mutex<Vec<JoinHandle<()>>>>,
    region: &CaptureRegion,
    clicks: &ClickFeed,
) {
    // Court-circuit si l'enregistrement est déjà terminé ou en pause : évite
    // une capture inutile (notamment le clic sur « Arrêter »).
    if !session
        .lock()
        .map(|s| s.recording && !s.paused)
        .unwrap_or(false)
    {
        return;
    }
    // A click on the recorder itself (Stop, the steps list...) is not a step.
    if crate::capture::click_on_own_window(pos) {
        return;
    }

    // Une région de capture est active : hors de son rectangle, le clic ne
    // compte pas du tout (pas d'étape, pas de capture). La position comparée
    // n'est pas forcément `pos` lui-même (`None` sous Wayland/evdev) : cf.
    // `Screen::region_check_pos`.
    let region_rect = region.get();
    let region_hit = region_rect.and_then(|rect| {
        let (x, y) = screen.region_check_pos(pos)?;
        within(rect, x, y).then_some((x, y))
    });
    if region_rect.is_some() && region_hit.is_none() {
        return;
    }

    // Seule partie synchrone au clic : le snapshot de l'écran (grab xcap ou
    // dernière frame du portail). On capture l'état au moment du clic (avant que
    // l'action ne prenne effet), comme un PSR. L'encodage est délégué au writer.
    progress.set(lang.msg_capturing());
    let redact = password_rect(password_watcher);
    let capture = screen.capture_for_click(pos, redact);
    progress.clear();

    let Some((pixels, info)) = capture else {
        return;
    };

    // Enregistre l'étape (avec le nom de fichier réservé) et met la capture en
    // file d'écriture. La session reste à jour dans l'ordre ; le fichier .webp
    // apparaîtra un court instant plus tard.
    let mut s = match session.lock() {
        Ok(s) => s,
        Err(_) => return,
    };
    if !s.recording || s.paused {
        return;
    }
    let name = s.next_screenshot_name();
    let path = s.dir.join(&name);
    // Réserve aussi le nom du second cliché (« après »), de façon optimiste
    // comme pour `name` : le fichier n'existe pas encore, mais l'étape le
    // référence déjà, avant même que `schedule_after_capture` ne l'écrive.
    let after_name = s.next_screenshot_name();
    let after_path = s.dir.join(&after_name);
    s.record_click(button, pos, info, Some(name), Some(after_name));
    // Retour en direct pour l'IHM (cf. `ClickFeed`), seulement si une région
    // est active : sans elle, numéroter chaque clic n'aurait pas de sens.
    if let Some((x, y)) = region_hit {
        let n = s.note_region_hit();
        clicks.set(ClickHit { n, button, x, y });
    }
    drop(s);

    let _ = jobs.send(Job {
        pixels,
        path,
        quality: 55.0,
        redact,
    });

    schedule_after_capture(
        pos,
        screen.clone(),
        password_watcher.clone(),
        jobs.clone(),
        after_path,
        pending_after,
    );
}

/// Programme, dans un thread à part, le second cliché pris `AFTER_CAPTURE_DELAY`
/// après le clic — pour montrer l'état résultant de l'action (ex. formulaire
/// rempli). Le rectangle à flouter (champ de mot de passe) est ré-échantillonné
/// au moment du déclenchement, pas celui du clic : le focus a pu changer
/// pendant le délai.
#[allow(clippy::too_many_arguments)]
fn schedule_after_capture(
    pos: Option<(i32, i32)>,
    screen: Arc<Screen>,
    password_watcher: Arc<PasswordWatcher>,
    jobs: Sender<Job>,
    path: PathBuf,
    pending_after: &Arc<Mutex<Vec<JoinHandle<()>>>>,
) {
    // Sous une rafale de clics, ne pas laisser le nombre de threads "ssr-after"
    // en vol grossir sans borne (cf. `MAX_PENDING_AFTER`) : au-delà, ce clic
    // garde son cliché "avant", mais pas de second. Vérifié avant de créer le
    // thread : une fois celui-ci lancé, il ne serait plus possible de
    // renoncer sans bloquer sur sa capture en cours.
    let Ok(mut guard) = pending_after.lock() else {
        return;
    };
    guard.retain(|h| !h.is_finished());
    if guard.len() >= MAX_PENDING_AFTER {
        return;
    }
    let handle = std::thread::Builder::new()
        .name("ssr-after".into())
        .spawn(move || {
            std::thread::sleep(AFTER_CAPTURE_DELAY);
            let redact = password_rect(&password_watcher);
            if let Some((pixels, _info)) = screen.capture_for_click(pos, redact) {
                let _ = jobs.send(Job {
                    pixels,
                    path,
                    quality: 55.0,
                    redact,
                });
            }
        });
    if let Ok(handle) = handle {
        guard.push(handle);
    }
}

/// Vrai si `(x, y)` tombe dans le rectangle `(rx, ry, rw, rh)`.
fn within(rect: Rect, x: i32, y: i32) -> bool {
    let (rx, ry, rw, rh) = rect;
    x >= rx && y >= ry && x < rx + rw && y < ry + rh
}

fn on_key_down(session: &Arc<Mutex<Session>>, key: Keycode) {
    let mut s = match session.lock() {
        Ok(s) => s,
        Err(_) => return,
    };
    if !s.recording || s.paused {
        return;
    }
    if text::is_shift(&key) {
        s.shift_down = true;
        return;
    }
    if let Some(token) = text::key_to_token(&key, s.shift_down) {
        s.apply_key(token);
    }
}

fn on_key_up(session: &Arc<Mutex<Session>>, key: Keycode) {
    if !text::is_shift(&key) {
        return;
    }
    if let Ok(mut s) = session.lock() {
        if !s.paused {
            s.shift_down = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_includes_the_near_edges_and_excludes_the_far_ones() {
        let rect = (10, 20, 30, 40); // x, y, w, h -> x in [10, 40), y in [20, 60)
        assert!(within(rect, 10, 20), "near edges are inside");
        assert!(within(rect, 39, 59), "just under the far edges");
        assert!(!within(rect, 40, 30), "far x edge is outside");
        assert!(!within(rect, 20, 60), "far y edge is outside");
        assert!(!within(rect, 9, 30), "left of the rect");
        assert!(!within(rect, 20, 19), "above the rect");
    }

    #[test]
    fn capture_region_starts_empty_and_round_trips() {
        let region = CaptureRegion::new();
        assert_eq!(region.get(), None);
        region.set((1, 2, 3, 4));
        assert_eq!(region.get(), Some((1, 2, 3, 4)));
        region.clear();
        assert_eq!(region.get(), None);
    }

    #[test]
    fn click_feed_only_keeps_the_latest_unread_hit() {
        let feed = ClickFeed::new();
        assert!(feed.take().is_none());
        feed.set(ClickHit { n: 1, button: Button::Left, x: 0, y: 0 });
        feed.set(ClickHit { n: 2, button: Button::Right, x: 5, y: 5 });
        let hit = feed.take().expect("a hit was set");
        assert_eq!(hit.n, 2, "the newer hit overwrote the first, unread one");
        assert!(feed.take().is_none(), "read once, nothing left");
    }
}

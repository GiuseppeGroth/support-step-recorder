//! Écriture asynchrone des captures.
//!
//! Au clic, on ne fait que le strict nécessaire (snapshot de l'image brute +
//! métadonnées), poussé dans une file. Un thread dédié se charge du travail
//! coûteux — conversion en RGBA, encodage WebP, écriture disque — sans jamais
//! bloquer la capture d'entrées ni l'IHM.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;

use image::RgbaImage;

use crate::capture::encode_webp;
use crate::progress::Progress;

/// Pixels d'une capture, prêts (ou presque) à encoder.
pub enum Pixels {
    /// Déjà en RGBA (chemin `xcap`).
    Rgba(RgbaImage),
    /// Frame brute du portail (BGRx…), convertie côté writer (chemin Wayland).
    #[cfg(target_os = "linux")]
    Portal(crate::screencast::Frame),
}

/// Un travail d'écriture : une capture à encoder et déposer sur disque.
pub struct Job {
    pub pixels: Pixels,
    pub path: PathBuf,
    pub quality: f32,
    /// Rectangle écran (x, y, largeur, hauteur) d'un champ de mot de passe
    /// détecté par accessibilité (AT-SPI, Linux) au moment du clic, à flouter
    /// dans l'image — `None` si aucun n'est connu. Pour `Pixels::Rgba`, déjà
    /// appliqué en amont (cf. `crate::capture`) ; ce champ n'est alors utilisé
    /// que pour `Pixels::Portal`, dont le recadrage n'a lieu qu'ici.
    pub redact: Option<(i32, i32, i32, i32)>,
}

/// File d'écriture asynchrone. Tant qu'elle vit, un thread consomme les travaux ;
/// à la destruction, la file est fermée puis vidée avant de rendre la main.
pub struct Writer {
    tx: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    /// Démarre le thread d'écriture. `progress` affiche l'activité en cours.
    pub fn new(progress: Progress, lang: crate::i18n::Lang) -> Self {
        let (tx, rx) = channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("ssr-writer".into())
            .spawn(move || run(rx, progress, lang))
            .ok();
        Self {
            tx: Some(tx),
            thread,
        }
    }

    /// Émetteur pour déposer des travaux depuis le thread de capture.
    pub fn sender(&self) -> Sender<Job> {
        self.tx.clone().expect("writer actif")
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Fermer le canal fait sortir le thread une fois la file vidée.
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Boucle du thread : encode et écrit chaque capture, dans l'ordre d'arrivée.
fn run(rx: Receiver<Job>, progress: Progress, lang: crate::i18n::Lang) {
    while let Ok(job) = rx.recv() {
        progress.set(lang.msg_saving_image());
        if let Err(err) = write_job(job) {
            eprintln!("ssr: écriture d'une capture échouée : {err}");
        }
        // On efface seulement si plus rien n'attend, pour ne pas clignoter.
        // (best-effort : une nouvelle capture réaffichera le message).
        progress.clear();
    }
}

fn write_job(job: Job) -> std::io::Result<()> {
    // Off Linux, Pixels only has Rgba and the match is infallible; the portal arm
    // needs it on Linux.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(clippy::infallible_destructuring_match)
    )]
    let image = match job.pixels {
        Pixels::Rgba(img) => img,
        #[cfg(target_os = "linux")]
        Pixels::Portal(frame) => {
            let cursor = frame.cursor();
            // Recadre sur le contenu (retire le noir dont Mutter entoure les
            // captures de fenêtre) ; (x0, y0) = origine du recadrage, pour
            // recaler la position du curseur dans l'image recadrée.
            let (rgba, w, h, x0, y0) = frame
                .to_rgba_cropped()
                .ok_or_else(|| std::io::Error::other("format de frame non géré"))?;
            let mut image = RgbaImage::from_raw(w, h, rgba)
                .ok_or_else(|| std::io::Error::other("dimensions de frame incohérentes"))?;
            // Marque l'endroit du clic (même anneau rouge que sous X11) :
            // indispensable quand la source partagée est tout l'espace de
            // travail (plusieurs écrans), où il n'y a sinon aucun moyen de
            // retrouver où l'action a eu lieu pour la recadrer ensuite.
            if let Some((cx, cy)) = cursor {
                crate::capture::draw_click_marker(&mut image, cx - x0, cy - y0);
            }
            // Floute le champ de mot de passe détecté (AT-SPI), s'il y en a
            // un : même recalage par l'origine du recadrage que le marqueur
            // de clic ci-dessus.
            if let Some((rx, ry, rw, rh)) = job.redact {
                let px0 = (rx - x0).max(0) as u32;
                let py0 = (ry - y0).max(0) as u32;
                let px1 = (rx + rw - x0).max(0) as u32;
                let py1 = (ry + rh - y0).max(0) as u32;
                crate::imaging::pixelate_pixels(&mut image, px0, py0, px1, py1);
            }
            image
        }
    };
    let bytes = encode_webp(&image, job.quality);
    std::fs::write(&job.path, bytes)
}

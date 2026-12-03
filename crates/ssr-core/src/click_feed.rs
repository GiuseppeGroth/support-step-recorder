//! Retour en direct des clics comptés dans une région de capture restreinte
//! (cf. [`crate::recorder::CaptureRegion`]) : le cœur y dépose le dernier
//! clic retenu, l'IHM le lit à chaque frame pour l'afficher brièvement
//! ("1. Clic gauche…") — même schéma que [`crate::progress::Progress`].

use std::sync::{Arc, Mutex};

use crate::input::Button;

/// Un clic retenu par une région de capture : son rang parmi les clics
/// comptés depuis le début de l'enregistrement, le bouton utilisé, et sa
/// position (même espace de coordonnées que la région elle-même — cf.
/// `crate::capture::Screen::region_check_pos`).
#[derive(Clone, Copy, Debug)]
pub struct ClickHit {
    pub n: usize,
    pub button: Button,
    pub x: i32,
    pub y: i32,
}

/// Poignée partagée : cloner donne accès au même dernier clic.
#[derive(Clone, Default)]
pub struct ClickFeed(Arc<Mutex<Option<ClickHit>>>);

impl ClickFeed {
    pub fn new() -> Self {
        Self::default()
    }

    /// Dépose le dernier clic retenu (écrase le précédent s'il n'a pas encore
    /// été lu : seul le plus récent compte pour un retour en direct).
    pub fn set(&self, hit: ClickHit) {
        if let Ok(mut g) = self.0.lock() {
            *g = Some(hit);
        }
    }

    /// Reprend le dernier clic déposé, s'il y en a un encore non lu.
    pub fn take(&self) -> Option<ClickHit> {
        self.0.lock().ok().and_then(|mut g| g.take())
    }
}

//! Session de capture : accumule les étapes et gère le tampon de texte.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};

use crate::model::{Action, Step, WindowInfo};
use crate::text::KeyToken;

/// Une session d'enregistrement vivante.
pub struct Session {
    /// Dossier où sont écrites les captures et le rapport.
    pub dir: PathBuf,
    /// Date de début (pour le rapport).
    pub started_at: DateTime<Local>,
    /// Étapes enregistrées dans l'ordre chronologique.
    pub steps: Vec<Step>,
    /// `true` tant que la capture est active.
    pub recording: bool,
    /// `true` tant que la capture est volontairement suspendue : la session
    /// reste active (`recording` ne change pas) mais clics et texte ne
    /// créent plus d'étape.
    pub paused: bool,
    /// État de la touche Maj (suivi pour la casse du texte saisi).
    pub shift_down: bool,
    /// Langue dans laquelle les descriptions d'étapes sont construites.
    pub lang: crate::i18n::Lang,
    /// Nombre de clics retenus par la région de capture (cf.
    /// `crate::recorder::CaptureRegion`) depuis le début de l'enregistrement
    /// — sert à numéroter le retour en direct ("1. Clic gauche"…). Reste à
    /// 0 si aucune région n'est active.
    pub region_hits: usize,

    start_ms: u128,
    pending_text: String,
    screenshot_counter: usize,
}

impl Session {
    /// Crée une session et son dossier de sortie.
    pub fn new(dir: impl AsRef<Path>, lang: crate::i18n::Lang) -> io::Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            started_at: Local::now(),
            steps: Vec::new(),
            recording: true,
            paused: false,
            shift_down: false,
            lang,
            region_hits: 0,
            start_ms: now_ms(),
            pending_text: String::new(),
            screenshot_counter: 0,
        })
    }

    /// Applique un jeton clavier au tampon de texte courant.
    pub fn apply_key(&mut self, token: KeyToken) {
        match token {
            KeyToken::Insert(s) => self.pending_text.push_str(&s),
            KeyToken::Backspace => {
                self.pending_text.pop();
            }
        }
    }

    /// Vide le tampon de texte en une étape `Text`, s'il n'est pas vide.
    pub fn flush_text(&mut self, window: Option<WindowInfo>) {
        let content = std::mem::take(&mut self.pending_text);
        if content.trim().is_empty() {
            return;
        }
        let action = Action::Text { content };
        self.push_step(action, window, None, None);
    }

    /// Enregistre un clic (le texte en attente est d'abord vidé).
    ///
    /// `after_screenshot` réserve (déjà, de façon optimiste — comme
    /// `screenshot` lui-même) le nom du second cliché pris avec un court
    /// délai après le clic, pour montrer l'état résultant de l'action.
    #[allow(clippy::too_many_arguments)]
    pub fn record_click(
        &mut self,
        button: crate::input::Button,
        global: Option<(i32, i32)>,
        window: Option<WindowInfo>,
        screenshot: Option<String>,
        after_screenshot: Option<String>,
    ) {
        // Le texte tapé avant ce clic constitue une étape distincte qui le précède.
        self.flush_text(window.clone());

        // Position connue sur X11/Windows/macOS ; absente sur Wayland (evdev).
        let pos = global.map(|(x, y)| {
            let (rx, ry) = match &window {
                Some(w) => (x - w.x, y - w.y),
                None => (x, y),
            };
            (x, y, rx, ry)
        });
        let action = match pos {
            Some((x, y, rel_x, rel_y)) => Action::Click {
                button,
                x: Some(x),
                y: Some(y),
                rel_x: Some(rel_x),
                rel_y: Some(rel_y),
            },
            None => Action::Click {
                button,
                x: None,
                y: None,
                rel_x: None,
                rel_y: None,
            },
        };
        self.push_step(action, window, screenshot, after_screenshot);
    }

    /// Compte un clic retenu par la région de capture ; renvoie son rang
    /// (1, 2, 3…) pour le retour en direct.
    pub fn note_region_hit(&mut self) -> usize {
        self.region_hits += 1;
        self.region_hits
    }

    /// Réserve le prochain nom de fichier de capture.
    pub fn next_screenshot_name(&mut self) -> String {
        self.screenshot_counter += 1;
        format!("step-{:04}.webp", self.screenshot_counter)
    }

    /// Stoppe la session et vide le texte restant.
    pub fn stop(&mut self) {
        self.flush_text(None);
        self.recording = false;
    }

    /// Suspend la capture : le texte en attente est d'abord clos comme une
    /// étape à part (une reprise ne doit pas s'y mêler).
    pub fn pause(&mut self) {
        if self.paused {
            return;
        }
        self.flush_text(None);
        self.paused = true;
    }

    /// Reprend la capture après une pause.
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Écrit un instantané de secours *pendant* l'enregistrement (avant tout
    /// `EditorDocument`/magasin d'images), pour qu'un plantage ou un gel
    /// avant l'arrêt (Stop) ne perde pas les étapes déjà capturées. Jusque-là,
    /// l'autosauvegarde ne démarrait qu'à l'ouverture de l'éditeur — bien
    /// après la fin de l'enregistrement, donc inutile en cas de blocage
    /// pendant celui-ci. `workspace_dir` est le dossier du `Workspace` (le
    /// parent de `self.dir`, qui est son sous-dossier `capture`) ; les
    /// chemins d'image des étapes restent de simples noms de fichier dans
    /// `self.dir`, à promouvoir plus tard par
    /// [`crate::editor::EditorDocument::recover`].
    pub fn write_recovery(&self, workspace_dir: &Path, title: impl Into<String>) -> io::Result<()> {
        let data = crate::workspace::RecoveryData {
            metadata: crate::project::ProjectMetadata::new(title, self.lang),
            steps: self.steps.clone(),
            project_path: None,
            dirty: true,
            written_at: Local::now().to_rfc3339(),
            capture_dir: Some(self.dir.clone()),
        };
        let bytes = serde_json::to_vec(&data).map_err(io::Error::other)?;
        std::fs::write(workspace_dir.join(crate::workspace::RECOVERY_FILE), bytes)
    }

    fn push_step(
        &mut self,
        action: Action,
        window: Option<WindowInfo>,
        screenshot: Option<String>,
        after_screenshot: Option<String>,
    ) {
        let now = now_ms();
        let description = Step::build_description(&action, window.as_ref(), self.lang);
        self.steps.push(Step {
            id: Some(uuid::Uuid::new_v4()),
            index: self.steps.len() + 1,
            timestamp_ms: now,
            elapsed_ms: now.saturating_sub(self.start_ms),
            action,
            window,
            screenshot,
            after_screenshot,
            description,
            title_override: None,
            notes: String::new(),
            source: None,
            kind: crate::model::StepKind::Captured,
            edit: None,
        });
    }
}

pub(crate) fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

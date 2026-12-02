//! Langue de l'interface et des rapports (français / anglais / espagnol /
//! allemand).
//!
//! Le cœur produit quelques chaînes destinées à l'utilisateur (descriptions
//! d'étapes, messages de progression, rapport HTML). Elles sont construites au
//! moment de l'affichage/export selon la [`Lang`] choisie, plutôt que figées
//! — y compris pour un enregistrement ou un projet déjà existant : rien
//! n'est figé dans une langue au moment de la capture, donc changer la
//! langue de l'interface change aussi l'affichage d'un guide déjà ouvert.
//!
//! N'écrivez jamais `Lang::Fr | Lang::En | Lang::Es` (ou l'inverse d'un
//! `match` non exhaustif) : le compilateur ne rattraperait pas un nouveau
//! cas oublié. Préférez `pick`/`match` exhaustif sur les quatre variantes.

/// Langue d'affichage.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang {
    /// Français.
    #[default]
    Fr,
    /// Anglais.
    En,
    /// Espagnol.
    Es,
    /// Allemand.
    De,
}

impl Lang {
    /// Toutes les langues disponibles, dans l'ordre d'affichage du sélecteur.
    pub const ALL: [Lang; 4] = [Lang::Fr, Lang::En, Lang::Es, Lang::De];

    /// Détecte la langue depuis l'environnement (`LC_ALL`/`LANG`) : français si
    /// la locale commence par `fr`, espagnol par `es`, allemand par `de`,
    /// anglais sinon.
    pub fn detect() -> Self {
        let v = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_default()
            .to_lowercase();
        if v.starts_with("fr") {
            Lang::Fr
        } else if v.starts_with("es") {
            Lang::Es
        } else if v.starts_with("de") {
            Lang::De
        } else {
            Lang::En
        }
    }

    /// Code ISO court (`"fr"` / `"en"`), pour l'attribut `lang` du HTML.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
            Lang::Es => "es",
            Lang::De => "de",
        }
    }

    /// Retrouve la langue depuis son code (`"fr"`, `"en"`, `"es"`, `"de"`).
    pub fn from_code(code: &str) -> Option<Self> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// Nom de la langue, dans cette langue (pour le sélecteur).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Fr => "Français",
            Lang::En => "English",
            Lang::Es => "Español",
            Lang::De => "Deutsch",
        }
    }

    // --- Messages de progression (barre de statut) ---------------------------

    pub fn msg_capturing(self) -> &'static str {
        self.pick(
            "Capture de l'écran…",
            "Capturing screen…",
            "Capturando la pantalla…", "Bildschirm wird erfasst…",
        )
    }
    pub fn msg_saving_image(self) -> &'static str {
        self.pick(
            "Sauvegarde de l'image…",
            "Saving image…",
            "Guardando la imagen…", "Bild wird gespeichert…",
        )
    }
    pub fn msg_building_html(self) -> &'static str {
        self.pick("Création du HTML…", "Building HTML…", "Creando el HTML…", "HTML wird erstellt…")
    }
    pub fn msg_compressing(self) -> &'static str {
        self.pick("Compression…", "Compressing…", "Comprimiendo…", "Wird komprimiert…")
    }

    /// Choisit la chaîne selon la langue (`fr`, `en`, `es`, `de`).
    pub fn pick(self, fr: &'static str, en: &'static str, es: &'static str, de: &'static str) -> &'static str {
        match self {
            Lang::Fr => fr,
            Lang::En => en,
            Lang::Es => es,
            Lang::De => de,
        }
    }
}

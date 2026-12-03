//! Dialog to restrict recorded clicks to a region: either a rectangle
//! dragged over a live preview of the capture source, or a whole window
//! picked from a list. Clicks outside the chosen region create no step.
//!
//! The rectangle is drawn on a *preview image inside the app* rather than on
//! an overlay on the real screen: under Wayland the compositor gives no app
//! control over window placement on top of others, and the input backend
//! there (`evdev`) reports no absolute screen position either — the preview
//! is the only reliable common ground on both backends (cf.
//! `ssr_core::capture::Screen::preview`/`region_check_pos`).

use eframe::egui;
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use image::RgbaImage;

use ssr_core::model::WindowInfo;

use crate::app::App;
use crate::theme::pal;
use crate::widgets::{self, Kind};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Drag,
    Window,
}

pub struct RegionPicker {
    mode: Mode,
    /// The preview image and its origin (cf. `Screen::preview`); `None` when
    /// no source is available yet (idle, Wayland, before the portal's first
    /// frame).
    preview: Option<(RgbaImage, i32, i32)>,
    texture: Option<egui::TextureHandle>,
    windows: Vec<WindowInfo>,
    drag_start: Option<Pos2>,
    drag_last: Option<Pos2>,
}

impl RegionPicker {
    pub fn new(preview: Option<(RgbaImage, i32, i32)>, windows: Vec<WindowInfo>) -> Self {
        Self {
            mode: Mode::Drag,
            preview,
            texture: None,
            windows,
            drag_start: None,
            drag_last: None,
        }
    }
}

/// Draws the dialog, if open; applies or cancels the choice.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(picker) = &mut app.region_picker else {
        return;
    };
    let lang = app.lang;
    let p = pal(ctx);
    let mut close = false;
    let mut apply: Option<(i32, i32, i32, i32)> = None;
    let mut clear = false;

    egui::Modal::new(egui::Id::unique("region_picker")).show(ctx, |ui| {
        ui.set_min_width(520.0);
        ui.label(
            RichText::new(lang.pick(
                "Restreindre les clics à une région",
                "Restrict clicks to a region",
                "Restringir los clics a una región",
                "Klicks auf einen Bereich beschränken",
            ))
            .size(18.0)
            .strong()
            .color(p.text),
        );
        ui.label(
            RichText::new(lang.pick(
                "Les clics hors de cette zone ne créeront plus d'étape (par ex. : seulement un onglet du navigateur).",
                "Clicks outside this area will no longer create a step (e.g. just one browser tab).",
                "Los clics fuera de esta zona ya no crearán un paso (p. ej., solo una pestaña del navegador).",
                "Klicks außerhalb dieses Bereichs erzeugen keinen Schritt mehr (z. B. nur ein Browser-Tab).",
            ))
            .color(p.text_muted),
        );
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            if ui
                .selectable_label(
                    picker.mode == Mode::Drag,
                    lang.pick("Rectangle sur l'aperçu", "Rectangle on the preview", "Rectángulo en la vista previa", "Rechteck auf der Vorschau"),
                )
                .clicked()
            {
                picker.mode = Mode::Drag;
            }
            if ui
                .selectable_label(
                    picker.mode == Mode::Window,
                    lang.pick("Choisir une fenêtre", "Pick a window", "Elegir una ventana", "Fenster wählen"),
                )
                .clicked()
            {
                picker.mode = Mode::Window;
            }
        });
        ui.separator();

        match picker.mode {
            Mode::Drag => drag_ui(picker, ui, lang, &mut apply),
            Mode::Window => window_list_ui(picker, ui, lang, &mut apply),
        }

        ui.separator();
        ui.horizontal(|ui| {
            if widgets::button(ui, Kind::Secondary, None, lang.pick("Annuler", "Cancel", "Cancelar", "Abbrechen")).clicked() {
                close = true;
            }
            if app.capture_region.get().is_some()
                && widgets::button(
                    ui,
                    Kind::Secondary,
                    None,
                    lang.pick("Supprimer la région", "Remove region", "Quitar la región", "Bereich entfernen"),
                )
                .clicked()
            {
                clear = true;
                close = true;
            }
        });
    });

    if let Some(rect) = apply {
        app.capture_region.set(rect);
        close = true;
    }
    if clear {
        app.capture_region.clear();
    }
    if close {
        app.region_picker = None;
    }
}

fn drag_ui(picker: &mut RegionPicker, ui: &mut egui::Ui, lang: ssr_core::Lang, apply: &mut Option<(i32, i32, i32, i32)>) {
    let Some((img, ox, oy)) = &picker.preview else {
        ui.label(
            RichText::new(lang.pick(
                "Aucun aperçu pour l'instant. Démarrez l'enregistrement, puis revenez choisir la région ici.",
                "No preview yet. Start recording, then come back here to pick the region.",
                "Aún no hay vista previa. Inicia la grabación y vuelve aquí para elegir la región.",
                "Noch keine Vorschau. Starten Sie die Aufnahme und wählen Sie den Bereich dann hier.",
            ))
            .color(pal(ui.ctx()).text_muted),
        );
        return;
    };
    let (ox, oy) = (*ox, *oy);
    let (iw, ih) = (img.width().max(1), img.height().max(1));

    let tex = picker.texture.get_or_insert_with(|| {
        let color = egui::ColorImage::from_rgba_unmultiplied([iw as usize, ih as usize], img.as_raw());
        ui.ctx().load_texture("region-preview", color, egui::TextureOptions::LINEAR)
    });

    let avail = ui.available_width().min(760.0);
    let scale = avail / iw as f32;
    let size = Vec2::new(iw as f32 * scale, ih as f32 * scale);
    let resp = ui.allocate_response(size, Sense::click_and_drag());
    let painter = ui.painter_at(resp.rect);
    painter.image(tex.id(), resp.rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

    if resp.drag_started() {
        picker.drag_start = resp.interact_pointer_pos();
        picker.drag_last = picker.drag_start;
    }
    if let Some(pos) = resp.interact_pointer_pos() {
        picker.drag_last = Some(pos);
    }
    if let (Some(start), Some(cur)) = (picker.drag_start, picker.drag_last) {
        let rect = Rect::from_two_pos(start, cur).intersect(resp.rect);
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(2.0, Color32::from_rgb(235, 30, 30)),
            egui::StrokeKind::Inside,
        );
    }
    if resp.drag_stopped() {
        if let (Some(start), Some(cur)) = (picker.drag_start, picker.drag_last) {
            let rect = Rect::from_two_pos(start, cur).intersect(resp.rect);
            let to_img = |p: Pos2| {
                let local = p - resp.rect.min;
                ((local.x / scale) as i32, (local.y / scale) as i32)
            };
            let (x0, y0) = to_img(rect.min);
            let (x1, y1) = to_img(rect.max);
            let (w, h) = ((x1 - x0).max(8), (y1 - y0).max(8));
            *apply = Some((ox + x0, oy + y0, w, h));
        }
        picker.drag_start = None;
        picker.drag_last = None;
    }
    ui.label(
        RichText::new(lang.pick(
            "Faites glisser sur l'image pour dessiner la zone autorisée.",
            "Drag over the image to draw the allowed area.",
            "Arrastra sobre la imagen para dibujar el área permitida.",
            "Ziehen Sie über das Bild, um den erlaubten Bereich einzuzeichnen.",
        ))
        .size(crate::theme::SIZE_SMALL)
        .color(pal(ui.ctx()).text_faint),
    );
}

fn window_list_ui(picker: &RegionPicker, ui: &mut egui::Ui, lang: ssr_core::Lang, apply: &mut Option<(i32, i32, i32, i32)>) {
    if picker.windows.is_empty() {
        ui.label(
            RichText::new(lang.pick(
                "Aucune fenêtre détectée (souvent le cas sous Wayland) — utilisez plutôt le rectangle sur l'aperçu.",
                "No windows detected (common under Wayland) — use the rectangle on the preview instead.",
                "No se detectaron ventanas (frecuente en Wayland); usa mejor el rectángulo en la vista previa.",
                "Keine Fenster erkannt (unter Wayland häufig) — nutzen Sie stattdessen das Rechteck auf der Vorschau.",
            ))
            .color(pal(ui.ctx()).text_muted),
        );
        return;
    }
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        for w in &picker.windows {
            let label = if w.app_name.is_empty() {
                w.title.clone()
            } else {
                format!("{} — {}", w.title, w.app_name)
            };
            if ui.selectable_label(false, label).clicked() {
                *apply = Some((w.x, w.y, w.width as i32, w.height as i32));
            }
        }
    });
}

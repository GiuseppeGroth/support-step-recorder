//! The screenshot editor: crop, arrows, rectangles, free-hand strokes,
//! pixelation and text labels, drawn directly on the original screenshot and
//! baked into a fresh image only once "Apply" is pressed
//! (`ssr_core::editor::EditorDocument::apply_image_edit`).
//!
//! Annotation coordinates are relative to the *full, original* image
//! (0.0–1.0), not to the crop: the crop only hides part of that same image,
//! here and in the final render, so drawing and cropping in either order
//! land in the same place (see `ssr_core::imaging`).

use eframe::egui;
use egui::{pos2, vec2, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use ssr_core::{Annotation, CropRect, Step};
use uuid::Uuid;

use crate::app::App;
use crate::icons::Icon;
use crate::theme::{self, pal};
use crate::widgets::{self, Kind, Seg};

/// The colour new arrows, rectangles, strokes and text are drawn in;
/// matches `Annotation`'s own default so the live preview looks like the
/// baked result.
const ANNOTATION_COLOR: [u8; 3] = [226, 54, 56];

/// A free-hand point is only kept if it moved at least this far (relative to
/// the image) from the last one kept, so a slow drag does not pile up
/// thousands of near-identical points.
const FREEHAND_MIN_STEP: f32 = 0.004;

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Crop,
    Arrow,
    Rect,
    Freehand,
    Pixelate,
    Text,
}

enum Drag {
    Crop { from: (f32, f32) },
    Arrow { from: (f32, f32) },
    Rect { from: (f32, f32) },
    Pixelate { from: (f32, f32) },
    Freehand { points: Vec<(f32, f32)> },
}

/// A text label being typed, before it is confirmed into an [`Annotation`].
struct PendingText {
    at: (f32, f32),
    buffer: String,
}

/// What is being edited: the step, its original image, and the crop/
/// annotations building up before "Apply".
pub struct ImageEditState {
    pub step_id: Uuid,
    source: String,
    crop: Option<CropRect>,
    annotations: Vec<Annotation>,
    tool: Tool,
    drag: Option<Drag>,
    pending_text: Option<PendingText>,
}

impl ImageEditState {
    /// Start editing `step`'s screenshot: from its existing edit, if any
    /// (so reopening keeps the crop and annotations), else from scratch on
    /// its current screenshot. `None` if the step has no screenshot to
    /// edit.
    pub fn new(step_id: Uuid, step: &Step) -> Option<Self> {
        let (source, crop, annotations) = match &step.edit {
            Some(e) => (e.source.clone(), e.crop, e.annotations.clone()),
            None => (step.screenshot.clone()?, None, Vec::new()),
        };
        Some(Self {
            step_id,
            source,
            crop,
            annotations,
            tool: Tool::Arrow,
            drag: None,
            pending_text: None,
        })
    }

    pub fn into_edit(self) -> ssr_core::ImageEdit {
        ssr_core::ImageEdit {
            source: self.source,
            crop: self.crop,
            annotations: self.annotations,
        }
    }
}

/// Show the editor for `app.image_edit` (a no-op if there is none): the
/// toolbar, then the canvas. `dir` is the folder the step's asset
/// references are relative to (the guide's workspace).
pub fn show(app: &mut App, ui: &mut Ui, dir: &std::path::Path) {
    let Some(mut state) = app.image_edit.take() else {
        return;
    };
    let lang = app.lang;
    let p = pal(ui.ctx());
    let tex = app.textures.full(ui.ctx(), dir, &state.source);

    let mut apply = false;
    let mut cancel = false;
    ui.horizontal_wrapped(|ui| {
        let selected = match state.tool {
            Tool::Crop => 0,
            Tool::Arrow => 1,
            Tool::Rect => 2,
            Tool::Freehand => 3,
            Tool::Pixelate => 4,
            Tool::Text => 5,
        };
        let segs = [
            Seg {
                icon: Some(Icon::Crop),
                label: Some(lang.pick("Recadrer", "Crop", "Recortar", "Zuschneiden")),
                tip: lang.pick(
                    "Glisser pour délimiter la zone à garder",
                    "Drag to set the area to keep",
                    "Arrastra para delimitar la zona a conservar", "Ziehen, um den zu behaltenden Bereich festzulegen",
                ),
            },
            Seg {
                icon: Some(Icon::Arrow),
                label: Some(lang.pick("Flèche", "Arrow", "Flecha", "Pfeil")),
                tip: lang.pick(
                    "Glisser pour dessiner une flèche",
                    "Drag to draw an arrow",
                    "Arrastra para dibujar una flecha", "Ziehen, um einen Pfeil zu zeichnen",
                ),
            },
            Seg {
                icon: Some(Icon::Rect),
                label: Some(lang.pick("Cadre", "Box", "Marco", "Rahmen")),
                tip: lang.pick(
                    "Glisser pour encadrer une zone",
                    "Drag to frame an area",
                    "Arrastra para enmarcar una zona", "Ziehen, um einen Bereich zu umrahmen",
                ),
            },
            Seg {
                icon: Some(Icon::Pen),
                label: Some(lang.pick("Stylo", "Pen", "Lápiz", "Stift")),
                tip: lang.pick(
                    "Glisser pour dessiner à main levée",
                    "Drag to draw free-hand",
                    "Arrastra para dibujar a mano libre", "Ziehen, um freihand zu zeichnen",
                ),
            },
            Seg {
                icon: Some(Icon::Pixelate),
                label: Some(lang.pick("Flouter", "Pixelate", "Difuminar", "Verpixeln")),
                tip: lang.pick(
                    "Glisser pour rendre une zone illisible (nom, e-mail…)",
                    "Drag to make an area unreadable (a name, an email…)",
                    "Arrastra para volver ilegible una zona (nombre, correo…)", "Ziehen, um einen Bereich unkenntlich zu machen (Name, E-Mail…)",
                ),
            },
            Seg {
                icon: Some(Icon::TextTool),
                label: Some(lang.pick("Texte", "Text", "Texto", "Text")),
                tip: lang.pick(
                    "Cliquer pour ajouter une étiquette de texte",
                    "Click to add a text label",
                    "Haz clic para añadir una etiqueta de texto", "Klicken, um eine Textbeschriftung hinzuzufügen",
                ),
            },
        ];
        if let Some(i) = widgets::segmented(ui, &segs, selected) {
            state.tool = match i {
                0 => Tool::Crop,
                1 => Tool::Arrow,
                2 => Tool::Rect,
                3 => Tool::Freehand,
                4 => Tool::Pixelate,
                _ => Tool::Text,
            };
        }
        ui.add_space(6.0);
        ui.add_enabled_ui(state.crop.is_some(), |ui| {
            if widgets::button(
                ui,
                Kind::Ghost,
                Some(Icon::Minus),
                lang.pick("Retirer le recadrage", "Remove crop", "Quitar el recorte", "Zuschnitt entfernen"),
            )
            .clicked()
            {
                state.crop = None;
            }
        });
        ui.add_enabled_ui(!state.annotations.is_empty(), |ui| {
            if widgets::button(
                ui,
                Kind::Ghost,
                Some(Icon::Undo),
                lang.pick(
                    "Retirer la dernière marque",
                    "Remove last mark",
                    "Quitar la última marca", "Letzte Markierung entfernen",
                ),
            )
            .clicked()
            {
                state.annotations.pop();
            }
        });
        ui.add_space(6.0);
        if widgets::button(
            ui,
            Kind::Ghost,
            None,
            lang.pick("Annuler", "Cancel", "Cancelar", "Abbrechen"),
        )
        .clicked()
        {
            cancel = true;
        }
        if widgets::button(
            ui,
            Kind::Primary,
            Some(Icon::Check),
            lang.pick("Appliquer", "Apply", "Aplicar", "Übernehmen"),
        )
        .clicked()
        {
            apply = true;
        }
    });
    ui.add(
        egui::Label::new(
            egui::RichText::new(lang.pick(
                "Ces marques ne remplacent pas la capture d'origine : rouvrez « Modifier l'image » pour les ajuster.",
                "These marks never replace the original screenshot: reopen “Edit image” to adjust them.",
                "Estas marcas nunca remplazan la captura original: vuelve a abrir «Editar la imagen» para ajustarlas.", "Diese Markierungen ersetzen nie den ursprünglichen Screenshot: Öffnen Sie „Bild bearbeiten“ erneut, um sie anzupassen.",
            ))
            .size(theme::SIZE_SMALL)
            .color(p.text_faint),
        )
        .wrap(),
    );
    ui.add_space(4.0);

    match &tex {
        Some(tex) => {
            let size = ui.available_size().max(vec2(40.0, 40.0));
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
            canvas(&mut state, ui, rect, &resp, tex);
        }
        None => {
            ui.label(
                egui::RichText::new(lang.pick(
                    "Image d'origine introuvable.",
                    "Original image not found.",
                    "No se encontró la imagen original.", "Originalbild nicht gefunden.",
                ))
                .color(p.text_faint),
            );
        }
    }

    if apply {
        let id = state.step_id;
        let edit = state.into_edit();
        app.edit(|d| d.apply_image_edit(id, edit));
    } else if !cancel {
        app.image_edit = Some(state);
    }
}

/// Paint the image and the crop/annotation overlay, and turn pointer
/// gestures on `resp` into a new crop rectangle, annotation or text label.
fn canvas(state: &mut ImageEditState, ui: &Ui, rect: Rect, resp: &Response, tex: &egui::TextureHandle) {
    let p = pal(ui.ctx());
    let img = tex.resolution_vec2();
    let fit = fit_scale(img, rect.size());
    let shown = img * fit;
    let image_rect = Rect::from_center_size(rect.center(), shown);

    let to_rel = |pos: Pos2| -> (f32, f32) {
        (
            ((pos.x - image_rect.min.x) / image_rect.width().max(1.0)).clamp(0.0, 1.0),
            ((pos.y - image_rect.min.y) / image_rect.height().max(1.0)).clamp(0.0, 1.0),
        )
    };

    let pointer = ui.input(|i| i.pointer.interact_pos());
    let released = ui.input(|i| i.pointer.any_released() || !i.pointer.any_down());

    if state.tool == Tool::Text {
        if resp.clicked() && state.pending_text.is_none() {
            if let Some(pos) = pointer.filter(|p| rect.contains(*p)) {
                state.pending_text = Some(PendingText {
                    at: to_rel(pos),
                    buffer: String::new(),
                });
            }
        }
    } else if resp.drag_started() {
        if let Some(pos) = pointer.filter(|p| rect.contains(*p)) {
            let from = to_rel(pos);
            state.drag = Some(match state.tool {
                Tool::Crop => Drag::Crop { from },
                Tool::Arrow => Drag::Arrow { from },
                Tool::Rect => Drag::Rect { from },
                Tool::Pixelate => Drag::Pixelate { from },
                Tool::Freehand => Drag::Freehand { points: vec![from] },
                Tool::Text => unreachable!(),
            });
        }
    }

    // A free-hand stroke needs every point along the way, not just where it
    // started and ended.
    if resp.dragged() {
        if let (Some(Drag::Freehand { points }), Some(pos)) = (&mut state.drag, pointer) {
            let here = to_rel(pos);
            if points.last().is_none_or(|last| dist(*last, here) > FREEHAND_MIN_STEP) {
                points.push(here);
            }
        }
    }

    let live_to = pointer.map(to_rel);
    if released {
        if let Some(drag) = state.drag.take() {
            match drag {
                Drag::Crop { from } => {
                    if let Some(to) = live_to {
                        let r = crop_from_points(from, to);
                        if r.w > 0.01 && r.h > 0.01 {
                            state.crop = Some(r);
                        }
                    }
                }
                Drag::Arrow { from } => {
                    if let Some(to) = live_to.filter(|to| dist(from, *to) > 0.01) {
                        state.annotations.push(Annotation::Arrow {
                            from,
                            to,
                            color: ANNOTATION_COLOR,
                        });
                    }
                }
                Drag::Rect { from } => {
                    if let Some(to) = live_to.filter(|to| dist(from, *to) > 0.01) {
                        state.annotations.push(Annotation::Rect {
                            from,
                            to,
                            color: ANNOTATION_COLOR,
                        });
                    }
                }
                Drag::Pixelate { from } => {
                    if let Some(to) = live_to.filter(|to| dist(from, *to) > 0.01) {
                        state.annotations.push(Annotation::Pixelate { from, to });
                    }
                }
                Drag::Freehand { mut points } => {
                    if let Some(to) = live_to {
                        if points.last().is_none_or(|last| dist(*last, to) > FREEHAND_MIN_STEP) {
                            points.push(to);
                        }
                    }
                    if points.len() >= 2 {
                        state.annotations.push(Annotation::Freehand {
                            points,
                            color: ANNOTATION_COLOR,
                        });
                    }
                }
            }
        }
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_SMALL), p.canvas);
    painter.image(
        tex.id(),
        image_rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );

    if let Some(c) = state.crop {
        draw_crop_mask(&painter, image_rect, c, &p);
    }
    for a in &state.annotations {
        draw_annotation(&painter, image_rect, a);
    }
    if let (Some(drag), Some(to)) = (&state.drag, live_to) {
        match drag {
            Drag::Crop { from } => {
                draw_crop_outline(&painter, image_rect, crop_from_points(*from, to), &p);
            }
            Drag::Arrow { from } => {
                draw_annotation(
                    &painter,
                    image_rect,
                    &Annotation::Arrow { from: *from, to, color: ANNOTATION_COLOR },
                );
            }
            Drag::Rect { from } => {
                draw_annotation(
                    &painter,
                    image_rect,
                    &Annotation::Rect { from: *from, to, color: ANNOTATION_COLOR },
                );
            }
            Drag::Pixelate { from } => {
                draw_pixelate_outline(&painter, image_rect, *from, to, &p);
            }
            Drag::Freehand { points } => {
                let mut live = points.clone();
                live.push(to);
                draw_annotation(
                    &painter,
                    image_rect,
                    &Annotation::Freehand { points: live, color: ANNOTATION_COLOR },
                );
            }
        }
    }

    painter.rect_stroke(image_rect, 0.0, Stroke::new(1.0, p.border), StrokeKind::Outside);

    text_input(state, ui, image_rect);
}

/// While a text label is being typed, show an inline input right where it
/// was placed; losing focus (Enter, or a click elsewhere) confirms it,
/// Escape drops it.
fn text_input(state: &mut ImageEditState, ui: &Ui, image_rect: Rect) {
    let Some(at) = state.pending_text.as_ref().map(|t| t.at) else {
        return;
    };
    let p = pal(ui.ctx());
    let screen_pos = image_rect.min + vec2(at.0 * image_rect.width(), at.1 * image_rect.height());
    let mut escape = false;
    let mut lost_focus = false;
    egui::Area::new(egui::Id::unique("image_edit_text_input"))
        .fixed_pos(screen_pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.accent_text))
                .corner_radius(theme::RADIUS_SMALL)
                .inner_margin(4.0)
                .show(ui, |ui| {
                    let Some(pending) = &mut state.pending_text else {
                        return;
                    };
                    let resp = ui.text_edit_singleline(&mut pending.buffer);
                    resp.request_focus();
                    escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    lost_focus = resp.lost_focus();
                });
        });
    if escape {
        state.pending_text = None;
    } else if lost_focus {
        if let Some(pending) = state.pending_text.take() {
            let text = pending.buffer.trim().to_string();
            if !text.is_empty() {
                state.annotations.push(Annotation::Text {
                    at: pending.at,
                    text,
                    color: ANNOTATION_COLOR,
                });
            }
        }
    }
}

/// The scale that fits `img` in `canvas`, never enlarging past 100 %: the
/// editor works in the image's own pixel space, so it never upscales it.
fn fit_scale(img: Vec2, canvas: Vec2) -> f32 {
    if img.x <= 0.0 || img.y <= 0.0 {
        return 1.0;
    }
    (canvas.x / img.x).min(canvas.y / img.y).clamp(0.01, 1.0)
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn crop_from_points(a: (f32, f32), b: (f32, f32)) -> CropRect {
    let x = a.0.min(b.0);
    let y = a.1.min(b.1);
    CropRect {
        x,
        y,
        w: (a.0.max(b.0) - x),
        h: (a.1.max(b.1) - y),
    }
}

fn to_screen_rect(image_rect: Rect, c: CropRect) -> Rect {
    Rect::from_min_size(
        image_rect.min + vec2(c.x * image_rect.width(), c.y * image_rect.height()),
        vec2(c.w * image_rect.width(), c.h * image_rect.height()),
    )
}

/// Dim everything outside the crop, and outline it.
fn draw_crop_mask(painter: &egui::Painter, image_rect: Rect, c: CropRect, p: &theme::Palette) {
    let keep = to_screen_rect(image_rect, c);
    let dim = Color32::from_black_alpha(140);
    let strip = |min: Pos2, max: Pos2| {
        if max.x > min.x && max.y > min.y {
            painter.rect_filled(Rect::from_min_max(min, max), 0.0, dim);
        }
    };
    strip(image_rect.min, pos2(image_rect.max.x, keep.min.y));
    strip(pos2(image_rect.min.x, keep.max.y), image_rect.max);
    strip(pos2(image_rect.min.x, keep.min.y), pos2(keep.min.x, keep.max.y));
    strip(pos2(keep.max.x, keep.min.y), pos2(image_rect.max.x, keep.max.y));
    draw_crop_outline(painter, image_rect, c, p);
}

fn draw_crop_outline(painter: &egui::Painter, image_rect: Rect, c: CropRect, p: &theme::Palette) {
    let r = to_screen_rect(image_rect, c);
    painter.rect_stroke(r, 0.0, Stroke::new(1.5, p.accent_text), StrokeKind::Outside);
}

/// Preview of the area a pixelate drag would flatten: a translucent fill so
/// it reads differently from a crop or rectangle drag.
fn draw_pixelate_outline(painter: &egui::Painter, image_rect: Rect, from: (f32, f32), to: (f32, f32), p: &theme::Palette) {
    let r = to_screen_rect(image_rect, crop_from_points(from, to));
    painter.rect_filled(r, 0.0, Color32::from_white_alpha(40));
    painter.rect_stroke(r, 0.0, Stroke::new(1.5, p.warning), StrokeKind::Outside);
}

fn draw_annotation(painter: &egui::Painter, image_rect: Rect, a: &Annotation) {
    let to_screen = |p: (f32, f32)| image_rect.min + vec2(p.0 * image_rect.width(), p.1 * image_rect.height());
    match a {
        Annotation::Arrow { from, to, color } => {
            let p0 = to_screen(*from);
            let p1 = to_screen(*to);
            let len = (p1 - p0).length();
            if len < 1.0 {
                return;
            }
            let color = Color32::from_rgb(color[0], color[1], color[2]);
            let stroke = (len * 0.012).clamp(2.0, 10.0);
            let head_len = (len * 0.18).clamp(8.0, 40.0);
            let head_w = head_len * 0.8;
            let dir = (p1 - p0) / len;
            let normal = vec2(-dir.y, dir.x);
            let shaft_end = p1 - dir * head_len * 0.6;
            painter.line_segment([p0, shaft_end], Stroke::new(stroke, color));
            let base = p1 - dir * head_len;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    p1,
                    base + normal * (head_w / 2.0),
                    base - normal * (head_w / 2.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Annotation::Rect { from, to, color } => {
            let r = Rect::from_two_pos(to_screen(*from), to_screen(*to));
            let color = Color32::from_rgb(color[0], color[1], color[2]);
            let stroke = (r.width().min(r.height()) * 0.02).clamp(2.0, 8.0);
            painter.rect_stroke(r, 0.0, Stroke::new(stroke, color), StrokeKind::Outside);
        }
        Annotation::Freehand { points, color } => {
            if points.len() < 2 {
                return;
            }
            let color = Color32::from_rgb(color[0], color[1], color[2]);
            let pts: Vec<Pos2> = points.iter().map(|p| to_screen(*p)).collect();
            let span = image_rect.width().max(image_rect.height());
            painter.add(egui::Shape::line(pts, Stroke::new((span * 0.01).clamp(3.0, 10.0), color)));
        }
        Annotation::Pixelate { from, to } => {
            let r = Rect::from_two_pos(to_screen(*from), to_screen(*to));
            // The baked mosaic is only visible once applied; here a
            // translucent fill stands in for it.
            painter.rect_filled(r, 0.0, Color32::from_black_alpha(90));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_white_alpha(120)), StrokeKind::Outside);
        }
        Annotation::Text { at, text, color } => {
            let pos = to_screen(*at);
            let color = Color32::from_rgb(color[0], color[1], color[2]);
            let span = image_rect.width().max(image_rect.height());
            let size = (span * 0.028).clamp(14.0, 64.0);
            let galley = painter.layout_no_wrap(text.clone(), egui::FontId::monospace(size), color);
            let pad = vec2(size * 0.3, size * 0.3);
            let bg = Rect::from_min_size(pos - pad, galley.size() + pad * 2.0);
            painter.rect_filled(bg, 0.0, Color32::from_white_alpha(220));
            painter.galley(pos, galley, color);
        }
    }
}

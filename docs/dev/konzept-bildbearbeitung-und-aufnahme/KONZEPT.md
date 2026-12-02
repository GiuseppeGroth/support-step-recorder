# Konzept: Bildbearbeitung, Live-Werkzeugleiste, Pause-Modus und Fortsetzen von Aufnahmen

> Status: **Konzept vor der Umsetzung** (noch kein Code). Grundlage ist der
> Stand von *Support Step Recorder* (`ssr`) v0.4.0 am 2026-12-02.
> Dieses Dokument beschreibt **was** gebaut werden soll und **warum so**,
> nicht die fertige Implementierung — vergleichbar mit, aber vorgelagert zu,
> `docs/dev/master-guide-editor.md`.

## 1. Ausgangslage

`ssr` nimmt beim Klicken Screenshots auf, aggregiert Tastatureingaben
zwischen zwei Klicks und landet nach **Stop** im Guide-Editor
(`ssr-core/src/editor.rs`, GUI in `ssr-gui/src/review.rs`). Dort lässt sich
heute:

- der Titel/die Konsequenzen einer Schritt-Beschreibung ändern, Notizen
  hinzufügen,
- die Reihenfolge der Schritte ändern, Schritte löschen, mehrere
  Aufnahmen zusammenführen (`import.rs`),
- ein Screenshot an- oder abgehängt werden (`attach_screenshot` /
  `detach_screenshot`),
- eingegebener Text geschwärzt werden (`redact_text`, ersetzt den Inhalt
  durch `•••`).

Was **fehlt** vollständig, und genau das ist der Gegenstand dieses
Konzepts:

1. **Bildbearbeitung** — es gibt keinerlei Pixel-Bearbeitung. Ein Bild wird
   nur ersetzt oder entfernt, nie zugeschnitten oder annotiert.
2. **Live-Werkzeuge während der Aufnahme** — die Aufnahme läuft im
   Hintergrund (`recorder.rs`); das einzige UI währenddessen ist das rote
   Band in `screens.rs::recording_banner` mit Dauer, Schrittzahl und einem
   Stop-Button. Der Text dort sagt es explizit: *„Use the application you
   want to document, then come back here to stop.“* — man muss für jede
   Interaktion mit `ssr` ins Hauptfenster zurückwechseln.
3. **Pause-Modus** — es gibt nur „läuft“ oder „gestoppt“, keinen
   Zwischenzustand.
4. **Fortsetzen einer Aufnahme** — Stop ist endgültig; man landet im
   Editor. Weitere Schritte lassen sich nur über **Import** aus einer
   *anderen*, bereits abgeschlossenen Aufnahme nachträglich einfügen, nicht
   durch Weiterklicken in der Zielanwendung.
5. Die Bild-Assets sind **inhaltsadressiert** (`assets.rs`:
   `assets/<sha256>.<ext>`) und werden von mehreren Schritten/Guides geteilt.
   Das ist für jede neue Bearbeitungsfunktion die zentrale Randbedingung:
   ein bearbeitetes Bild darf das Original **nicht** überschreiben.

## 2. Ziele dieser Überarbeitung

1. Im Editor **zuschneiden** und **Pfeile/Formen/Text** auf den Screenshot
   zeichnen können, nicht-destruktiv und wiederholt bearbeitbar.
2. Eine **Werkzeugleiste**, mit der schon **während der Aufnahme** (nicht
   erst danach im Editor) z. B. ein Pfeil auf den zuletzt aufgenommenen
   Schritt gesetzt werden kann.
3. Einen **sichtbaren Pause-Modus**, der die Aufnahme bewusst anhält und
   dadurch auch die Erkennung von Tastatureingaben zuverlässiger macht.
4. Eine Aufnahme **fortsetzen/wieder aufnehmen** können, statt nach Stop
   nur noch nachträglich importieren zu können.
5. Sicherstellen, dass bearbeitete Bilder beim **Export** genauso
   selbstverständlich funktionieren wie heute unbearbeitete — ohne
   Sonderfall in `export.rs`.

## 3. Abgrenzung (was dieses Konzept *nicht* vorsieht)

- Keine Video-Aufnahme — `ssr` bleibt ein Klick-für-Klick-Screenshot-Tool,
  kein Screencast-Recorder.
- Keine KI-gestützte Texterkennung (OCR) im Bild selbst; „besser erkannt“
  bezieht sich auf die bereits bestehende Tastatur-Aggregation
  (`session.rs`), nicht auf Bildinhalte.
- Keine Mehrbenutzer-/Cloud-Funktionen.

## 4. Baustein A — Nicht-destruktive Bildbearbeitung

### 4.1 Werkzeuge

Für den ersten Umfang: **Zuschneiden**, **Pfeil**, **Rechteck/Rahmen**,
**Freihand-Linie**, **Textmarker (Hervorhebung)**, **Verpixeln/Unschärfe**
(für sensible Bildbereiche, als visuelles Gegenstück zu `redact_text`),
später optional **Texteinblendung** (Callout-Box mit Beschriftung).

### 4.2 Datenmodell: Bearbeitung als Overlay, nicht als Mutation

Jeder `Step` bekommt ein neues, optionales Feld, nach demselben Muster wie
`title_override`/`notes` seinerzeit eingeführt wurden (`#[serde(default)]`,
damit ältere `steps.json`/`.ssrproj` unverändert weiterladen):

```rust
// model.rs — Vorschlag
pub struct Step {
    // … bestehende Felder …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<ImageEdit>,
}

pub struct ImageEdit {
    /// Referenz auf das UNVERÄNDERTE Originalbild (assets/<sha>.<ext>),
    /// nie das bearbeitete Ergebnis.
    pub source: String,
    pub crop: Option<CropRect>,          // relative Koordinaten 0.0–1.0
    pub annotations: Vec<Annotation>,    // Vektordaten, in Reihenfolge gezeichnet
}

pub enum Annotation {
    Arrow   { from: (f32, f32), to: (f32, f32), color: Color, width: f32 },
    Rect    { rect: CropRect, color: Color, width: f32 },
    Freehand{ points: Vec<(f32, f32)>, color: Color, width: f32 },
    Highlight { rect: CropRect, color: Color },
    Pixelate { rect: CropRect, block: u32 },
    Text    { at: (f32, f32), text: String, color: Color, size: f32 },
}
```

Wichtig: Die Annotationen speichern **relative** Koordinaten (0.0–1.0 der
Bildfläche), nicht Pixel. Das macht die Bearbeitung unabhängig von Zoom/
Fenstergröße im Editor und robust, falls später z. B. eine Fenster-Capture
in anderer Auflösung importiert wird.

`step.screenshot` bleibt wie heute ein ganz normaler Asset-Verweis — er
zeigt nach einer Bearbeitung einfach auf ein **neues**, gerendertes Asset
(siehe 4.4). `ImageEdit.source` hält zusätzlich die Referenz auf das
Original, damit „Zuschneiden“ und „Pfeile“ beim erneuten Öffnen des
Bearbeitungswerkzeugs aus dem unveränderten Original neu berechnet werden
können (keine Qualitätsverluste durch wiederholtes Zuschneiden eines schon
zugeschnittenen Bildes, kein Annotations-auf-Annotations-Stapel).

Zwei neue `EditKind`-Varianten (`editor.rs`) für Undo/Redo, die sich nahtlos
in den bestehenden `self.edit(kind, …)`-Mechanismus einfügen:

```rust
EditKind::CropImage,
EditKind::Annotate,
```

Neue `EditorDocument`-Methode, analog zu `attach_screenshot`:

```rust
pub fn apply_image_edit(
    &mut self,
    id: Uuid,
    edit: ImageEdit,
    baked_bytes: &[u8],   // fertig gerendertes PNG/WebP
) -> Result<(), EditError> {
    let (asset_ref, _) = self.assets.put_checked(baked_bytes, MAX_PIXELS)?;
    self.edit(EditKind::Annotate, |_, steps| {
        let s = &mut steps[i];
        s.edit = Some(edit);
        s.screenshot = Some(asset_ref);
        Ok(())
    })
}
```

### 4.3 Bearbeitungs-Oberfläche

Die vorhandene `Viewer`-Komponente (`ssr-gui/src/viewer.rs`) zeichnet
bereits einen Screenshot mit Zoom/Pan über `egui::Painter`. Sie ist die
natürliche Grundlage für einen Bearbeitungs-Canvas: dieselbe
Zoom/Pan-Transformation, zusätzlich eine Werkzeugauswahl (Zeiger, Zuschneiden,
Pfeil, Rechteck, Freihand, Marker, Pixel, Text) und Zeichnen der
`Annotation`-Liste als egui-Shapes **über** der Textur, statt sie ins Pixel
zu backen — WYSIWYG, aber reversibel, bis „Übernehmen“ gedrückt wird.

Ablauf im Editor (`review.rs`):

1. Button „Bild bearbeiten“ an der Schritt-Eigenschaften-Leiste (neben dem
   bestehenden „Bild…“-Knopf) öffnet den Bearbeitungsmodus für den
   gewählten Schritt.
2. Werkzeugleiste oben, Canvas darunter — Zuschneiden per Eckgriffe am
   Rahmen (wie vom Betriebssystem/Bildbetrachtern gewohnt), Formen per
   Ziehen, Farbe/Strichstärke in einer kleinen Palette.
3. „Übernehmen“ rendert `ImageEdit` + Original über die `image`-Kiste (bereits
   Projekt-Abhängigkeit) zu fertigen Pixeln, ruft `apply_image_edit`.
   „Abbrechen“ verwirft, Original bleibt unverändert referenziert.
4. Erneutes Öffnen von „Bild bearbeiten“ liest `step.edit` zurück und lädt
   `edit.source` (nicht das gebackene Bild!) als Grundlage — die
   Annotationen bleiben editierbar, keine Qualitätskaskade.

### 4.4 Rendering & Export — „funktioniert natürlich“

Das ist die Antwort auf die Anforderung, dass bearbeitete Fotos beim Export
genauso funktionieren wie bisher: **Das Backen passiert beim Übernehmen im
Editor, nicht beim Export.** `step.screenshot` ist danach ein ganz normaler,
fertiger Asset-Verweis — exakt das, was `export.rs::export_guide` und
`project::referenced_assets` heute schon lesen und ins ZIP/HTML packen.
`export.rs` braucht **keine einzige Zeile Änderung**. Das reduziert Risiko
und Testaufwand erheblich und ist bewusst so gewählt statt z. B. Crop/
Annotationen erst beim Export zu rendern.

Nebenwirkung, die zu dokumentieren ist: das Original-Asset (`edit.source`)
bleibt im Workspace erhalten, solange der Schritt editierbar sein soll —
`project::referenced_assets` muss beim Speichern/Export **beide** Referenzen
(`screenshot` *und*, falls vorhanden, `edit.source`) als „in Benutzung“
zählen, sonst verschwindet die Bearbeitungsgrundlage beim nächsten Öffnen
des `.ssrproj`. Export selbst schreibt weiterhin nur `screenshot` ins ZIP
(das Original muss dort nicht enthalten sein, nur im Projekt).

## 5. Baustein B — Live-Werkzeugleiste während der Aufnahme

### 5.1 Heutiger Stand

Während der Aufnahme zeigt `screens.rs::recording_banner` ein rotes Band im
**Hauptfenster** von `ssr` mit Dauer/Schrittzahl/Stop. Der Anwender
arbeitet in der *zu dokumentierenden* Anwendung und muss für jede
Interaktion mit `ssr` dorthin zurückwechseln.

### 5.2 Phase 1 — erweiterte Aufnahme-Leiste im Hauptfenster

Kleinster Schritt, keine neuen Fenster: Das rote Band bekommt zusätzlich

- einen **Pause-Knopf** (siehe Baustein C),
- eine Mini-Vorschau des **zuletzt aufgenommenen Schritts** mit den vier
  wichtigsten Annotations-Werkzeugen (Pfeil, Rechteck, Marker, Zuschneiden)
  direkt daneben — ein Klick öffnet denselben Canvas wie in 4.3, vorbelegt
  mit dem letzten Screenshot.

Das deckt „ich kann schon beim Arbeiten einen Pfeil setzen“ für den Fall ab,
dass man ohnehin kurz zu `ssr` wechselt (z. B. weil man sowieso pausieren
will).

### 5.3 Phase 2 (Ausbaustufe) — schwebendes Mini-Overlay

Um wirklich **ohne** Fensterwechsel annotieren zu können, bräuchte es ein
kleines, immer sichtbares Zusatzfenster (egui 0.37 unterstützt mehrere
Viewports über `ViewportBuilder`, inkl. `with_always_on_top()`).

**Wichtiger, zu klärender Punkt, bevor das geplant wird:** `ssr` hat bereits
zwei verschiedene Eingabe-Backends (`device_query` auf X11/Windows/macOS,
rohes `evdev` auf Wayland, siehe `README.md`/`capture.rs`), *weil* Wayland
die passive globale Eingabe-Erfassung normaler Fenster verweigert — aus
demselben Grund ist unter Wayland auch die exakte Positionierung und das
„immer im Vordergrund“ eines zweiten Fensters **nicht garantiert** und von
Compositor zu Compositor (GNOME/KDE/wlroots) unterschiedlich. Phase 2 sollte
daher als **Recherche-Spike pro Plattform** beginnen (X11: unproblematisch;
Windows/macOS: Standard-APIs vorhanden; Wayland: ggf. nur „Fenster rückt in
den Vordergrund, wenn man danach greift“ statt echtes Overlay). Das Ergebnis
bestimmt, ob Phase 2 für alle Plattformen gleich aussieht oder Wayland einen
bewussten Kompromiss braucht (z. B. eine global per `evdev` abgefangene
Tastenkombination, die das Hauptfenster kurz nach vorne holt, statt eines
echten Overlays).

## 6. Baustein C — sichtbarer Pause-Modus

### 6.1 Zweck

Zwei unabhängige Gründe:

1. **Rückmeldung**: aktuell gibt es außerhalb des roten Bands keinen
   Hinweis, ob gerade aufgezeichnet wird — wer kurz etwas Privates eintippt
   oder mit einer Kollegin spricht, landet ungewollt im Guide.
2. **Saubere Text-Grenzen**: `session.rs` aggregiert Tastatureingaben
   *zwischen zwei Klicks* in einen einzigen `Action::Text`-Schritt. Längere,
   mit Pausen unterbrochene Eingaben (z. B. „tippen → kurz nachdenken/
   nachschauen → weitertippen“) landen heute als ein einziger,
   unübersichtlicher Textblock. Eine **bewusste** Pause erzwingt einen
   klaren Schnitt: das bis dahin Aggregierte wird als ein Schritt
   abgeschlossen, danach beginnt ein neuer — unabhängig davon, ob
   dazwischen geklickt wurde.

### 6.2 Technische Umsetzung

- Neuer Zustand in `Session`/`Recorder`: `recording: bool` existiert schon
  (siehe `recorder.rs`); ergänzt um `paused: bool`. Bei `paused == true`
  werden `on_click`/`on_key_down` wie der bereits vorhandene
  `!session.recording`-Kurzschluss übersprungen — **keine** Screenshots,
  **keine** Tastatur-Aggregation währenddessen.
- Beim **Pausieren**: falls ein `Action::Text` gerade aggregiert wird,
  sofort als abgeschlossenen Schritt übernehmen (expliziter Flush), statt
  erst beim nächsten Klick.
- Auslöser: Klick auf den Pause-Knopf im Hauptfenster (Phase 1 reicht dafür
  völlig aus, kein Overlay nötig) **und** optional eine Tastenkombination.
  Letztere ist unter Wayland sogar einfacher als ein Overlay: da der
  `evdev`-Backend ohnehin jeden Tastendruck roh liest, kann eine reservierte
  Kombination (z. B. „Pause/Untbr“-Taste oder eine konfigurierbare
  Kombination) dort abgefangen werden, ohne einen globalen
  Shortcut-Dienst des Compositors zu benötigen.
- Sichtbares HUD: das rote Band wechselt auf Gelb/Grau mit „Pausiert“ und
  einem „Fortsetzen“-Knopf; Dauer-Anzeige pausiert mit.

### 6.3 Nicht verwechseln mit Baustein D

Pause ⇒ dieselbe Aufnahme-Session läuft weiter, nur ohne mitzuschreiben.
Fortsetzen (Baustein D) ⇒ eine **bereits gestoppte** Aufnahme/einen
bereits offenen Guide um neue, frisch aufgezeichnete Schritte erweitern.

## 7. Baustein D — Aufnahme fortsetzen / wieder aufnehmen

### 7.1 Heutiger Workflow

```
Aufnehmen ──Stop──▶ Editor ──Speichern/Export──▶ .ssrproj / .zip
                       ▲
        Importieren ───┘   (aus einer ANDEREN, abgeschlossenen Aufnahme)
```

Stop beendet den `Recorder` endgültig (`recorder.rs::stop` konsumiert
`self`); danach bleibt nur der nachträgliche Import fremder Aufnahmen.

### 7.2 Vorschlag: „Weiter aufnehmen“

Ein neuer Knopf im Editor-Header (`screens.rs`, neben „Neue Aufnahme“):
**„Weiter aufnehmen“** startet einen neuen `Recorder` **für denselben
offenen `EditorDocument`**, statt ein neues Dokument zu erzeugen:

1. `Recorder::start(...)` wie bisher, aber in einem neuen Unterordner des
   bestehenden Workspace (nicht `~/.cache/ssr`, sondern
   `<workspace>/capture-<n>/`), damit nichts mit bereits im `AssetStore`
   liegenden Bildern kollidiert.
2. Wie beim bisherigen `Stop` (`EditorDocument::from_session`) werden die
   neuen Schritte danach **angefügt** statt ein neues Dokument zu
   erzeugen — technisch über den schon vorhandenen
   `insert_steps(position = steps.len(), …)`-Pfad, der auch der Import
   nutzt. Kein neuer Undo-Mechanismus nötig.
3. Während „Weiter aufnehmen“ läuft, zeigt die Oberfläche denselben
   roten Band wie bei einer frischen Aufnahme (inkl. Pause aus Baustein C);
   „Stop“ führt zurück in den Editor, jetzt mit den neuen Schritten am Ende
   der bestehenden Liste.

### 7.3 Abgrenzung zum Import

„Weiter aufnehmen“ erzeugt frische Schritte am *offenen* Dokument ohne den
Umweg über ein exportiertes/gespeichertes Zwischenergebnis. **Import**
bleibt unverändert der Weg, um Schritte aus *fremden, bereits
abgeschlossenen* Aufnahmen/Guides zusammenzuführen. Beide Wege ergänzen
sich, keiner ersetzt den anderen.

## 8. Datenmodell — Gesamtüberblick & Abwärtskompatibilität

| Änderung | Ort | Kompatibilität |
|---|---|---|
| `Step.edit: Option<ImageEdit>` | `model.rs` | `#[serde(default)]` — alte `steps.json` ohne das Feld laden unverändert |
| `EditKind::CropImage`, `EditKind::Annotate` | `editor.rs` | rein additiv, nur Undo-Beschriftung |
| `project.json`: `schema_version` | `project.rs` | bleibt gleich, solange `edit` optional ist; `open_project` lehnt **neuere** Versionen schon heute ab — unverändertes Verhalten |
| Zusätzliches Asset pro bearbeitetem Schritt (Original + gebackenes Bild) | `assets.rs` (unverändert), `project::referenced_assets` (Erweiterung) | referenced_assets muss `edit.source` zusätzlich zu `screenshot` als benutzt zählen |

Kein Format-Bruch nötig — genau das Muster, das `title_override`/`notes`/
`source`/`kind` beim Guide-Editor (siehe `docs/dev/master-guide-editor.md`)
bereits erfolgreich vorgemacht haben.

## 9. Betroffene Dateien (Kurzüberblick für die Umsetzung)

| Datei | Änderung |
|---|---|
| `ssr-core/src/model.rs` | `ImageEdit`, `Annotation`, `CropRect`, `Step.edit` |
| `ssr-core/src/editor.rs` | `EditKind::{CropImage,Annotate}`, `apply_image_edit`, `insert_steps`-Nutzung für „Weiter aufnehmen“ |
| `ssr-core/src/project.rs` | `referenced_assets` zählt `edit.source` mit |
| `ssr-core/src/recorder.rs`/`session.rs` | `paused`-Zustand, Text-Flush bei Pause, Capture-Unterordner für Fortsetzen |
| `ssr-core/src/export.rs` | **keine Änderung** (siehe 4.4) |
| `ssr-gui/src/viewer.rs` | Bearbeitungsmodus: Werkzeugauswahl, Zeichnen der `Annotation`-Liste über der Textur, Zuschneiden-Griffe |
| `ssr-gui/src/review.rs` | Knopf „Bild bearbeiten“, Einbindung des Canvas |
| `ssr-gui/src/screens.rs` | Pause-Knopf + HUD im roten Band, Mini-Werkzeugleiste (Phase 1), „Weiter aufnehmen“ im Editor-Header |
| `ssr-gui/src/app.rs` | neue `Intent`/`Status`-Varianten für Pause und Fortsetzen |
| `ssr-gui/src/textures.rs` | ggf. Zwischenspeicher für die Bearbeitungsvorschau (Original separat von „full“) |

## 10. Risiken & offene Fragen

- **Wayland-Overlay (5.3)**: siehe oben — unbedingt zuerst ein kleiner
  Versuchsaufbau pro Compositor, bevor Phase 2 verbindlich geplant wird.
- **Performance beim Rendern großer Bilder**: Annotieren+Backen bei jedem
  „Übernehmen“ dekodiert/kodiert das Originalbild neu — bei sehr großen
  Fenstern (hochauflösende Monitore) spürbar. Lösung: wie beim bestehenden
  WebP-Schreiben (`writer.rs`) auf einen Hintergrund-Thread auslagern, mit
  Fortschrittsanzeige wie bei Speichern/Export.
- **Lesbarkeit der Annotationsfarben** auf unterschiedlichen
  Screenshot-Hintergründen: feste Standardfarbe (kräftiges Rot, wie bei
  vielen Screenshot-Tools üblich) mit Farbwahl als Zusatzoption, nicht
  Pflichtfeld.
- **Persistenz großer Freihand-Pfade**: Freihand-Punktlisten können
  `.ssrproj` aufblähen; ggf. beim Speichern vereinfachen (Punkt-Reduktion/
  Douglas-Peucker), kein Problem für den ersten Umfang.
- **Lokalisierung**: Die Oberfläche kennt heute `Lang::{Fr, En, Es}`
  (`i18n.rs`), kein Deutsch. Für neue UI-Texte (Pause, Bearbeiten,
  Weiter aufnehmen) entweder gleich alle vier Sprachen pflegen oder bewusst
  auf FR/EN/ES beschränkt lassen und Deutsch als separates, kleineres
  Folge-Ticket behandeln — unabhängig von diesem Konzept, aber naheliegend,
  weil es sonst sofort wieder nachgezogen werden müsste.

## 11. Vorgeschlagene Umsetzungsreihenfolge

1. **Pause-Modus** (Baustein C) — kleinster, in sich geschlossener Schritt,
   nur `Session`/`Recorder` + rotes Band, keine neuen Datenmodelle.
2. **Zuschneiden + Pfeil** (Baustein A, reduzierter Werkzeugumfang) —
   validiert `ImageEdit`/`apply_image_edit` und die Export-Kompatibilität
   (4.4) end-to-end, bevor weitere Werkzeuge dazukommen.
3. **Restliche Annotationswerkzeuge** (Rechteck, Freihand, Marker,
   Pixelate, Text) — reine Erweiterung des `Annotation`-Enums und der
   Canvas-Werkzeugleiste, kein neues Grundgerüst.
4. **Weiter aufnehmen** (Baustein D) — nutzt den bestehenden
   `insert_steps`-Pfad, unabhängig von 2./3.
5. **Live-Werkzeugleiste Phase 1** (5.2) — baut auf 2./3. auf (derselbe
   Canvas, nur ein zusätzlicher Einstiegspunkt).
6. **Live-Werkzeugleiste Phase 2 / Overlay** (5.3) — eigener
   Recherche-Spike, erst danach verbindlich planen.

Jeder Schritt ist für sich nutzbar und testbar, im selben Stil wie die
Abnahme-Tabelle in `docs/dev/master-guide-editor.md` (Automatisierte Tests
in `ssr-core/tests/`, manuelle Prüfung der GUI-Pfade).

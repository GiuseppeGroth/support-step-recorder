# Changelog (Fork)

Änderungen in Giuseppe Groths Fork gegenüber
[Le-Syl21/support-step-recorder](https://github.com/Le-Syl21/support-step-recorder).
Für die Historie des Originalprojekts siehe dessen eigenes Repository.

## 2026-12-02

- **Deutsch als vierte Sprache** der Oberfläche und des exportierten
  HTML-Berichts, neben Französisch, Englisch und Spanisch. Die Sprache ist
  eine einzige globale Einstellung (Dropdown oben), die bei jeder Anzeige neu
  aus dem aktuellen Wert abgeleitet wird — nichts ist in einer Aufnahme fest
  auf eine Sprache festgelegt, daher lassen sich auch bereits vorhandene
  Anleitungen jederzeit auf Deutsch umschalten.
- **Nicht-destruktive Bildbearbeitung** pro Schritt: Zuschneiden, Pfeil,
  Rechteck/Rahmen, Freihand-Stift, Verpixeln/Unschärfe und Text-Beschriftung.
  Der ursprüngliche Screenshot bleibt erhalten, sodass die Bearbeitung
  jederzeit neu angesetzt werden kann; beim Export wird stets das fertige
  (gebackene) Bild verwendet.
- **Pausieren und Fortsetzen der Aufnahme**: ein sichtbarer Pausemodus (damit
  eingegebener Text in Ruhe erkannt werden kann) sowie die Möglichkeit, eine
  bereits beendete/durchgesehene Anleitung erneut aufzunehmen, statt nur neu
  anfangen zu können.
- **Klick-Erkennung unter Wayland bei geteiltem Gesamt-Arbeitsbereich**: die
  Cursor-Position wird jetzt aus den PipeWire-Portal-Metadaten gelesen und
  derselbe rote Ring wie unter X11 direkt ins Bild gezeichnet — auch wenn die
  geteilte Quelle der gesamte Arbeitsbereich (mehrere Bildschirme) ist. Das
  macht es deutlich leichter, nachträglich auf das richtige Fenster
  zuzuschneiden.
- **Fix**: Nach einer Unterbrechung des Bildschirmfreigabe-Streams (z. B.
  durch Sperren des Bildschirms) wird nicht mehr stillschweigend ein
  veralteter Screenshot von vor der Sperre wiederverwendet; stattdessen
  erscheint ein Platzhalter, bis wieder frische Bilder ankommen.

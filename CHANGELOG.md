# Changelog (Fork)

Änderungen in Giuseppe Groths Fork gegenüber
[Le-Syl21/support-step-recorder](https://github.com/Le-Syl21/support-step-recorder).
Für die Historie des Originalprojekts siehe dessen eigenes Repository.

## 2026-12-03

- **Absturzsicherung gegen einen hängenden AT-SPI-Thread**: unter einer
  Klick-Flut konnte der Zugriffsbarkeits-Bus-Thread hängen bleiben, und das
  bisherige blockierende `join()` beim Aufräumen fror dann die ganze
  Anwendung ein (auch wenn das gerade der Hauptthread der Oberfläche war, z. B.
  beim Beenden der Aufnahme). Jeder solche Join hat jetzt ein Zeitlimit und
  lässt den Thread notfalls laufen, statt die App zu blockieren; außerdem
  begrenzt die Aufnahme die Anzahl gleichzeitiger „Nachher"-Screenshot-Threads,
  damit eine Klick-Flut nicht erst dazu führen kann.
- **Absturzsicherung schon während der laufenden Aufnahme**: bisher griff die
  automatische Zwischenspeicherung erst, nachdem eine Aufnahme beendet und der
  Editor geöffnet wurde. Jetzt wird auch während der Aufnahme selbst
  regelmäßig ein Wiederherstellungs-Stand geschrieben, der beim nächsten Start
  angeboten wird, falls die App vorher abgestürzt oder eingefroren ist.
- **Klicks auf einen Bereich beschränken**: ein Rechteck lässt sich auf einer
  Vorschau der Aufnahmequelle aufziehen, oder ein ganzes Fenster aus einer
  Liste wählen — Klicks außerhalb dieses Bereichs erzeugen dann keinen Schritt
  mehr (z. B. nur ein bestimmter Browser-Tab). Jeder gezählte Klick wird kurz
  in der Statusleiste angezeigt ("1. Linksklick" usw.). Der Bereich lässt sich
  jederzeit setzen, ändern oder entfernen, auch während die Aufnahme bereits
  läuft.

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
- **Automatisches Unkenntlichmachen von Passwortfeldern** (Linux, AT-SPI):
  wird beim Klick ein fokussiertes Passwortfeld über den
  Accessibility-Bus erkannt, wird dessen Bereich im Screenshot automatisch
  verpixelt — zusätzlich zum bestehenden manuellen Schwärzen des eingegebenen
  Textes, nicht als Ersatz dafür. Funktioniert zuverlässig für GTK/Qt-Anwendungen;
  bei Electron-/Web-Oberflächen (besonders unter Wayland) ist die
  Bildschirmposition über diesen Bus nicht immer korrekt, sodass ein Feld dort
  im Zweifel unverpixelt bleiben kann.
- **Zweiter Screenshot „danach”** pro Klick-Schritt: zusätzlich zum Bild im
  Moment des Klicks wird mit einer kurzen Verzögerung ein zweites Bild
  aufgenommen, das den resultierenden Zustand zeigt (z. B. das ausgefüllte
  Formular nach der Eingabe). Beide Bilder bleiben erhalten und lassen sich
  im Editor per Umschalter „Vorher”/„Nachher” einzeln ansehen, einzeln aus
  der Anleitung entfernen und werden beide in den HTML-Bericht und das
  Projekt/die ZIP-Anleitung übernommen.
- **Abhängigkeitsprüfung beim Installieren**: `install-linux.sh` prüft jetzt
  vor der Installation, ob die zur Laufzeit benötigten Bibliotheken (X11,
  PipeWire) und Dienste (XDG-Portal für Wayland-Aufnahmen, AT-SPI für die
  Passwortfeld-Erkennung) vorhanden sind, und installiert fehlende Pakete
  automatisch nach (apt getestet; dnf/pacman/zypper als Best-Effort-Fallback).
- **Absturzsicherung mit 7-Tage-Aufbewahrung**: nicht gespeicherte
  Änderungen wurden schon bisher automatisch zwischengespeichert und nach
  einem Absturz zum Wiederherstellen angeboten; neu ist, dass ein
  Wiederherstellungs-Angebot, das 7 Tage lang nicht abgeholt wird,
  automatisch gelöscht wird, statt unbegrenzt liegen zu bleiben. Ein
  entsprechender Hinweis erscheint direkt im Wiederherstellungs-Dialog.

# Spielstände sichern

Holt Spielstände von allen Geräten auf den Rechner. Das Plugin schreibt nichts auf die Geräte; jeder Stand
wird eine eigene Datei, vorhandene Dateien bleiben unangetastet.

## Wo gesucht wird

- **Startordner von Breadbin:** Breadbin legt Disketten beim Start als `Titel_1a2b3c4d.d64` ab. Passt der
  Inhalt nicht mehr zur Prüfsumme im Namen, hat das Spiel darauf gespeichert – das ist ein Spielstand.
- **Weitere Ordner**, die du einträgst: Dort gilt als Spielstand jede Datei nach deinen Mustern, deren Inhalt
  die Bibliothek nicht kennt.

## Einrichten

Unter **Einstellungen …**:

- **Zielordner** – leer = Ordner „Spielstände“ im Datenordner des Plugins.
- **Veränderte Disketten im Startordner sichern** – an oder aus.
- **Weitere Ordner auf Geräten** – Gerät und Ordner, z. B. ein Ordner mit Highscore-Dateien.
- **Dateien in diesen Ordnern** – Muster wie `*.d64` oder `*.sav`.

## Sichern

1. **Spielstände sichern …** drücken.
2. Die **Vorschau** zeigt, was geholt wird. Auswählen und ausführen.
3. Jeder Stand landet mit dem Anfang seiner Prüfsumme im Namen im Zielordner. Ein Stand, der schon gesichert
   ist, wird nicht noch einmal geholt.

Tipp: Unter **Automatik …** lässt sich das Sichern auch regelmäßig starten.

## Rechte

- **Bibliothek lesen** – um zu erkennen, ob eine Datei ein bekanntes Spiel oder ein Spielstand ist.
- **Geräteliste** und **auf Geräten lesen** – um die Ordner der Geräte zu durchsuchen.
- **Pläne für lokale Dateien** – um Spielstände auf den Rechner zu holen. Es entstehen nur neue Dateien.

## Für Plugin-Autoren

Beispiel für `download`-Pläne mit dem Recht `plan.local`, für `library.known` (viele Prüfsummen auf einmal
nachschlagen) und für die Suche über mehrere Geräte. Quelltext: `src/main.rs` (Aktion und Plan),
`src/suche.rs` (was als Spielstand gilt). Die Schnittstelle beschreibt `docs/plugins.de.md`.

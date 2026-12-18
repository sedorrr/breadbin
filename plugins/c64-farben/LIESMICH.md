# C64-Farben

Färbt Breadbin in den Farben der Commodore-Rechner ein. Das Plugin ist eine reine Gestaltung: Es hat kein
eigenes Programm, liest nichts aus deiner Bibliothek und greift auf kein Gerät zu.

## So geht's

1. Plugin mit **Einschalten** aktivieren – Breadbin erscheint sofort im Blau des C64-Startbildschirms.
2. Unter **Einstellungen …** wählen:
   - **Farben:** C64-Startbildschirm (Blau/Hellblau), C128 (Dunkelgrau/Hellgrün), SX-64 (Weiß/Blau),
     grüner Monitor oder **Eigene Farben**.
   - **Eigene Farben: Hintergrund / Schrift:** mit dem Farbwähler frei wählen; gilt, wenn bei „Farben“
     *Eigene Farben* eingestellt ist. Flächen, Linien und Auswahl mischt das Plugin daraus.
   - **Akzentfarbe:** Farbe für Knöpfe, Links und die Auswahl – passend zu den Farben, eine der
     C64-Farben Hellblau, Gelb, Hellgrün, Cyan, Hellrot, Weiß oder eine **eigene Akzentfarbe**
     (Farbwähler darunter).
   - **Knöpfe:** wie Breadbin, eckig, rund oder als **C64-Tasten** (braune Tastenkappen, Hauptknöpfe hell
     wie die Funktionstasten; beim Drücken senkt sich die Taste).
   - **Rahmen:** ein breiter Rand ums Fenster wie der Bildschirmrand des C64.
3. **Speichern** – die Änderung gilt sofort. Schon offene Zusatzfenster (z. B. die Fernbedienung)
   übernehmen sie beim nächsten Öffnen.

Mit **Ausschalten** ist Breadbin wieder in den gewohnten Farben.

## Rechte

- **Oberfläche ergänzen** – nur für das Stylesheet. Kein Programm, kein Zugriff auf Bibliothek oder Geräte.

## Für Plugin-Autoren

Das Plugin zeigt, wie eine Gestaltung Einstellungen bekommt: Felder der Art `choice` und `bool` setzt
Breadbin als Merkmal am `<html>`-Element (`data-c64-farben-palette="c128"`, `data-c64-farben-rahmen="on"`)
und als CSS-Variable (`--c64-farben-palette`); Felder der Art `color` nur als CSS-Variable
(`--c64-farben-grund: #352879`). Das Stylesheet `farben.css` wählt damit seine Farben, z. B.
`:root:root[data-c64-farben-palette="c128"] { --bg: #444444; … }` oder `--bg: var(--c64-farben-grund)`.

Noch mehr ändern? Ordner `c64-farben` kopieren, in `plugin.json` eine eigene `id` vergeben und das
Stylesheet nach Belieben anpassen. Die Farbvariablen (`--bg`, `--panel`, `--text`, `--muted`, `--line`,
`--accent`, `--accent-text`, `--row-hover`, `--row-sel`, `--danger`) sind der verlässliche Weg; Knöpfe
erreichst du über `button`, Hauptknöpfe über `button.primary`.

Die Schnittstelle beschreibt `docs/plugins.de.md` (Abschnitt „Gestaltungs-Plugins“).

Farbwerte: Pepto-Palette.

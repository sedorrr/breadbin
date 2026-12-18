# Abgleich

Gleicht einen Ordner auf dem Rechner oder eine Liste aus Breadbin mit einem Ordner auf einem Gerät ab
(Ultimate, BMC64, BMX, TeensyROM). Neues und Geändertes geht aufs Gerät, Spielstände auf dem Gerät bleiben.
Das Plugin schreibt nie selbst: Es schlägt vor, du siehst eine Vorschau, Breadbin führt aus.

## Einrichten

Unter **Einstellungen …** ein oder mehrere **Profile** anlegen:

- **Name** – erscheint in der Auswahl beim Abgleichen.
- **Quelle** – ein Ordner auf dem Rechner oder eine deiner Listen in Breadbin.
- **Gerät** und **Zielordner auf dem Gerät**, dazu nach Wunsch **weitere Ziele** (andere Geräte oder Ordner).
- **Nur diese Dateien / Nur diese Formate / Auslassen** – Muster wie `*.d64` oder `Demos/*`, leer = alle.
- **Vorhandene Dateien überschreiben**: *nur wenn geändert* (Vorgabe: nur wenn sich die Datei auf dem
  Rechner seit dem letzten Abgleich geändert hat), *nie* oder *immer*.
- **Dateien nur auf dem Gerät**: *vorschlagen (nicht angehakt)* oder *ignorieren*.

Allgemein: **Sicherungsordner** (leer = Datenordner von Breadbin) und **Prüfsumme nach dem Schreiben
kontrollieren** (sicherer, aber langsamer).

## Abgleichen

1. **Abgleichen …** drücken und ein Profil wählen.
2. Die **Vorschau** zeigt jede geplante Änderung. Häkchen setzen oder entfernen, dann ausführen.
   Löschungen sind nie vorangehakt.
3. Hinweise in der Vorschau, z. B. „auf dem Gerät geändert“: Das Gerät hat in diese Datei gespeichert,
   sie wird nicht überschrieben. Mit **In Zukunft ignorieren** fragt der Abgleich bei dieser Datei nicht mehr.

## Sicherheit

- Vor jedem Überschreiben oder Löschen sichert Breadbin die Datei; über **Verlauf …** lässt sich alles
  zurückholen.
- Abgleiche lassen sich unter **Automatik …** auch beim Programmstart oder zu einer Uhrzeit starten. Dann
  gibt es keine Vorschau: Breadbin führt nur angehakte Änderungen aus und löscht nie.

## Rechte

- **Bibliothek lesen** – um eine Liste aus Breadbin als Quelle zu nutzen.
- **Geräteliste** und **auf Geräten lesen** – um den Zielordner mit der Quelle zu vergleichen.
- **Pläne für Geräte** – um Kopieren, Ersetzen und Löschen vorzuschlagen. Ausführen tut Breadbin nach
  deiner Vorschau.

## Für Plugin-Autoren

Das Abgleich-Plugin zeigt den ganzen Weg eines Plans: Wurzeln, feste Gründe, Hinweise ohne Operation,
Zeilenknöpfe in der Vorschau (`ignore`), Profile als `group_list` mit Auswahl vor dem Start (`choose`),
automatische Läufe (`unattended`) und `plan.applied`, mit dem sich das Plugin Größe und Zeit der geschriebenen
Dateien für den nächsten Abgleich merkt. Quelltext: `src/main.rs` (Ablauf), `src/regeln.rs` (Entscheidung je
Datei), `src/filter.rs` (Muster und Formate). Die Schnittstelle beschreibt `docs/plugins.de.md`.

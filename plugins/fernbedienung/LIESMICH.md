# Fernbedienung

Ein eigenes Fenster zum Fernsteuern deiner Geräte (Ultimate, BMC64, BMX, TeensyROM) und des von Breadbin
gestarteten VICE. Das Fenster lässt sich frei verschieben und vergrößern; Lage und Größe bleiben erhalten.

## So geht's

1. Plugin mit **Einschalten** aktivieren, dann **Fernbedienung öffnen …**.
2. Oben das **Ziel** wählen (Gerät oder VICE). **Ziele neu lesen** holt neu eingerichtete Geräte dazu.
3. Bedienen:
   - **Bild** – das laufende Bild des Ziels (wo das Gerät es liefert).
   - **Knöpfe** – *Gewähltes Spiel starten* (das in der Liste markierte Spiel), *Reset*, *Spiel beenden*,
     *Pause / weiter*, *Foto speichern*, *Ausschalten*. Reset und Ausschalten fragen vorher.
   - **Joystick** – Port wählen und Richtungen/Feuer klicken; mit **Pfeiltasten und Leertaste als
     Joystick** steuerst du über die Tastatur.
   - **Tasten** und **Textzeile** – einzelne C64-Tasten drücken oder Text tippen und schicken.
   - **Textknöpfe** – fertige Eingaben wie `LOAD"*",8,1` mit RUN.

Nicht jedes Ziel kann alles; was ein Ziel nicht kann, ist ausgegraut.

## Einstellungen

- **Bild auffrischen alle … ms** – kleiner = flüssiger, aber mehr Netzlast.
- **Ordner für Fotos** – leer = Ordner „Fotos“ im Datenordner des Plugins.
- **Eigene Textknöpfe** – Beschriftung und Text; `\n` im Text steht für RETURN.

Schließt du das Fenster, lässt Breadbin alle gedrückten Eingaben los und beendet das Bild.

## Rechte

- **Geräteliste** – um die Ziele zu kennen.
- **Geräte fernsteuern** – Bild, Eingaben, Reset, Spiel starten und beenden, Ausschalten. Das Plugin bekommt
  dafür keine Passwörter; die Befehle laufen über Breadbin.

## Für Plugin-Autoren

Beispiel für ein eigenes Fenster (`panel`) mit allen Bausteinen: Bild, Joystick, Tastatur, Textzeile und
Knöpfe mit `needs` und `confirm`. Bild, Joystick und Tasten bedient Breadbin selbst; die Knöpfe landen in der
internen Aktion `button` des Plugins, das dann über `control.*` steuert. Quelltext: `src/main.rs`. Die
Schnittstelle beschreibt `docs/plugins.de.md`.

# Merkzettel

Merkt Spiele vor, die du dir später ansehen oder spielen willst. Das Plugin ist zugleich ein Beispiel dafür,
wie Plugins die Oberfläche ergänzen. Es liest nur, was du merkst, und speichert es im eigenen Datenordner.

## So geht's

1. Plugin mit **Einschalten** aktivieren.
2. Ein Spiel merken: in der Detailansicht **📌 Merken** drücken, oder Spiele in der Liste markieren und im
   Rechtsklick-Menü **📌 Merken** wählen. Gemerkt werden alle Fassungen eines Spiels.
3. Gemerkte Spiele finden:
   - **Spalte 📌** in der Liste zeigt das Datum. Ein Klick auf den Spaltenkopf sortiert, die gemerkten
     Spiele stehen dann oben.
   - **Karte „Merkzettel“** in der Seitenleiste zeigt die Anzahl und die neuesten 100 Spiele. Ein Klick auf
     einen Titel öffnet das Spiel. Die Karte lässt sich wie die übrigen Abschnitte einklappen.
   - **Abschnitt „Merkzettel“** in der Detailansicht sagt, seit wann das Spiel gemerkt ist.
4. Wieder entfernen: **Nicht mehr merken** (Detailansicht oder Rechtsklick). **Merkzettel leeren** auf der
   Karte entfernt alle.

## Gut zu wissen

- Ausschalten blendet Spalte, Karte und Knöpfe aus; der Merkzettel bleibt gespeichert und ist beim
  Wiedereinschalten wieder da.
- Gespeichert wird in `merkzettel.json` im Datenordner des Plugins.

## Rechte

- **Oberfläche ergänzen** – für Spalte, Karte, Abschnitt und Knöpfe. Mehr braucht das Plugin nicht: Es liest
  weder Bibliothek noch Geräte.

## Für Plugin-Autoren

Der Merkzettel nutzt alle Teile von `ui.extend`: Aktionen mit Kontext `selection` (Knöpfe bei Spielen), eine
Spalte mit Sortierschlüssel (`ui.set_values` mit `{"text", "sort"}`), einen Abschnitt in der Detailansicht
(interne Aktion `info`) und eine Karte mit anklickbaren Spielen (`ui.set_card` mit `games`). Quelltext:
`src/main.rs`, rund 300 Zeilen – eine gute Vorlage für eigene Plugins. Die Schnittstelle beschreibt
`docs/plugins.de.md`.

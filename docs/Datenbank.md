# Datenbank der App / The app's database

*English below.*

Breadbin speichert die Bibliothek in einer SQLite-Datei `spiele.sqlite` im Datenordner der App (macOS:
`~/Library/Application Support/de.dersedor.breadbin/`, Windows: `%APPDATA%\de.dersedor.breadbin\`, Linux:
`~/.local/share/de.dersedor.breadbin/`, tragbare Windows-Fassung: `BreadbinData` neben der exe). Bilder liegen
daneben im Ordner `media/`, Kopien für den Emulator in `emulator/`.

Die Datenbank ist Arbeitsspeicher der App, keine Schnittstelle: Zum Weitergeben gibt es das Austauschformat
(`Austauschformat.md`), zum Sichern „Bibliothek sichern …“ (ZIP mit Datenbank, SID-Datei und Bildern).

## Version des Aufbaus

- Die Version steht in `PRAGMA user_version` (`SCHEMA_VERSION` in `core/src/db.rs`). Datenbanken bis 0.9.4 haben 0;
  jede Fassung ab der Einführung (nach 0.9.4) hebt sie beim Öffnen auf die eigene Version.
- **Neue Spalten und Tabellen** kommen ohne neue Version dazu: Beim Öffnen baut Breadbin fehlende Spalten ein
  (`ALTER TABLE … ADD COLUMN` mit Vorgabewert) und legt fehlende Tabellen an. Ältere Fassungen kennen sie nicht
  und lassen sie in Ruhe.
- **Die Version steigt nur**, wenn eine ältere Fassung die Datenbank falsch lesen oder beim Schreiben beschädigen
  würde – etwa wenn eine Spalte eine andere Bedeutung bekommt oder eine Tabelle ersetzt wird.
- Eine Fassung öffnet keine Datenbank mit **höherer** Version: Sie zeigt beim Start eine Meldung („Bibliothek
  stammt aus einer neueren Fassung“) und beendet sich, statt Daten kaputtzuschreiben. Ebenso lehnt
  „Sicherung zurückspielen …“ eine Sicherung mit neuerer Datenbank ab.
- Die Version des Austauschformats (`breadbin-share`, Version 1) ist davon unabhängig.

## Tabellen (Version 2)

| Tabelle | Inhalt |
| --- | --- |
| `sources` | Quellen: Ordner, Netzlaufwerke, Gerätesticks (`kind`, `location`, Schnellscan, `platform` als Vorgabe für alles, was sich nicht selbst ausweist) |
| `contents` | je Inhalt (Spieldatei, bei ZIP das ausgepackte Abbild) Prüfsummen, Größe, Format, Name im Abbild, technische Angabe (`detail`, deutsch gespeichert), geltende Plattform und Modell (`platform`, Standard `c64`, dazu `c16` = C16/Plus4, `vc20` = VC20 und `amiga`; `model` leer = Vorgabe, sonst `plus4`/`c16`, beim VC20 die Speicherstufe, beim Amiga `a500`, `a500plus`, `a600`, `a1000`, `a1200`, `a2000`, `a4000`, `cd32`), Rechner laut Dateikopf (`detected`) |
| `platform_choice` | Angabe des Nutzers zu Plattform und Modell je Inhalt (leer = automatisch) |
| `entries` | Verzeichnis eines Abbilds (Dateinamen auf der Diskette) |
| `files` | Fundorte: Quelle, Pfad, ZIP-Mitglied, Titel/Jahr/Herausgeber aus dem Dateinamen, Ordner für Diskettenreihen |
| `metadata` | Angaben je Inhalt: `provider` (`screenscraper`, `own`, `own:edited`, `shared`), Status, Titel, Jahr, Genres, Beschreibung DE/EN, Art (`kind`, NULL = Spiel), Gruppe (`grp`), Party, Platz, Zusatzhardware (`requires`, z. B. `upic,reu16m`, seit 0.9.10), Herkunft `history` (JSON, nur Gemeinschaftsangaben) … |
| `media` | Bilder je Inhalt (`sstitle`, `ss`, `ss2`–`ss4`, `box-2D`) → Datei in `media/` |
| `settings` | Einstellungen als Schlüssel/Wert |
| `favorites`, `notes` | Favoriten; Bewertung 0–5, „durchgespielt“, Notiz |
| `lists`, `list_items` | eigene Listen |
| `emu_game_options` | Emulator-Optionen je Spiel und Emulatorfamilie |
| `ungrouped` | vom Nutzer aus einer Gruppe gelöste Fassungen |
| `submitted` | Fingerabdruck des zuletzt Eingesandten je Inhalt |
| `proposals` | an ScreenScraper geschickte Vorschläge |
| `launches` | Starts (Gerätename bzw. „Emulator“, Zeit) |
| `devices` | Geräte: Adresse, Art (`ultimate`, `bmc64`, `teensyrom`, `bmx`), Startordner, MAC, Kennung |

Schlüssel für Spiele ist überall die SHA-1 des Inhalts, nicht eine laufende Nummer – so überstehen eigene Angaben,
Listen und Bewertungen einen Neuscan.

## SID-Musik (eigene Datei, seit 0.9.10)

SIDs stehen in `spiele.sids.sqlite` neben der Spieledatenbank; Breadbin hängt sie beim Öffnen als Schema `sid` an
(`ATTACH`). Sie gehören zur Bibliothekssicherung, aber nie ins Austauschformat; die Spieledatenbank merkt sich nur
das Häkchen je Quelle (`sources.sids`) und von Hand gewählte Begleitdateien (`settings`: `sid_songlengths_path`,
`sid_stil_path`).

| Tabelle | Inhalt |
| --- | --- |
| `sids` | je SID (Schlüssel MD5 der ganzen Datei, wie in den HVSC-Songlängen): SHA-1, Größe, PSID/RSID, Version, Titel, Autor, Released, Jahr, Stücke, Startstück, SID-Modell je Chip, Zahl der Chips, PAL/NTSC |
| `sid_files` | Fundorte: Quelle, Pfad, Größe, Änderungszeit, MD5 |
| `sid_lengths` | Länge je Stück in Sekunden (aus `Songlengths.md5`) und HVSC-Pfad aus deren Kommentarzeilen |
| `sid_stil` | STIL-Eintrag je HVSC-Pfad (Datei oder Ordner) |
| `sid_favorites` | Favoriten |
| `sid_meta` | Stand der eingelesenen Begleitdateien (Pfad, Größe, Änderungszeit) |

---

## Plattformen (Version 2)

`contents.platform` und `contents.model` sind berechnet (`refresh_platforms` in `core/src/db.rs`), der Vorrang ist:
Angabe des Nutzers (`platform_choice`) → eindeutiger Dateikopf (`detected`: Modul- und Bandabbilder) →
Gemeinschaftsdaten → Quelle (`sources.platform`) → C64. Die Ladeadresse entscheidet nie: `$1001` haben C16 und VC20
gemeinsam. Bekannte Plattformen stehen in `PLATFORMS`. Vor der Umstellung einer Bibliothek von Version 1 legt Breadbin
die Kopie `<name>.vor-version-2.sqlite` daneben; Fassungen bis 0.9.10 öffnen eine umgestellte Bibliothek nicht mehr.

# English

Breadbin keeps the library in an SQLite file `spiele.sqlite` in the app's data folder (paths as above; the portable
Windows version uses `BreadbinData` next to the exe). Pictures are in `media/`, emulator copies in `emulator/`. The
database is the app's working store, not an interface: use the exchange format (`Austauschformat.md`) to share data
and “Back up library …” to save it.

**Schema version:** stored in `PRAGMA user_version` (`SCHEMA_VERSION` in `core/src/db.rs`); databases up to 0.9.4
have 0, every version since raises it to its own on opening. New columns and tables are added without a new version
(missing columns are added with a default, missing tables created; older versions leave them alone). The version
only goes up when an older Breadbin would misread or damage the database, e.g. a column changes meaning or a table is
replaced. A Breadbin version never opens a database with a higher version: it shows a message at start (“library
comes from a newer version”) and quits instead of corrupting data; “Restore backup …” refuses such backups too. The
exchange format (`breadbin-share`, version 1) is versioned separately.

**Platforms (version 2):** `contents.platform` (`c64`, `c16` = C16/Plus4, `vc20` = VC20, `amiga`) and `contents.model` are computed, in this
order: the user's choice (`platform_choice`) → an unambiguous file header (`detected`: cartridge and tape images) →
community data → source (`sources.platform`) → C64. The load address never decides (`$1001` is shared by the C16 and the
VIC-20). Before upgrading a version 1 library Breadbin writes the copy `<name>.vor-version-2.sqlite` next to it;
versions up to 0.9.10 no longer open an upgraded library.

**Tables (version 2):** see the table above – `sources`, `contents`, `platform_choice`, `entries`, `files`, `metadata`, `media`,
`settings`, `favorites`, `notes`, `lists`, `list_items`, `emu_game_options`, `ungrouped`, `submitted`, `proposals`,
`launches`, `devices`. Games are keyed by the SHA-1 of the content everywhere, not by running numbers, so your own
details, lists and ratings survive a rescan.

**SID music (separate file, since 0.9.10):** SIDs live in `spiele.sids.sqlite` next to the game database, attached as
schema `sid` when opening (tables `sids`, `sid_files`, `sid_lengths`, `sid_stil`, `sid_favorites`, `sid_meta`, see the
German table above). They are part of the library backup but never go into the exchange format; the game database
only keeps the per-source switch (`sources.sids`) and hand-picked companion files (`settings`: `sid_songlengths_path`,
`sid_stil_path`).

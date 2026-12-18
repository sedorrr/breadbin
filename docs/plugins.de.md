# Breadbin-Plugins – Handbuch für Entwickler

*English version: [plugins.md](plugins.md)*

Diese Anleitung beschreibt die Plugin-Schnittstelle von Breadbin (Protokoll 1, ab Breadbin 0.9.9): wie ein
Plugin aufgebaut ist, wie es mit Breadbin spricht, was es darf und wie es die Oberfläche ergänzt. Wie man
Plugins *benutzt*, steht im Handbuch der App (Abschnitt „Erweiterungen“) und in der Anleitung jedes Plugins.

## Inhalt

1. [Grundidee](#grundidee)
2. [Schnellstart: ein Plugin in Python](#schnellstart-ein-plugin-in-python)
3. [Plugin-Ordner und Installation](#plugin-ordner-und-installation)
4. [Lebenslauf eines Plugin-Prozesses](#lebenslauf-eines-plugin-prozesses)
5. [plugin.json im Einzelnen](#pluginjson-im-einzelnen)
6. [Rechte](#rechte)
7. [Protokoll](#protokoll)
8. [Methoden von Breadbin (Plugin → Breadbin)](#methoden-von-breadbin-plugin--breadbin)
9. [Ergebnis einer Aktion](#ergebnis-einer-aktion)
10. [Pläne: Dateien ändern](#pläne-dateien-ändern)
11. [Automatische Läufe](#automatische-läufe)
12. [Fernsteuerung und eigene Fenster](#fernsteuerung-und-eigene-fenster)
13. [Oberfläche erweitern](#oberfläche-erweitern)
14. [Gestaltungs-Plugins](#gestaltungs-plugins)
15. [Anleitung zum Plugin](#anleitung-zum-plugin)
16. [Plugins in Rust: das SDK](#plugins-in-rust-das-sdk)
17. [Fehlersuche](#fehlersuche)
18. [Grenzen auf einen Blick](#grenzen-auf-einen-blick)
19. [Mitgelieferte Plugins als Beispiele](#mitgelieferte-plugins-als-beispiele)

## Grundidee

Ein Plugin ist ein **eigenes Programm** in beliebiger Sprache (Rust, Python, Go, …). Breadbin startet es,
spricht mit ihm über stdin/stdout und beendet es wieder. Es gibt keine Bibliothek, die man einbinden muss:
Wer JSON lesen und schreiben kann, kann ein Plugin bauen.

**Grundsatz: Das Plugin liest und schlägt vor, Breadbin schreibt.**

- Ein Plugin bekommt **keine Gerätepasswörter** und öffnet keine eigenen Verbindungen zu Geräten. Es liest
  über Methoden von Breadbin (Ordner auflisten, Prüfsumme bilden, Bibliothek durchsuchen).
- Will ein Plugin Dateien ändern, liefert es einen **Plan**. Breadbin prüft ihn, zeigt ihn als Vorschau, sichert
  jede Datei, die überschrieben oder gelöscht wird, und hält alles im **Verlauf** fest, von wo es sich
  zurückholen lässt.
- Was ein Plugin in der Oberfläche ergänzt (Spalten, Karten, Knöpfe, Fenster), **zeichnet Breadbin selbst**.
  Plugins liefern Daten, nie HTML oder JavaScript. Einzige Ausnahme ist ein Stylesheet (CSS), das nur die
  Gestaltung ändert.
- Jedes Plugin ist anfangs **ausgeschaltet**. Beim Einschalten zeigt Breadbin, welche Rechte es anfordert.
  Methoden ohne angefordertes Recht lehnt Breadbin ab.

Ein Plugin läuft trotzdem als normales Programm mit den Rechten des Nutzers – es könnte am Breadbin vorbei
auf Dateien zugreifen. Die Rechte regeln, was es *über Breadbin* darf; vertrauen muss man ihm dennoch.

## Schnellstart: ein Plugin in Python

Im Ordner [`beispiel-plugin`](beispiel-plugin) liegt ein vollständiges Plugin ohne Fremdbibliotheken. Es hat
vier Aktionen: „Übersicht …“ zeigt Geräte und Listen, „Titel zeigen“ erscheint bei markierten Spielen und
listet deren Titel, „Formate zählen“ steht an jeder Liste (Dialog „Listen verwalten …“), „Geräteangaben“ im
⋯-Menü jedes Geräts. Die `plugin.json` unten ist gekürzt.

`plugin.json`:

```json
{
  "protocol": 1,
  "id": "beispiel",
  "version": "1.0.0",
  "name": {"de": "Beispiel", "en": "Example"},
  "description": {"de": "Zeigt Geräte und Listen …", "en": "Shows devices and lists …"},
  "run": {"interpreter": "python3", "script": "main.py"},
  "permissions": ["devices.read", "library.read"],
  "actions": [
    {"id": "overview", "context": "global", "label": {"de": "Übersicht …", "en": "Overview …"}},
    {"id": "titles", "context": "selection", "label": {"de": "Titel zeigen", "en": "Show titles"}}
  ],
  "settings": [
    {"key": "greeting", "type": "string", "label": {"de": "Begrüßung", "en": "Greeting"}, "default": "Hallo"}
  ]
}
```

Das Herz von `main.py` ist eine Schleife über die Zeilen von stdin. Jede Zeile ist eine JSON-RPC-Nachricht;
die Antwort ist wieder eine Zeile auf stdout:

```python
for line in sys.stdin:
    msg = json.loads(line)
    if msg["method"] == "initialize":
        reply(msg["id"], {"protocol": 1})
    elif msg["method"] == "action.run":
        reply(msg["id"], run(msg["params"]["action"], msg["params"].get("context") or {}))
    elif msg["method"] == "shutdown":
        reply(msg["id"], None)
        break
```

Während `action.run` darf das Plugin selbst fragen, z. B. `call("devices.list")`: Anfrage mit eigener `id`
schicken und die nächste Zeile mit derselben `id` als Antwort lesen. Wie das in 15 Zeilen geht, zeigt
`call()` in `main.py`.

Ausprobieren: Ordner `beispiel-plugin` in den Plugin-Ordner von Breadbin kopieren (der Pfad steht unten im
Abschnitt „Erweiterungen“), Breadbin neu öffnen, Plugin einschalten, „Übersicht …“ drücken. `python3`
muss auf dem Rechner im Suchpfad liegen (unter Windows ggf. `"interpreter": "python"` oder `"py"`).

## Plugin-Ordner und Installation

```
plugins/
  mein-plugin/
    plugin.json      Pflicht: Beschreibung des Plugins
    mein-plugin      Programm (oder main.py, mein-plugin.exe …)
    LIESMICH.md      Anleitung (optional)
    theme.css        Stylesheet (optional)
```

- **Eigene Plugins** liegen im Ordner `plugins` im Datenordner von Breadbin. Den genauen Pfad zeigt der
  Abschnitt „Erweiterungen“. Breadbin liest den Ordner jedes Mal, wenn es die Plugins auflistet; taucht ein
  neues Plugin nicht auf, Breadbin neu starten.
- **Mitgelieferte Plugins** liegen in den Ressourcen der App. Gibt es eine Kennung (`id`) doppelt, gewinnt
  das mitgelieferte; der zweite Ordner erscheint als „Defekt“ mit Begründung.
- Ein Ordner, dessen `plugin.json` sich nicht lesen oder prüfen lässt, erscheint ebenfalls als „Defekt“ mit
  der Fehlermeldung – praktisch beim Entwickeln.
- Breadbin installiert **nichts aus dem Netz**. Plugins weitergeben heißt: Ordner als ZIP verschicken.
- Jedes Plugin bekommt einen **eigenen Datenordner** `<Datenordner>/plugin-data/<id>`; Breadbin legt ihn an und
  nennt ihn in `initialize`. Dort darf das Plugin speichern, was es will (Zustand, Merklisten, Caches).
- Einstellungen und Ein/Aus speichert Breadbin selbst; sie bleiben beim Aktualisieren des Plugin-Ordners
  erhalten.

## Lebenslauf eines Plugin-Prozesses

Breadbin startet das Programm **für jeden Aufruf neu** und beendet es danach. Ein Plugin soll also keinen
Zustand im Speicher erwarten, sondern ihn im Datenordner ablegen.

| Anlass | Ablauf |
| --- | --- |
| Aktion ohne Plan | starten → `initialize` → `action.run` → `shutdown` |
| Aktion mit Plan | starten → `initialize` → `action.run` (liefert Plan) → Vorschau beim Nutzer; Zeilenknöpfe der Vorschau rufen weitere `action.run` im **selben** Prozess → nach dem Ausführen `plan.applied` → `shutdown`. Verwirft der Nutzer die Vorschau, nur `shutdown`. |
| Aktion mit Fenster (`panel`) | starten → `initialize` → `action.run` (liefert Fenster) → der Prozess **bleibt am Leben**, solange das Fenster offen ist; Knöpfe im Fenster rufen `action.run` im selben Prozess. Stürzt er ab, startet Breadbin ihn beim nächsten Knopf neu. Fenster zu → `shutdown`. |
| Abschnitt in der Detailansicht | starten → `initialize` → `action.run` → `shutdown`, bei jedem Aufklappen |
| Automatischer Lauf | wie „Aktion mit Plan“, aber ohne Vorschau (siehe [Automatische Läufe](#automatische-läufe)) |

Zeiten:

- `initialize` muss innerhalb von **10 s** beantwortet sein, sonst bricht Breadbin mit einer Fehlermeldung ab.
- `action.run` hat keine feste Zeitgrenze. Drückt der Nutzer „Abbrechen“, schickt Breadbin `$/cancel`
  und beendet das Programm nach **5 s** hart, falls es dann noch läuft.
- Auf `shutdown` wartet Breadbin höchstens **3 s**, danach wird das Programm beendet.

Breadbin startet das Programm mit dem Plugin-Ordner als Arbeitsverzeichnis; unter Windows ohne
Konsolenfenster.

## plugin.json im Einzelnen

```json
{
  "protocol": 1,
  "id": "mein-plugin",
  "version": "1.0.0",
  "name": {"de": "Mein Plugin", "en": "My plugin"},
  "description": {"de": "…", "en": "…"},
  "author": "…",
  "license": "GPL-3.0-or-later",
  "help": {"de": "LIESMICH.md", "en": "README.md"},
  "run": {"windows": "mein-plugin.exe", "macos": "mein-plugin", "linux": "mein-plugin"},
  "permissions": ["library.read"],
  "actions": [ … ],
  "settings": [ … ],
  "ui": { … }
}
```

| Feld | Pflicht | Bedeutung |
| --- | --- | --- |
| `protocol` | ja | Immer `1`. Andere Werte lehnt Breadbin ab. |
| `id` | ja | Kennung, nur `a-z`, `0-9`, `-`, `_`, höchstens 64 Zeichen. Darf sich nie ändern (Einstellungen, Datenordner und Spaltenwerte hängen daran). |
| `version` | ja | Freier Text, z. B. `1.2.0`. |
| `name` | ja | Angezeigter Name. |
| `description` | nein | Ein, zwei Sätze. Die Liste zeigt zwei Zeilen, das Anleitungsfenster alles. |
| `author`, `license` | nein | Erscheinen im Anleitungsfenster. |
| `help` | nein | Anleitung je Sprache, siehe [Anleitung zum Plugin](#anleitung-zum-plugin). |
| `run` | ja¹ | Wie das Programm gestartet wird. |
| `permissions` | nein | Liste der [Rechte](#rechte). |
| `actions` | nein | Was der Nutzer auslösen kann. |
| `settings` | nein | Felder des Einstellungsformulars. |
| `ui` | nein | Ergänzungen der Oberfläche, braucht `ui.extend`. |

¹ Fehlt nur bei reinen Gestaltungs-Plugins (nur `ui.style`, keine Aktionen, Spalten, Abschnitte, Karten).

**Texte** (`name`, `label` …) sind entweder ein String (gilt für beide Sprachen) oder `{"de": …, "en": …}`.
Fehlt eine Sprache, nimmt Breadbin die andere.

### run

- Eigenes Programm je System: `{"windows": "x.exe", "macos": "x", "linux": "x"}`. Es reicht, die Systeme
  anzugeben, für die es ein Programm gibt. Unter macOS und Linux muss die Datei ausführbar sein.
- Skript mit Interpreter: `{"interpreter": "python3", "script": "main.py"}`. Der Interpreter wird im
  Suchpfad gesucht.

Alle Pfade sind relativ zum Plugin-Ordner und dürfen ihn nicht verlassen (kein `..`, kein absoluter Pfad).

### actions

```json
{"id": "sync", "context": "global", "label": {"de": "Abgleichen …", "en": "Sync …"},
 "automatic": true, "choose": {"key": "profile", "setting": "profiles", "field": "name"}}
```

| Feld | Bedeutung |
| --- | --- |
| `id` | Eindeutig im Plugin. |
| `context` | Wo die Aktion erscheint, siehe unten. |
| `label` | Beschriftung des Knopfs. Ein „…“ am Ende zeigt, dass danach noch etwas kommt. |
| `automatic` | Darf unter „Automatik …“ als automatischer Lauf eingerichtet werden. |
| `choose` | Vor dem Start einen Eintrag aus einer `group_list`-Einstellung wählen lassen. Der gewählte Wert von `field` kommt als `context[key]`. Bei nur einem Eintrag fragt Breadbin nicht. |

| `context` | Erscheint | `context` in `action.run` |
| --- | --- | --- |
| `global` | Knopf beim Plugin im Abschnitt „Erweiterungen“; als Knopf auf einer Karte, wenn dort genannt | `{}` |
| `selection` | Detailansicht, Ansicht markierter Spiele, Rechtsklick-Menü der Liste | `{"sha1": "<erstes>", "sha1s": [alle Fassungen bzw. alle markierten]}` |
| `internal` | nirgends direkt; für Abschnitte, Zeilenknöpfe der Vorschau und Fensterknöpfe | je nach Aufrufer (siehe dort) |
| `list` | Knopf an jeder Liste im Dialog „Listen verwalten …“ (der Dialog schließt sich beim Start) | `{"list_id": n}` |
| `device` | Eintrag im ⋯-Menü jeder Gerätezeile | `{"device_id": n}` |

Dazu kommen die mit `choose` gewählten Werte und in automatischen Läufen `"unattended": true`.

### settings

Breadbin baut daraus das Formular „Einstellungen …“, speichert die Werte und schickt sie bei jedem Start in
`initialize.settings` – ergänzt um die `default`-Werte noch nicht gespeicherter Felder.

```json
{"key": "ziel", "type": "folder", "label": {"de": "Zielordner", "en": "Target folder"}, "default": ""}
```

| `type` | Formular | Wert in `settings` |
| --- | --- | --- |
| `string` | Textfeld | `"Text"` |
| `bool` | Häkchen | `true` / `false` |
| `color` | Farbwähler | `"#rrggbb"` (`default` muss diese Form haben) |
| `choice` | Auswahl aus `choices` | einer der Werte aus `choices` |
| `folder` | Ordner auf dem Rechner (mit „Wählen …“) | `"/Pfad"` |
| `device` | Gerät aus Breadbin | Gerätenummer (Zahl) oder `null` |
| `device_folder` | Ordner auf einem Gerät | `"/USB0/Spiele"` |
| `folder_or_list` | Ordner auf dem Rechner oder Liste aus Breadbin | `"/Pfad"` oder `"list:<nummer>"` |
| `patterns` | Muster, eines je Zeile | `["*.d64", "Demos/*"]` |
| `formats` | Breadbin-Formate zum Anhaken | `["prg", "d64", "crt", …]` |
| `device_folders` | mehrere Gerät-Ordner-Paare | `[{"device": 1, "path": "/USB0/…"}]` |
| `group_list` | Liste von Einträgen mit eigenen Feldern (`fields`), z. B. Profile | `[{…}, {…}]` |

- `choice`: `choices` ist Pflicht. `choice_labels` gibt den Werten Namen:
  `"choice_labels": {"c128": {"de": "C128 (grau)", "en": "C128 (grey)"}}`; Schlüssel müssen in `choices` stehen.
- `group_list` gibt es nur auf oberster Ebene; ihre `fields` dürfen alle anderen Arten nutzen.
- Zwei Schlüssel haben für Breadbin selbst eine Bedeutung, wenn das Plugin Pläne liefert:
  `backup_dir` (Ordner der Sicherungen, leer = `sicherungen` im Datenordner von Breadbin) und `verify_hash`
  (nach jedem Schreiben die Prüfsumme kontrollieren statt nur die Größe). Wer diese Schlüssel anbietet,
  lässt den Nutzer das einstellen.

## Rechte

| Recht | Erlaubt |
| --- | --- |
| `library.read` | Bibliothek lesen: `library.search`, `library.details`, `library.known`, `lists.all`, `lists.items`, `source.files` |
| `devices.read` | Liste der Geräte: `devices.list` (ohne Passwörter) |
| `device.read` | Auf Geräten lesen: `device.list_dir`, `device.hash` |
| `plan.device` | Pläne mit Änderungen auf Geräten (`upload`, `overwrite`, `delete`, `mkdir`) |
| `plan.local` | Pläne mit Dateien auf dem Rechner (`copy_local`, `download`) – nur neue Dateien |
| `device.control` | Geräte und das von Breadbin gestartete VICE fernsteuern (`control.*`), eigene Fenster (`panel`) |
| `ui.extend` | Spalten, Abschnitte, Karten, Stylesheet (`ui.*`) |

Ohne Recht nutzbar: `journal.results`, `progress`, `log`, Aktionen mit Meldungen und Tabellen.
Fordert ein Plugin nur an, was es wirklich braucht, ist die Rückfrage beim Einschalten kürzer – und der
Nutzer eher bereit, es einzuschalten.

## Protokoll

- **JSON-RPC 2.0**, eine Nachricht je Zeile, UTF-8, Zeilenende `\n`. Keine Zeilenumbrüche innerhalb einer
  Nachricht (normales `json.dumps` ohne `indent` passt).
- **Beide Seiten** dürfen Anfragen stellen. Während Breadbin auf die Antwort zu `action.run` wartet, darf das
  Plugin beliebig viele eigene Anfragen schicken; Breadbin beantwortet jede sofort. Eigene `id`s frei wählen
  (Zahl oder Text), sie müssen nur innerhalb des Prozesses eindeutig sein.
- **stdout** gehört dem Protokoll. Alles andere (Fehlersuche, Ausgaben) nach **stderr**; Breadbin behält die
  letzten 2000 Zeilen und hängt die letzten fünf an jede Fehlermeldung des Plugins an.

### Breadbin → Plugin

| Methode | Parameter | Antwort |
| --- | --- | --- |
| `initialize` | `{protocol, breadbin, lang, data_dir, settings, os}` | `{"protocol": 1}` |
| `action.run` | `{action, context}` | [Ergebnis einer Aktion](#ergebnis-einer-aktion) |
| `plan.applied` | `{plan_id, results: [OpResult]}` | `null` |
| `shutdown` | – | `null`, danach beenden |
| `$/cancel` | Benachrichtigung (ohne `id`) | – |

- `initialize`: `breadbin` ist die Version („0.9.9“), `lang` `"de"` oder `"en"` (Sprache der Oberfläche;
  Meldungen am besten trotzdem zweisprachig liefern), `data_dir` der eigene Datenordner, `os` `"windows"`,
  `"macos"` oder `"linux"`.
- `plan.applied`: nach dem Ausführen eines Plans. `OpResult`: `{op_id, ok, error?, skipped, dst_size,
  dst_modify}`. Gut, um sich Größe und Zeit der geschriebenen Dateien für den nächsten Abgleich zu merken.
- `$/cancel`: Der Nutzer hat abgebrochen. Das Plugin soll die laufende Arbeit bald beenden und mit einem
  Fehler antworten. Antworten auf eigene Anfragen nach dem Abbruch können ausbleiben.

### Fehler

Fehler kommen als `{"error": {"code": …, "message": "…"}}`. Die Meldung eines Plugins zeigt Breadbin dem
Nutzer – also verständlich formulieren.

| Code | Bedeutung |
| --- | --- |
| -32601 | Methode unbekannt |
| -32602 | Parameter ungültig (Meldung nennt den Grund) |
| -32603 | interner Fehler (z. B. Gerät nicht erreichbar) |
| -32001 | Recht fehlt im Manifest |
| -32002 | vom Nutzer abgebrochen |

## Methoden von Breadbin (Plugin → Breadbin)

### Geräte

**`devices.list`** `{}` → Liste der Geräte (`devices.read`):

```json
[{"id": 1, "name": "Elite II", "kind": "ultimate", "host": "192.0.2.20",
  "upload_dir": "/USB0/Breadbin", "has_mtime": true}]
```

`kind`: `ultimate`, `bmc64`, `bmx`, `teensyrom`. `upload_dir` ist der Startordner von Breadbin – dorthin
darf kein Plan schreiben. `has_mtime`: liefert das Gerät Änderungszeiten (bisher nur Ultimate)?

**`device.list_dir`** `{device_id, path, recursive?}` → Einträge, nach Pfad sortiert (`device.read`):

```json
[{"path": "/USB0/Spiele/giana.d64", "is_dir": false, "size": 174848, "modify": 20261211143000}]
```

`path` ist absolut (`/USB0/…`), ohne `.` und `..`. `modify` ist `JJJJMMTThhmmss` nach der Uhr des Geräts
oder `0`. Rekursiv höchstens 200 000 Einträge. Breadbin hält eine Verbindung je Gerät für die Dauer des
Aufrufs offen; viele kleine Anfragen sind trotzdem langsam (FTP-Befehle am Ultimate brauchen 1–4 s).

**`device.hash`** `{device_id, path}` → `{"sha1": "…", "size": n}` (`device.read`). Lädt die Datei (höchstens
16 MB) und bildet die SHA-1. Teuer – nur nutzen, wenn Größe und Zeit nicht reichen.

### Bibliothek

**`library.search`** `{query, limit?}` → Spielzeilen wie in der Liste von Breadbin (`library.read`).
`query` wie im Suchfeld, `limit` Vorgabe 100, höchstens 5000. Wichtige Felder je Zeile: `sha1`, `title`,
`format`, `size`, `year`, `publisher`, `genres`, `kind` (`null` = Spiel, sonst `demo`, `intro` …), `favorite`,
`launch_count`, `variants` (alle Fassungen).

**`library.details`** `{sha1}` → alles zu einem Inhalt: `row` (wie oben), `md5`, `crc32`, `entries`
(Verzeichnis einer Diskette), `locations` (wo die Datei liegt: `source_label`, `source_location`, `path`,
`member`), `meta` (Beschreibung, Entwickler, Spieler …), `media`.

**`library.known`** `{sha1s: […]}` → die Prüfsummen daraus, die die Bibliothek kennt (klein geschrieben).
Bis 100 000 auf einmal. Schnell – gut, um Dateien eines Geräts als „bekannt“/„unbekannt“ einzuordnen.

**`lists.all`** `{}` → `[{"id": 3, "name": "Favoriten", "count": 12}]` – die eigenen Listen des Nutzers.

**`lists.items`** `{list_id}` → `[{"sha1", "title", "format", "size"}]`.

**`source.files`** `{location}` → gescannte Dateien einer Quelle: `[{"path", "member", "size", "sha1"}]`.
`location` ist der Ort der Quelle, wie Breadbin ihn speichert (lokaler Ordner oder z. B.
`ftp://host/USB0/Spiele`). `member` ist bei Archiven die Datei darin, sonst leer.

### Sonstiges

**`journal.results`** `{plan_id}` → `[OpResult]` eines früheren Laufs dieses Plugins.

**`progress`** (Benachrichtigung) `{done, total, text}` – Fortschritt in der Statusleiste.

**`log`** (Benachrichtigung) `{level, text}` – Zeile im Protokoll (`level`: `info`, `warn`, `error`).

Die Methoden für Oberfläche und Fernsteuerung stehen in den jeweiligen Abschnitten.

## Ergebnis einer Aktion

`action.run` antwortet mit einem Objekt; alle Teile sind freiwillig:

```json
{
  "messages": [{"de": "3 Spiele gefunden.", "en": "Found 3 games."}],
  "table": {"columns": [{"de": "Titel", "en": "Title"}, "Format"],
            "rows": [["Giana Sisters", "D64"], ["Paradroid", "PRG"]]},
  "plan": { … },
  "panel": { … }
}
```

- `messages`: kurze Meldungen; Breadbin zeigt sie in der Statusleiste (mehrere mit „·“ verbunden).
- `table`: eine Tabelle; Zellen sind Text.
- `plan`: vorgeschlagene Dateiänderungen, siehe [Pläne](#pläne-dateien-ändern).
- `panel`: eigenes Fenster, siehe [Fernsteuerung](#fernsteuerung-und-eigene-fenster). Mit `panel` wird ein
  gleichzeitig gelieferter `plan` nicht beachtet.

Ein leeres Objekt `{}` ist erlaubt (Breadbin meldet „Nichts zu tun.“).

## Pläne: Dateien ändern

```json
{
  "title": {"de": "Abgleich „Spiele“", "en": "Sync 'Games'"},
  "view": "list",
  "roots": [{"device": 1, "path": "/USB0/Spiele"}],
  "ops": [
    {"id": "1", "op": "upload", "src": {"local": "/Users/me/c64/giana.d64"},
     "dst": {"device": 1, "path": "/USB0/Spiele/giana.d64"}, "size": 174848,
     "reason": "new", "checked": true},
    {"id": "2", "op": "upload", "src": {"sha1": "1f0c…"},
     "dst": {"device": 1, "path": "/USB0/Spiele/paradroid.prg"}, "size": 33021,
     "reason": "in_list", "checked": true},
    {"id": "3", "op": "delete", "dst": {"device": 1, "path": "/USB0/Spiele/alt.prg"},
     "reason": "device_only", "checked": false}
  ],
  "notes": [{"path": "/USB0/Spiele/save.d64", "reason": "changed_on_device"}],
  "row_actions": [{"id": "ignore", "label": {"de": "In Zukunft ignorieren", "en": "Ignore from now on"},
                   "reasons": ["device_only", "changed_on_device"]}]
}
```

### Operationen

| `op` | Recht | `src` | `dst` | Wirkung |
| --- | --- | --- | --- | --- |
| `upload` | `plan.device` | lokal oder `sha1` | Gerät | Datei aufs Gerät; gibt es sie schon, wird sie vorher gesichert |
| `overwrite` | `plan.device` | lokal oder `sha1` | Gerät | wie `upload`, ausdrücklich zum Ersetzen |
| `delete` | `plan.device` | – | Gerät | Datei löschen (vorher gesichert); nie Ordner |
| `mkdir` | `plan.device` | – | Gerät | Ordner anlegen (fehlende Ordner legt `upload` ohnehin selbst an) |
| `copy_local` | `plan.local` | lokal | lokal | auf dem Rechner kopieren, nur in eine **neue** Datei |
| `download` | `plan.local` | Gerät | lokal | vom Gerät holen, nur in eine **neue** Datei |

Orte (`src`, `dst`, `roots`): `{"local": "/absoluter/pfad"}`, `{"device": 1, "path": "/USB0/…"}` oder
`{"sha1": "…"}` (Inhalt aus der Bibliothek; Breadbin holt ihn selbst, wo immer er liegt – auch aus Archiven).

### Regeln, die Breadbin prüft

- Jedes Ziel muss unter einer der `roots` liegen. Eine Geräte-Wurzel braucht mindestens Laufwerk **und**
  Ordner (`/USB0/Spiele`, nicht `/USB0`) und darf sich nicht mit dem Startordner von Breadbin überschneiden.
- Keine `..`, keine Steuerzeichen, Gerätepfade absolut.
- Dateien auf dem Rechner werden nie überschrieben oder gelöscht.
- Höchstens 64 MB je Datei. Leere Dateien überspringt Breadbin (Geräte speichern keine 0-Byte-Dateien).
- Ungültige Operationen entfernt Breadbin aus dem Plan und zeigt sie in der Vorschau unter „Nicht übernommen“
  mit Grund. Eine ungültige Wurzel verwirft den ganzen Plan.

### Vorschau und Ausführen

- `reason` ist ein fester Grund, den Breadbin übersetzt und nach dem es die Vorschau gruppiert: `new`,
  `changed`, `in_list`, `device_only`, `not_in_list`, `changed_on_device`, `empty_file`, `excluded`,
  `identical`. Andere Werte zeigt Breadbin unverändert; dazu passt ein freier Text in `text`.
- `checked`: in der Vorschau vorangehakt. **Löschungen nie vorhaken** – Breadbin fragt ab 20 angehakten
  Löschungen ohnehin eigens nach.
- `size` zeigt die Vorschau; sie wird auch für die Fortschrittsanzeige genutzt.
- `view`: `list` (Vorgabe) oder `tree` (als Zielbaum, z. B. für Sortier-Plugins).
- `notes`: Hinweise ohne Operation, z. B. „auf dem Gerät verändert, nicht überschrieben“.
- `row_actions`: Knöpfe an Zeilen mit den genannten Gründen. Ein Klick ruft die Aktion `id` (Kontext
  `internal`, muss in `actions` stehen) im selben Prozess mit dem ursprünglichen Kontext plus `"op": <die
  Operation>`. Die Antwort darf `messages` enthalten.

Beim Ausführen lädt Breadbin jede Datei, die es überschreibt oder löscht, vorher in den Sicherungsordner;
scheitert das, unterbleibt die Operation. Nach dem Schreiben prüft es die Größe (mit `verify_hash` auch die
Prüfsumme) und versucht Fehlgeschlagenes erneut. Mehrere Geräte bedient es gleichzeitig (höchstens vier, je
Gerät eine Verbindung). Danach bekommt das Plugin `plan.applied`. Der Lauf steht im **Verlauf**; von dort
lassen sich Sicherungen zurückschreiben und neu angelegte Dateien entfernen.

## Automatische Läufe

Aktionen mit `"automatic": true` kann der Nutzer unter „Automatik …“ beim Programmstart und/oder zu einer
Uhrzeit an Wochentagen laufen lassen, auf Wunsch mit Wecken des Geräts vorher und Ausschalten danach. Sie
laufen nur, solange Breadbin offen ist; ein verpasster Termin verfällt (15 Minuten Spielraum).

Im Kontext steht dann `"unattended": true`. Es gibt keine Vorschau: Breadbin führt nur Operationen mit
`"checked": true` aus und **löscht nie** (`delete` wird abgelehnt). Ein Plugin sollte im unbeaufsichtigten
Lauf also nur vorhaken, was ohne Rückfrage sicher ist.

## Fernsteuerung und eigene Fenster

Mit `device.control` darf ein Plugin Geräte und das zuletzt von Breadbin gestartete VICE steuern.

**`control.targets`** `{}` →

```json
[{"id": "device:1", "name": "Elite II", "kind": "ultimate",
  "caps": {"screen": true, "joystick": true, "keyboard": true, "text": true, "reset": true,
           "stop": true, "pause": true, "launch": true, "power_off": true}},
 {"id": "vice", "name": "VICE", "kind": "vice", "caps": {"text": true, "reset": true, …}}]
```

`caps` nennt nur, was Breadbin für diese Geräteart wirklich umsetzt. Alle weiteren Methoden bekommen
`target` (eine `id` von oben):

| Methode | Parameter | Antwort |
| --- | --- | --- |
| `control.screen` | `{target, crop}` | `{"png": "<Base64>"}`; `crop: true` schneidet den Rahmen ab |
| `control.input` | `{target, events: [InputEvent]}` | `null` |
| `control.text` | `{target, text}` | `null`; tippt in den Tastaturpuffer, `\n` = RETURN |
| `control.reset` | `{target}` | `null` |
| `control.stop` | `{target}` | `null`; beendet das laufende Spiel wie „Spiel beenden“ |
| `control.pause` | `{target, on}` | `null` |
| `control.launch` | `{target, sha1}` | `{"message": "…"}`; startet einen Inhalt der Bibliothek |
| `control.power_off` | `{target}` | `null` |

`InputEvent` im Format der REST-Schnittstelle des Ultimate:

```json
{"kind": "joystick", "port": 2, "transition": "press", "inputs": ["up", "fire"]}
{"kind": "keyboard", "transition": "tap", "inputs": ["left_shift", "f1"]}
{"kind": "release_all"}
```

`transition`: `press` (halten), `release`, `tap` (kurz). Joystick: `up`, `down`, `left`, `right`, `fire`,
Port 1 oder 2. Tasten (1–8 je Ereignis): Namen der C64-Tastatur wie `a`…`z`, `0`…`9`, `return`, `space`,
`run_stop`, `f1`/`f3`/`f5`/`f7`, `left_shift`, `right_shift`, `commodore`, `ctrl`, `cursor_up_down`,
`cursor_left_right`, `inst_del`, `clr_home`, `arrow_left`, `arrow_up`, `pound`, `plus`, `minus`, `star`,
`slash`, `equals`, `colon`, `semicolon`, `comma`, `period`, `at`; `restore` nur allein mit `tap`.
VICE nimmt Tasten nur über den Tastaturpuffer (`control.text`) und keinen Joystick.

### Eigenes Fenster (`panel`)

Statt eines Plans darf eine Aktion ein Fenster liefern. Breadbin öffnet es als eigenes Programmfenster (frei
verschieb- und skalierbar, Lage und Größe bleiben erhalten; je Plugin-Aktion eines – ist es schon offen,
holt Breadbin es nach vorn).

```json
{"panel": {
  "title": {"de": "Fernbedienung", "en": "Remote control"},
  "targets": [], "target": "device:1",
  "elements": [
    {"type": "screen", "interval_ms": 500},
    {"type": "joystick"},
    {"type": "keyboard"},
    {"type": "text", "label": {"de": "Text tippen", "en": "Type text"}},
    {"type": "buttons", "buttons": [
      {"id": "reset", "label": "Reset", "needs": "reset",
       "confirm": {"de": "Wirklich zurücksetzen?", "en": "Really reset?"}},
      {"id": "load", "label": "LOAD\"*\",8,1", "needs": "text", "args": {"text": "LOAD\"*\",8,1\n"}}
    ]}
  ]}}
```

- `targets`: Ziele, zwischen denen das Fenster umschalten lässt (leer = alle); `target`: vorgewählt.
- `screen` (Bild, `interval_ms` Vorgabe 500, mindestens 200), `joystick`, `keyboard` und `text` bedient
  Breadbin selbst – ohne Umweg über das Plugin, damit es schnell geht.
- `buttons`: Jeder Knopf ruft die Aktion `id` (muss in `actions` stehen, sinnvoll mit Kontext `internal`) im
  laufenden Prozess mit `{"target": "<ziel>", "args": <args>, "selection": [<in Breadbin gewählte sha1>]}`.
  `needs` graut den Knopf bei Zielen ohne diese Fähigkeit aus, `confirm` fragt vorher. Meldungen der Antwort
  zeigt das Fenster an.
- Schließt der Nutzer das Fenster, lässt Breadbin alle Eingaben los und beendet den Prozess.

## Oberfläche erweitern

Mit `ui.extend` und einem Abschnitt `ui` in `plugin.json`:

```json
"ui": {
  "columns":  [{"id": "pin", "label": "📌", "title": {"de": "Gemerkt am", "en": "Pinned on"}, "align": "left"}],
  "sections": [{"id": "info", "label": {"de": "Merkzettel", "en": "Pin list"}, "action": "info"}],
  "cards":    [{"id": "stand", "label": {"de": "Merkzettel", "en": "Pin list"}, "actions": ["clear"]}],
  "style":    "theme.css"
}
```

Kennungen (`id`) nur `a-z`, `0-9`, `-`, `_`, höchstens 32 Zeichen. Alles erscheint nur, solange das Plugin
eingeschaltet ist. Nach jeder Aktion lädt Breadbin Spalten und Karten neu.

### Knöpfe bei Spielen

Aktionen mit Kontext `selection` erscheinen in der Detailansicht („Erweiterungen für dieses Spiel“), in der
Ansicht markierter Spiele und im Rechtsklick-Menü der Liste. Sie bekommen `{"sha1", "sha1s"}` – in der
Detailansicht alle Fassungen des Spiels, sonst alle markierten. Dafür ist `ui.extend` nicht nötig.

### Spalten

Eine Spalte in der Spieleliste. Die Werte setzt das Plugin (z. B. in einer Aktion):

**`ui.set_values`** `{column, values: {sha1: Wert | null}}` → `{"count": n}`.
Wert ist ein Text (höchstens 120 Zeichen) oder `{"text": "11.12.2026", "sort": "2026-12-11"}`; `null` löscht
den Wert dieser Zeile.

**`ui.clear_values`** `{column}` – alle Werte der Spalte löschen.

Breadbin speichert die Werte; die Liste braucht also kein laufendes Plugin. Eine Zeile zeigt den Wert der
ersten ihrer Fassungen, die einen hat. Klick auf den Spaltenkopf sortiert: Zeilen mit Wert zuerst, nach `sort`
oder sonst nach `text`.

### Abschnitte in der Detailansicht

Ein aufklappbarer Abschnitt. Beim Aufklappen ruft Breadbin die genannte Aktion (Kontext `internal`) mit
`{"sha1", "sha1s"}` in einem eigenen kurzen Prozess. Die Antwort darf nur `messages` und `table` enthalten.

### Karten in der Seitenleiste

Eine einklappbare Karte in der Seitenleiste, direkt über dem Abschnitt „Erweiterungen“. Knöpfe = die genannten globalen Aktionen.

**`ui.set_card`** `{card, text, games?}` – `text` (höchstens 600 Zeichen, String oder `{"de","en"}`) und
optional bis zu 100 Spiele `[{"sha1", "note"}]`. Breadbin zeigt den Titel aus der Bibliothek mit `note`
dahinter; ein Klick öffnet das Spiel. Spiele, die nicht mehr in der Bibliothek sind, lässt es weg.

## Gestaltungs-Plugins

`ui.style` nennt eine CSS-Datei im Plugin-Ordner. Breadbin lädt sie nach dem eigenen Stylesheet, auch in
Plugin- und Anleitungsfenstern. `@import` wird entfernt, Adressen außerhalb (Schriften, Bilder aus dem Netz)
sind blockiert.

Der verlässliche Weg sind die Farbvariablen aus `ui/style.css`: `--bg`, `--panel`, `--text`, `--muted`,
`--line`, `--accent`, `--accent-text`, `--row-hover`, `--row-sel`, `--danger`. Knöpfe erreicht man über
`button`, Hauptknöpfe über `button.primary`. Andere Klassennamen können sich zwischen Versionen ändern.

Ein reines Gestaltungs-Plugin braucht kein Programm (`run` weglassen) und keine Aktionen. Seine
**Einstellungen** gibt Breadbin ans Stylesheet weiter:

| Feldart | Merkmal am `<html>` | CSS-Variable |
| --- | --- | --- |
| `choice` | `data-<plugin>-<schlüssel>="wert"` | `--<plugin>-<schlüssel>: wert` |
| `bool` | `data-<plugin>-<schlüssel>="on"` bzw. `"off"` | `--<plugin>-<schlüssel>: on` |
| `color` | – | `--<plugin>-<schlüssel>: #rrggbb` |

Beispiel aus `c64-farben`:

```css
:root:root[data-c64-farben-palette="c128"] { --bg: #444444; --text: #9ae29b; }
:root:root[data-c64-farben-palette="eigene"] { --bg: var(--c64-farben-grund); --text: var(--c64-farben-schrift); }
```

(`:root:root` erhöht die Spezifität, damit die Regel sicher vor Breadbins eigenem `:root` steht.)
Nach „Speichern“ in den Einstellungen gilt die Änderung sofort im Hauptfenster.

## Anleitung zum Plugin

```json
"help": {"de": "LIESMICH.md", "en": "README.md"}
```

Eine Datei je Sprache im Plugin-Ordner, Markdown (`.md`) oder Text (`.txt`), höchstens 256 KB. Der Knopf
„Anleitung …“ öffnet ein eigenes Fenster mit Beschreibung, Rechten, allem, was das Plugin anbietet, und
dieser Anleitung. Verstanden werden Überschriften, Absätze, Listen (auch verschachtelt und nummeriert),
Code (`` `…` `` und Blöcke mit ```` ``` ````), **fett**, *kursiv* und Links mit `https://`/`http://` (öffnen im
Browser). HTML in der Datei wird als Text angezeigt.

Bewährter Aufbau: ein Satz, was das Plugin tut → „Einrichten“ → „So geht's“ (nummeriert) → „Gut zu wissen“.

## Plugins in Rust: das SDK

Das Crate `breadbin-plugin-sdk` (Ordner `plugin-sdk` im Repository) übernimmt Protokoll und Typen:

```rust
use breadbin_plugin_sdk::*;

struct Mein;

impl Plugin for Mein {
    fn run(&mut self, p: RunParams, host: &mut Host) -> anyhow::Result<ActionResult> {
        let geraete = host.devices()?;
        Ok(ActionResult {
            messages: vec![Text::new(&format!("{} Geräte", geraete.len()),
                                     &format!("{} devices", geraete.len()))],
            ..Default::default()
        })
    }
}

fn main() -> anyhow::Result<()> { serve(Mein) }
```

- `Plugin`: `initialize(&InitParams)`, `run(RunParams, &mut Host)`, `plan_applied(AppliedParams, &mut Host)`.
- `Host`: `devices()`, `list_dir()`, `hash()`, `known()`, `journal_results()`, `control_targets()`,
  `control_screen()`, `control_input()`, `control_text()`, `control(method, target)`, `control_pause()`,
  `control_launch()`, `set_values()`, `set_cells()` (mit `CellValue::sorted`), `clear_values()`, `set_card()`,
  `set_card_games()`, `progress()`, `log()`, `lang()`, `cancelled()` und `call(method, params)` für alles
  andere.
- Typen: `Manifest`, `Plan`, `Op`, `OpKind`, `Loc`, `Note`, `RowAction`, `Table`, `Panel`, `PanelElement`,
  `PanelButton`, `InputEvent`, `Caps` …
- `Manifest::parse` prüft eine `plugin.json` genau wie Breadbin – gut für einen Test im eigenen Plugin.

## Fehlersuche

- **Plugin erscheint als „Defekt“:** Die Begründung daneben nennt das Problem in `plugin.json`
  (unbekanntes Recht, Aktion fehlt, Pfad außerhalb des Ordners …).
- **„Antwort unlesbar“:** Auf stdout ist etwas anderes gelandet als eine JSON-Zeile – meist eine
  Debug-Ausgabe. Alles Nicht-Protokoll nach stderr.
- **Hängt bei `initialize`:** Antwort nicht nach 10 s geschickt, oder stdout wird gepuffert (in Python
  `flush()`, in C `fflush`).
- **Ohne Breadbin testen:** Das Plugin von Hand starten und Zeilen eintippen:
  `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocol":1,"breadbin":"0.9.9","lang":"de","data_dir":"/tmp","settings":{},"os":"macos"}}`
  Danach `action.run`; Anfragen des Plugins beantwortet man ebenso von Hand.
- **stderr:** Bei einem Fehler zeigt Breadbin die letzten fünf Zeilen, die das Plugin auf stderr geschrieben hat – also dort kurz notieren, was gerade passiert.

## Grenzen auf einen Blick

| Was | Grenze |
| --- | --- |
| Antwort auf `initialize` | 10 s |
| Nach „Abbrechen“ | 5 s, dann hart beendet |
| Nach `shutdown` | 3 s, dann hart beendet |
| `device.list_dir` rekursiv | 200 000 Einträge |
| `device.hash` | 16 MB je Datei |
| `library.search` | 5000 Zeilen (Vorgabe 100) |
| `library.known` | 100 000 Prüfsummen je Aufruf |
| Datei in einem Plan | 64 MB |
| Gleichzeitig bediente Geräte je Plan | 4 |
| Rückfrage bei Löschungen | ab 20 |
| Spaltenwert | 120 Zeichen |
| Kartentext | 600 Zeichen, 100 Spiele |
| Anleitung | 256 KB |
| Bild im Fenster | alle 200 ms oder seltener |

## Mitgelieferte Plugins als Beispiele

| Plugin | Zeigt |
| --- | --- |
| [`abgleich`](../plugins/abgleich) | Pläne mit Wurzeln, Gründen, Hinweisen und Zeilenknöpfen; `group_list`-Profile mit `choose`; automatische Läufe; `plan.applied` als Gedächtnis |
| [`spielstaende`](../plugins/spielstaende) | `download`-Pläne (`plan.local`), `library.known`, Suche über mehrere Geräte |
| [`fernbedienung`](../plugins/fernbedienung) | `device.control`, Fenster mit Bild, Joystick, Tastatur und Knöpfen |
| [`merkzettel`](../plugins/merkzettel) | alle Teile von `ui.extend`: Knöpfe bei Spielen, Spalte mit Sortierschlüssel, Abschnitt, Karte mit Spielen |
| [`c64-farben`](../plugins/c64-farben) | reines Gestaltungs-Plugin mit Auswahl-, Ja/Nein- und Farbfeldern |
| [`beispiel-plugin`](beispiel-plugin) | das kleinste vollständige Plugin, in Python ohne Bibliotheken; Aktionen in allen Kontexten (`global`, `selection`, `list`, `device`) |

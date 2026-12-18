#!/usr/bin/env python3
"""Beispiel-Plugin für Breadbin – Example plugin for Breadbin.

Ein vollständiges Plugin ohne Bibliotheken: liest Zeilen von stdin, antwortet auf stdout
(JSON-RPC 2.0, eine Nachricht je Zeile) und ruft dabei selbst Methoden von Breadbin auf.

A complete plugin without libraries: reads lines from stdin, answers on stdout
(JSON-RPC 2.0, one message per line) and calls Breadbin's own methods while doing so.
"""
import json
import sys

LANG = "en"
SETTINGS = {}
_next_id = 0


def send(msg):
    sys.stdout.write(json.dumps(msg, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def log(text):
    # stderr landet im Protokoll von Breadbin / stderr ends up in Breadbin's log.
    print(text, file=sys.stderr, flush=True)


def call(method, params=None):
    """Fragt Breadbin und wartet auf die Antwort / asks Breadbin and waits for the answer."""
    global _next_id
    _next_id += 1
    my_id = f"p{_next_id}"
    send({"jsonrpc": "2.0", "id": my_id, "method": method, "params": params or {}})
    for line in sys.stdin:
        msg = json.loads(line)
        if msg.get("id") == my_id and "method" not in msg:
            if "error" in msg:
                raise RuntimeError(f"{method}: {msg['error']['message']}")
            return msg.get("result")
        # Während wir warten, schickt Breadbin höchstens $/cancel / while we wait Breadbin sends at most $/cancel.
        if msg.get("method") == "$/cancel":
            raise RuntimeError("cancelled")
    raise RuntimeError("Breadbin closed the connection")


def text(de, en):
    return {"de": de, "en": en}


def run(action, context):
    if action == "overview":
        devices = call("devices.list")
        lists = call("lists.all")
        rows = [[d["name"], d["kind"], d["host"]] for d in devices]
        greeting = SETTINGS.get("greeting") or "Hallo"
        return {
            "messages": [text(f"{greeting}! {len(devices)} Geräte, {len(lists)} Listen.",
                              f"{greeting}! {len(devices)} devices, {len(lists)} lists.")],
            "table": {"columns": [text("Gerät", "Device"), text("Art", "Kind"), text("Adresse", "Address")],
                      "rows": rows},
        }
    if action == "titles":
        sha1s = context.get("sha1s", [])
        rows = []
        for i, sha1 in enumerate(sha1s[:50]):
            # Benachrichtigung ohne id: keine Antwort / notification without id: no answer.
            send({"jsonrpc": "2.0", "method": "progress",
                  "params": {"done": i, "total": len(sha1s), "text": sha1[:8]}})
            d = call("library.details", {"sha1": sha1})
            rows.append([d["row"]["title"], d["row"]["format"], str(d["row"]["size"])])
        return {"table": {"columns": [text("Titel", "Title"), text("Format", "Format"), text("Größe", "Size")],
                          "rows": rows}}
    if action == "list_count":
        # Kontext {"list_id": n} – aus dem Dialog „Listen verwalten …“ / from the “Manage lists …” dialog.
        counts = {}
        for item in call("lists.items", {"list_id": context["list_id"]}):
            counts[item["format"]] = counts.get(item["format"], 0) + 1
        rows = [[fmt, str(n)] for fmt, n in sorted(counts.items(), key=lambda x: -x[1])]
        return {"table": {"columns": [text("Format", "Format"), text("Anzahl", "Count")], "rows": rows}}
    if action == "device_info":
        # Kontext {"device_id": n} – aus dem ⋯-Menü einer Gerätezeile / from a device row's ⋯ menu.
        d = next((d for d in call("devices.list") if d["id"] == context["device_id"]), None)
        if d is None:
            return {"messages": [text("Gerät nicht gefunden.", "Device not found.")]}
        return {"messages": [text(f"{d['name']}: {d['kind']} unter {d['host']}, Startordner {d['upload_dir']}.",
                                  f"{d['name']}: {d['kind']} at {d['host']}, launch folder {d['upload_dir']}.")]}
    raise RuntimeError(f"unknown action {action}")


def main():
    global LANG, SETTINGS
    for line in sys.stdin:
        msg = json.loads(line)
        method, mid = msg.get("method"), msg.get("id")
        params = msg.get("params") or {}
        if mid is None:  # Benachrichtigung, z. B. $/cancel außerhalb eines Laufs / notification
            continue
        try:
            if method == "initialize":
                LANG, SETTINGS = params["lang"], params.get("settings") or {}
                result = {"protocol": 1}
            elif method == "action.run":
                result = run(params["action"], params.get("context") or {})
            elif method == "plan.applied":
                result = None
            elif method == "shutdown":
                send({"jsonrpc": "2.0", "id": mid, "result": None})
                return
            else:
                send({"jsonrpc": "2.0", "id": mid,
                      "error": {"code": -32601, "message": f"unknown method '{method}'"}})
                continue
            send({"jsonrpc": "2.0", "id": mid, "result": result})
        except Exception as e:  # Fehler gehen als Meldung an Breadbin / errors go back to Breadbin
            log(f"error: {e}")
            send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32603, "message": str(e)}})


if __name__ == "__main__":
    main()

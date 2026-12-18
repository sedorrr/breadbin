#!/usr/bin/env bash
# Baut die mitgelieferten Plugins (Ordner plugins/) und legt sie für das Paket nach src-tauri/bundled-plugins/<id>/:
# plugin.json, Anleitungen (*.md), Stylesheets (*.css) und – bei Plugins mit Programm – die Programmdatei.
# Tauri nimmt den Ordner als Ressource „plugins“ mit (tauri.conf.json, bundle.resources); die App sucht dort.
#
# Läuft als beforeBuildCommand von `cargo tauri build`. Ziel: TAURI_ENV_TARGET_TRIPLE (von Tauri gesetzt), sonst das
# eigene System. Bei universal-apple-darwin entstehen beide Mac-Fassungen und werden mit lipo zusammengefügt.
set -euo pipefail
cd "$(dirname "$0")/.."

triple="${TAURI_ENV_TARGET_TRIPLE:-}"
exe=""
case "$triple" in
  *windows*) exe=".exe" ;;
  "") case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) exe=".exe" ;; esac ;;
esac

# Paketnamen der Plugins mit Programm (= Name der Programmdatei).
pakete=()
for toml in plugins/*/Cargo.toml; do
  pakete+=("$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$toml" | head -1)")
done
args=()
for p in "${pakete[@]}"; do args+=(-p "$p"); done

if [ "$triple" = "universal-apple-darwin" ]; then
  cargo build --release --target aarch64-apple-darwin "${args[@]}"
  cargo build --release --target x86_64-apple-darwin "${args[@]}"
elif [ -n "$triple" ]; then
  cargo build --release --target "$triple" "${args[@]}"
else
  cargo build --release "${args[@]}"
fi

rm -rf src-tauri/bundled-plugins
mkdir -p src-tauri/bundled-plugins
for dir in plugins/*/; do
  id="$(basename "$dir")"
  out="src-tauri/bundled-plugins/$id"
  mkdir -p "$out"
  cp "$dir"plugin.json "$out/"
  for f in "$dir"*.md "$dir"*.css; do
    [ -e "$f" ] && cp "$f" "$out/"
  done
  if [ -f "$dir"Cargo.toml ]; then
    name="$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$dir"Cargo.toml | head -1)"
    if [ "$triple" = "universal-apple-darwin" ]; then
      lipo -create -output "$out/$name" \
        "target/aarch64-apple-darwin/release/$name" "target/x86_64-apple-darwin/release/$name"
    elif [ -n "$triple" ]; then
      cp "target/$triple/release/$name$exe" "$out/"
    else
      cp "target/release/$name$exe" "$out/"
    fi
    chmod 755 "$out/$name$exe"
  fi
done
echo "Plugins fürs Paket: $(ls src-tauri/bundled-plugins | tr '\n' ' ')"

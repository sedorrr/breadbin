//! Plugins: eigene Programme, die Breadbin startet und über JSON-RPC bedient.
//!
//! Ablage: je Plugin ein Ordner mit `plugin.json` (siehe [`sdk::Manifest`]), im Ordner `plugins`
//! des Datenordners; mitgelieferte Plugins liegen in den Ressourcen der App. Ein Plugin ist anfangs
//! aus. Es liest über die Host-Methoden ([`api`]) und schlägt Änderungen als Plan vor; ändern darf
//! nur Breadbin selbst, nach Vorschau.

pub mod api;
pub mod host;
pub mod jobs;
pub mod plan;
pub mod ui;

pub use breadbin_plugin_sdk as sdk;

use crate::tr;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension};
use sdk::{Manifest, Run};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Ein gefundenes Plugin.
#[derive(Debug, Clone, Serialize)]
pub struct Installed {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub enabled: bool,
    pub settings: serde_json::Value,
    /// Mitgeliefert (aus den Ressourcen der App) statt selbst installiert.
    pub bundled: bool,
}

/// Ordner, der sich nicht als Plugin lesen ließ.
#[derive(Debug, Clone, Serialize)]
pub struct Broken {
    pub dir: PathBuf,
    pub error: String,
}

/// Ordner der selbst installierten Plugins.
pub fn user_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("plugins")
}

/// Eigener Datenordner eines Plugins (wird angelegt).
pub fn data_dir_of(data_dir: &Path, id: &str) -> Result<PathBuf> {
    let d = data_dir.join("plugin-data").join(id);
    std::fs::create_dir_all(&d).with_context(|| d.display().to_string())?;
    Ok(d)
}

/// Sucht Plugins: zuerst die mitgelieferten, dann die selbst installierten. Gleiche Kennung:
/// die mitgelieferte gewinnt (ein Fremdordner kann sich nicht als „abgleich“ ausgeben).
pub fn discover(
    conn: &Connection,
    bundled_dir: Option<&Path>,
    user_dir: &Path,
) -> Result<(Vec<Installed>, Vec<Broken>)> {
    let mut found: Vec<Installed> = Vec::new();
    let mut broken = Vec::new();
    let roots = bundled_dir
        .map(|d| (d, true))
        .into_iter()
        .chain([(user_dir, false)]);
    for (root, bundled) in roots {
        let Ok(rd) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let file = dir.join("plugin.json");
            if !file.is_file() {
                continue;
            }
            match std::fs::read_to_string(&file)
                .map_err(anyhow::Error::from)
                .and_then(|s| Manifest::parse(&s))
            {
                Ok(manifest) => {
                    if found.iter().any(|f| f.manifest.id == manifest.id) {
                        broken.push(Broken {
                            dir,
                            error: tr!(
                                "Kennung „{}“ gibt es schon",
                                "id '{}' already exists",
                                manifest.id
                            ),
                        });
                        continue;
                    }
                    let (enabled, settings) = state(conn, &manifest.id)?;
                    found.push(Installed {
                        dir,
                        manifest,
                        enabled,
                        settings,
                        bundled,
                    });
                }
                Err(e) => broken.push(Broken {
                    dir,
                    error: format!("{e:#}"),
                }),
            }
        }
    }
    Ok((found, broken))
}

fn state(conn: &Connection, id: &str) -> Result<(bool, serde_json::Value)> {
    let row: Option<(bool, String)> = conn
        .query_row(
            "SELECT enabled, settings FROM plugins WHERE id = ?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match row {
        Some((e, s)) => (e, serde_json::from_str(&s).unwrap_or(serde_json::json!({}))),
        None => (false, serde_json::json!({})),
    })
}

pub fn set_enabled(conn: &Connection, id: &str, on: bool) -> Result<()> {
    conn.execute(
        "INSERT INTO plugins(id, enabled) VALUES(?1, ?2)
         ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled",
        rusqlite::params![id, on],
    )?;
    Ok(())
}

pub fn save_settings(conn: &Connection, id: &str, settings: &serde_json::Value) -> Result<()> {
    if !settings.is_object() {
        bail!(tr!(
            "Einstellungen müssen ein Objekt sein",
            "Settings must be an object"
        ));
    }
    conn.execute(
        "INSERT INTO plugins(id, settings) VALUES(?1, ?2)
         ON CONFLICT(id) DO UPDATE SET settings = excluded.settings",
        rusqlite::params![id, settings.to_string()],
    )?;
    Ok(())
}

/// Einstellungen samt Vorgaben aus dem Manifest (fehlende Schlüssel bekommen ihren `default`).
pub fn effective_settings(inst: &Installed) -> serde_json::Value {
    let mut s = inst.settings.clone();
    if !s.is_object() {
        s = serde_json::json!({});
    }
    let obj = s.as_object_mut().expect("Objekt");
    for f in &inst.manifest.settings {
        if !obj.contains_key(&f.key)
            && let Some(d) = &f.default
        {
            obj.insert(f.key.clone(), d.clone());
        }
    }
    s
}

pub fn current_os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// Programm und Argumente zum Start eines Plugins.
pub fn command_of(inst: &Installed) -> Result<(PathBuf, Vec<String>)> {
    let Some(run) = &inst.manifest.run else {
        bail!(tr!(
            "Plugin „{}“ hat kein Programm (nur Gestaltung)",
            "Plugin '{}' has no program (style only)",
            inst.manifest.id
        ));
    };
    match run {
        Run::Interpreter {
            interpreter,
            script,
        } => {
            let script = inst.dir.join(script);
            if !script.is_file() {
                bail!(tr!(
                    "Skript fehlt: {}",
                    "Script missing: {}",
                    script.display()
                ));
            }
            // Unter Windows heißt Python meist „py“ bzw. „python“.
            let interp = if cfg!(windows) && interpreter == "python3" {
                "python"
            } else {
                interpreter
            };
            Ok((
                PathBuf::from(interp),
                vec![script.to_string_lossy().into_owned()],
            ))
        }
        Run::Native {
            windows,
            macos,
            linux,
        } => {
            let rel = match current_os() {
                "windows" => windows,
                "macos" => macos,
                _ => linux,
            }
            .as_ref()
            .with_context(|| {
                tr!(
                    "Plugin „{}“ gibt es nicht für dieses System",
                    "Plugin '{}' is not available for this system",
                    inst.manifest.id
                )
            })?;
            let mut prog = inst.dir.join(rel);
            // Mitgelieferte Plugins: das Programm liegt neben der App (Tauri „externalBin“),
            // nur plugin.json in den Ressourcen.
            if !prog.is_file()
                && inst.bundled
                && let Some(beside) = std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|p| p.join(rel)))
                    .filter(|p| p.is_file())
            {
                prog = beside;
            }
            if !prog.is_file() {
                bail!(tr!(
                    "Programm fehlt: {}",
                    "Program missing: {}",
                    prog.display()
                ));
            }
            Ok((prog, vec![]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str) -> String {
        format!(
            r#"{{"protocol":1,"id":"{id}","version":"1","name":"N","run":{{"linux":"p","macos":"p","windows":"p.exe"}},
               "settings":[{{"key":"a","type":"string","default":"x"}}]}}"#
        )
    }

    #[test]
    fn finden_einschalten_einstellungen() {
        let conn = crate::db::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("b");
        let user = tmp.path().join("u");
        for (root, name, id) in [
            (&bundled, "abgleich", "abgleich"),
            (&user, "x", "abgleich"),
            (&user, "y", "eigen"),
        ] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("plugin.json"), manifest(id)).unwrap();
        }
        std::fs::create_dir_all(user.join("kaputt")).unwrap();
        std::fs::write(user.join("kaputt").join("plugin.json"), "{").unwrap();

        let (found, broken) = discover(&conn, Some(&bundled), &user).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|f| f.manifest.id.as_str())
                .collect::<Vec<_>>(),
            ["abgleich", "eigen"]
        );
        assert!(found[0].bundled && !found[1].bundled);
        assert!(found.iter().all(|f| !f.enabled));
        assert_eq!(broken.len(), 2); // doppelte Kennung + kaputtes JSON

        set_enabled(&conn, "eigen", true).unwrap();
        save_settings(&conn, "eigen", &serde_json::json!({"b": 1})).unwrap();
        let (found, _) = discover(&conn, Some(&bundled), &user).unwrap();
        let eigen = &found[1];
        assert!(eigen.enabled);
        assert_eq!(
            effective_settings(eigen),
            serde_json::json!({"a": "x", "b": 1})
        );
        assert!(save_settings(&conn, "eigen", &serde_json::json!([1])).is_err());
    }
}

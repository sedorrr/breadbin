//! Automatische Läufe: eine Plugin-Aktion beim Programmstart und/oder zu einer Uhrzeit an
//! bestimmten Wochentagen. Sie laufen nur, solange Breadbin offen ist; ein verpasster Termin
//! verfällt. Automatische Läufe sehen keine Vorschau: ausgeführt werden nur angehakte
//! Operationen, Löschungen nie (siehe [`super::plan::Mode::Unattended`]).

use super::Installed;
use super::api::HostApi;
use super::host::{Options, Session};
use super::plan::{self, ExecOptions, Mode, RemoteStores};
use super::sdk::{AppliedParams, OpKind, Text};
use crate::launch::Device;
use crate::tr;
use anyhow::{Context, Result, bail};
use chrono::{Datelike, NaiveDateTime, Timelike};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// So lange nach der geplanten Uhrzeit darf ein Lauf noch starten.
pub const WINDOW_MINUTES: u32 = 15;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Job {
    pub id: i64,
    pub plugin: String,
    pub action: String,
    pub context: serde_json::Value,
    pub label: String,
    pub enabled: bool,
    pub on_start: bool,
    /// Wochentage 1 (Mo) … 7 (So) als Ziffern, z. B. „135“.
    pub days: String,
    /// „HH:MM“ oder leer.
    pub time: String,
    pub device_id: Option<i64>,
    pub wake: bool,
    pub poweroff: bool,
    pub last_slot: String,
    pub last_run: Option<i64>,
}

fn check(job: &Job) -> Result<()> {
    if job.plugin.is_empty() || job.action.is_empty() {
        bail!(tr!("Plugin und Aktion fehlen", "Plugin and action missing"));
    }
    if !job.days.chars().all(|c| ('1'..='7').contains(&c)) {
        bail!(tr!("Wochentage nur 1 bis 7", "Weekdays only 1 to 7"));
    }
    if !job.time.is_empty() && parse_time(&job.time).is_none() {
        bail!(tr!("Uhrzeit im Format HH:MM", "Time as HH:MM"));
    }
    if !job.time.is_empty() && job.days.is_empty() {
        bail!(tr!(
            "Mindestens einen Wochentag wählen",
            "Choose at least one weekday"
        ));
    }
    if (job.wake || job.poweroff) && job.device_id.is_none() {
        bail!(tr!(
            "Für Wecken/Ausschalten ein Gerät wählen",
            "Choose a device to wake/power off"
        ));
    }
    Ok(())
}

fn parse_time(t: &str) -> Option<u32> {
    let (h, m) = t.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Job> {
    let ctx: String = r.get(3)?;
    Ok(Job {
        id: r.get(0)?,
        plugin: r.get(1)?,
        action: r.get(2)?,
        context: serde_json::from_str(&ctx).unwrap_or(serde_json::json!({})),
        label: r.get(4)?,
        enabled: r.get(5)?,
        on_start: r.get(6)?,
        days: r.get(7)?,
        time: r.get(8)?,
        device_id: r.get(9)?,
        wake: r.get(10)?,
        poweroff: r.get(11)?,
        last_slot: r.get(12)?,
        last_run: r.get(13)?,
    })
}

const COLS: &str = "id, plugin, action, context, label, enabled, on_start, days, time, device_id, wake, poweroff, last_slot, last_run";

pub fn list(conn: &Connection) -> Result<Vec<Job>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COLS} FROM plugin_jobs ORDER BY plugin, label, id"
    ))?;
    let rows = st.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get(conn: &Connection, id: i64) -> Result<Job> {
    conn.query_row(
        &format!("SELECT {COLS} FROM plugin_jobs WHERE id = ?"),
        [id],
        row,
    )
    .optional()?
    .with_context(|| tr!("Auftrag {id} fehlt", "Job {id} missing"))
}

/// Legt an (id 0) oder ändert; gibt die Nummer zurück. Termin-Gedächtnis bleibt beim Ändern erhalten.
pub fn save(conn: &Connection, job: &Job) -> Result<i64> {
    check(job)?;
    let ctx = job.context.to_string();
    if job.id == 0 {
        conn.execute(
            "INSERT INTO plugin_jobs(plugin, action, context, label, enabled, on_start, days, time, device_id, wake, poweroff)
             VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            params![job.plugin, job.action, ctx, job.label, job.enabled, job.on_start, job.days, job.time,
                    job.device_id, job.wake, job.poweroff],
        )?;
        Ok(conn.last_insert_rowid())
    } else {
        conn.execute(
            "UPDATE plugin_jobs SET plugin=?, action=?, context=?, label=?, enabled=?, on_start=?, days=?, time=?,
             device_id=?, wake=?, poweroff=? WHERE id=?",
            params![job.plugin, job.action, ctx, job.label, job.enabled, job.on_start, job.days, job.time,
                    job.device_id, job.wake, job.poweroff, job.id],
        )?;
        Ok(job.id)
    }
}

pub fn delete(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM plugin_jobs WHERE id = ?", [id])?;
    Ok(())
}

/// Termin, der jetzt fällig ist (Schlüssel „JJJJ-MM-TT HH:MM“), sonst `None`.
/// Fällig: Wochentag passt, Uhrzeit erreicht und höchstens [`WINDOW_MINUTES`] vorbei, noch nicht gelaufen.
pub fn due_slot(job: &Job, now: NaiveDateTime) -> Option<String> {
    if !job.enabled || job.time.is_empty() {
        return None;
    }
    let at = parse_time(&job.time)?;
    let wd = char::from_digit(now.weekday().number_from_monday(), 10)?;
    if !job.days.contains(wd) {
        return None;
    }
    let minute = now.hour() * 60 + now.minute();
    if minute < at || minute >= at + WINDOW_MINUTES {
        return None;
    }
    let slot = format!("{} {}", now.format("%Y-%m-%d"), job.time);
    (slot != job.last_slot).then_some(slot)
}

/// Fällige Aufträge zu einem Zeitpunkt (Ortszeit).
pub fn due(conn: &Connection, now: NaiveDateTime) -> Result<Vec<(Job, String)>> {
    Ok(list(conn)?
        .into_iter()
        .filter_map(|j| due_slot(&j, now).map(|s| (j, s)))
        .collect())
}

/// Aufträge für den Programmstart.
pub fn at_start(conn: &Connection) -> Result<Vec<Job>> {
    Ok(list(conn)?
        .into_iter()
        .filter(|j| j.enabled && j.on_start)
        .collect())
}

/// Termin als erledigt merken (vor dem Lauf, damit er auch bei Fehlern nicht doppelt startet).
pub fn mark(conn: &Connection, id: i64, slot: &str) -> Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    conn.execute(
        "UPDATE plugin_jobs SET last_slot = CASE WHEN ?2 = '' THEN last_slot ELSE ?2 END, last_run = ?3 WHERE id = ?1",
        params![id, slot, now],
    )?;
    Ok(())
}

/// Ergebnis eines automatischen Laufs (für die Benachrichtigung).
#[derive(Debug, Clone, Serialize, Default)]
pub struct JobReport {
    pub job_id: i64,
    pub label: String,
    pub run_id: Option<i64>,
    pub ok: usize,
    pub failed: usize,
    /// Nicht ausgeführt: Löschungen, nicht angehakte und abgelehnte Operationen.
    pub left: usize,
    pub messages: Vec<Text>,
    pub notes: usize,
    pub warnings: Vec<String>,
}

pub struct JobEnv<'a> {
    pub conn: &'a Connection,
    pub devices: &'a [Device],
    pub password_for: &'a (dyn Fn(&str) -> String + Sync),
    pub host_opts: &'a Options,
    pub backup_root: PathBuf,
    pub verify_hash: bool,
    pub cancel: &'a AtomicBool,
}

/// Führt einen Auftrag unbeaufsichtigt aus: ggf. wecken, Plugin fragen, sichere Operationen
/// ausführen, Plugin das Ergebnis melden, ggf. ausschalten.
pub fn run(env: &JobEnv, inst: &Installed, job: &Job) -> Result<JobReport> {
    let mut rep = JobReport {
        job_id: job.id,
        label: job.label.clone(),
        ..Default::default()
    };
    let device = job
        .device_id
        .and_then(|id| env.devices.iter().find(|d| d.id == id));
    if job.wake
        && let Some(d) = device
    {
        if d.wifi_mac.is_empty() {
            rep.warnings.push(tr!(
                "{} hat keine WLAN-MAC, Wecken übersprungen",
                "{} has no Wi-Fi MAC, wake skipped",
                d.name
            ));
        } else if !crate::power::is_online(&d.host, &(env.password_for)(&d.host)) {
            crate::power::wake_and_wait(
                &d.host,
                &d.wifi_mac,
                &(env.password_for)(&d.host),
                Duration::from_secs(60),
            )?;
        }
    }
    let mut context = job.context.clone();
    if let Some(o) = context.as_object_mut() {
        o.insert("unattended".into(), serde_json::Value::Bool(true));
    }
    let result = (|| -> Result<()> {
        let mut api = HostApi::new(env.conn, &inst.manifest, env.password_for);
        let mut session = Session::start(inst, env.host_opts, &mut api)?;
        let r = session.run(&job.action, context.clone(), &mut api);
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                session.shutdown(&mut api);
                return Err(e);
            }
        };
        rep.messages = r.messages.clone();
        if let Some(mut p) = r.plan {
            rep.notes = p.notes.len();
            let total = p.ops.len();
            // Abgelehnte (z. B. Löschungen) fallen hier heraus und zählen zu `left`.
            plan::validate(&mut p, &inst.manifest, env.devices, Mode::Unattended)?;
            let selected: HashSet<String> = p
                .ops
                .iter()
                .filter(|o| o.checked && o.op != OpKind::Delete)
                .map(|o| o.id.clone())
                .collect();
            rep.left = total - selected.len();
            if !selected.is_empty() {
                let read =
                    |sha1: &str| crate::launch::read_content(env.conn, sha1, env.password_for);
                let connect = || -> Box<dyn plan::Stores + Send + '_> {
                    Box::new(RemoteStores::new(env.devices, env.password_for))
                };
                let opts = ExecOptions {
                    plugin: inst.manifest.id.clone(),
                    backup_root: env.backup_root.clone(),
                    verify_hash: env.verify_hash,
                    attempts: 3,
                    mode: Mode::Unattended,
                    job_id: Some(job.id),
                    cancel: env.cancel,
                    read_sha1: &read,
                    parallel: plan::parallel_for(&p),
                    connect: Some(&connect),
                };
                let mut stores = RemoteStores::new(env.devices, env.password_for);
                let report = plan::execute(
                    env.conn,
                    &p,
                    &selected,
                    &mut stores,
                    &opts,
                    &mut |_, _, _| {},
                )?;
                rep.run_id = Some(report.run_id);
                rep.ok = report.ok;
                rep.failed = report.failed;
                let applied = AppliedParams {
                    plan_id: report.run_id.to_string(),
                    results: report.results,
                };
                if let Err(e) = session.applied(&applied, &mut api) {
                    rep.warnings.push(format!("{e:#}"));
                }
            }
        }
        session.shutdown(&mut api);
        Ok(())
    })();
    if job.poweroff
        && let Some(d) = device
        && let Err(e) = crate::power::power_off(&d.host, &(env.password_for)(&d.host))
    {
        rep.warnings.push(format!("{e:#}"));
    }
    result.map(|()| rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    #[test]
    fn termine() {
        // 2026-12-09 ist ein Mittwoch (3).
        let mut j = Job {
            enabled: true,
            days: "35".into(),
            time: "02:30".into(),
            ..Default::default()
        };
        assert_eq!(
            due_slot(&j, at(2026, 12, 9, 2, 30)).as_deref(),
            Some("2026-12-09 02:30")
        );
        assert!(due_slot(&j, at(2026, 12, 9, 2, 44)).is_some());
        assert!(due_slot(&j, at(2026, 12, 9, 2, 45)).is_none()); // verfallen
        assert!(due_slot(&j, at(2026, 12, 9, 2, 29)).is_none());
        assert!(due_slot(&j, at(2026, 12, 10, 2, 30)).is_none()); // Donnerstag
        j.last_slot = "2026-12-09 02:30".into();
        assert!(due_slot(&j, at(2026, 12, 9, 2, 35)).is_none()); // schon gelaufen
        assert!(due_slot(&j, at(2026, 12, 11, 2, 31)).is_some()); // Freitag
        j.enabled = false;
        assert!(due_slot(&j, at(2026, 12, 11, 2, 31)).is_none());
    }

    #[test]
    fn speichern_pruefen() {
        let conn = crate::db::open_in_memory().unwrap();
        let mut j = Job {
            plugin: "abgleich".into(),
            action: "sync".into(),
            context: serde_json::json!({"profile": "Spiele"}),
            label: "Spiele".into(),
            enabled: true,
            on_start: true,
            days: "12345".into(),
            time: "18:00".into(),
            ..Default::default()
        };
        let id = save(&conn, &j).unwrap();
        assert_eq!(at_start(&conn).unwrap().len(), 1);
        assert_eq!(get(&conn, id).unwrap().context["profile"], "Spiele");
        assert_eq!(due(&conn, at(2026, 12, 9, 18, 5)).unwrap().len(), 1);
        mark(&conn, id, "2026-12-09 18:00").unwrap();
        assert!(due(&conn, at(2026, 12, 9, 18, 6)).unwrap().is_empty());
        j.id = id;
        j.label = "Neu".into();
        save(&conn, &j).unwrap();
        assert_eq!(get(&conn, id).unwrap().last_slot, "2026-12-09 18:00");
        for bad in [
            Job {
                days: "8".into(),
                ..j.clone()
            },
            Job {
                time: "25:00".into(),
                ..j.clone()
            },
            Job {
                days: "".into(),
                ..j.clone()
            },
            Job {
                wake: true,
                device_id: None,
                ..j.clone()
            },
        ] {
            assert!(save(&conn, &bad).is_err());
        }
        delete(&conn, id).unwrap();
        assert!(list(&conn).unwrap().is_empty());
    }
}

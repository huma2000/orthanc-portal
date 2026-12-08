//! # selfupdate.rs
//!
//! **Update now** (Settings > General > New versions): an administrator installs the newer release
//! from the portal itself. How depends on the installation:
//!
//! * **Docker Compose**, with the optional `updater` service of the compose files (a Watchtower,
//!   `--profile autoupdate`): the portal asks it, over the compose network, to pull the portal's
//!   newer image and recreate its container (`POST <UPDATER_URL>/v1/update?image=<PORTAL_IMAGE>`,
//!   `Authorization: Bearer <UPDATER_TOKEN>`). **The portal never touches Docker itself**: only the
//!   updater has Docker's socket, and it only accepts that one request with its secret token.
//! * **The Windows program** (a release's `orthanc-portal.exe`): the portal downloads the release's
//!   zip from GitHub, checks it against the release's `.sha256` file, puts the new program in place of
//!   the running one (Windows lets a running program be renamed, not overwritten: it becomes
//!   `orthanc-portal.exe.old`, deleted at the next start) and restarts: a new process is started with
//!   the same arguments and waits for the ports to be free, then this one stops. Run as a Windows
//!   service (NSSM, WinSW...), it only stops, with exit code 3: the service manager starts it again.
//! * Built from the source code, or another system: not offered (the steps are shown instead).
//!
//! Every attempt is written in the audit log (`update_started`, and `updated` at the next start).

use crate::state::AppState;
use crate::updates::{Asset, Install, Release, CURRENT, REPOSITORY};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// The portal's image, when the compose file does not name it (`PORTAL_IMAGE`).
pub const DEFAULT_IMAGE: &str = "ghcr.io/huma2000/orthanc-portal";
/// Set on the new process started after an update: the version it replaced.
const UPDATED_FROM: &str = "PORTAL_UPDATED_FROM";
/// The exit code of a Windows service that stopped to finish an update (its manager restarts it).
pub const RESTART_EXIT_CODE: i32 = 3;
/// The biggest release zip and program accepted.
const MAX_ZIP: usize = 300 * 1024 * 1024;
const MAX_EXE: u64 = 300 * 1024 * 1024;

/// How "Update now" works here, if it does.
#[derive(Debug, Clone, PartialEq)]
pub enum Method {
    /// The compose file's updater service.
    Docker { url: String, token: String, image: String },
    /// The Windows program replaces itself.
    Windows,
    /// Not offered; the code says why (the page explains it).
    Unavailable(&'static str),
}

/// The updater service, from the environment the compose file gives: `UPDATER_URL` (http or https)
/// and `UPDATER_TOKEN` (both needed), and `PORTAL_IMAGE` (the image to update).
fn docker_updater() -> Option<(String, String, String)> {
    let url = std::env::var("UPDATER_URL").ok()?.trim().trim_end_matches('/').to_string();
    let token = std::env::var("UPDATER_TOKEN").ok()?.trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) || token.is_empty() {
        return None;
    }
    let image = std::env::var("PORTAL_IMAGE").ok().map(|i| i.trim().to_string()).filter(|i| valid_image(i));
    // Without a tag: the updater matches the image whatever its tag (`:1`, `:latest`...).
    let image = image.unwrap_or_else(|| DEFAULT_IMAGE.to_string());
    let image = image.split_once('@').map(|(name, _)| name.to_string()).unwrap_or(image);
    Some((url, token, image))
}

/// An image name: registry, path and tag characters only (it goes into the updater's address).
fn valid_image(image: &str) -> bool {
    !image.is_empty()
        && image.len() <= 200
        && image.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '/' | ':' | '_' | '-' | '@'))
}

/// How this installation can be updated from the portal.
pub fn method(install: &Install) -> Method {
    method_for(install, docker_updater())
}

fn method_for(install: &Install, updater: Option<(String, String, String)>) -> Method {
    if let Some((url, token, image)) = updater {
        return Method::Docker { url, token, image };
    }
    match (install.kind, install.os) {
        ("docker", _) => Method::Unavailable("no_updater"),
        ("binary", "windows") => Method::Windows,
        ("source", _) => Method::Unavailable("source"),
        _ => Method::Unavailable("unsupported"),
    }
}

/// The last "Update now" of this process (none after a restart: the update went through).
static LAST: Mutex<Option<Value>> = Mutex::new(None);

fn set_last(value: Value) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
}

/// What the page shows: whether "Update now" is offered here (`how`: docker / windows), or why
/// not (`reason`), and how the last attempt went (`last`: `state` running / failed / nothing).
pub fn status(install: &Install) -> Value {
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match method(install) {
        Method::Docker { .. } => json!({ "available": true, "how": "docker", "last": last }),
        Method::Windows => json!({ "available": true, "how": "windows", "last": last }),
        Method::Unavailable(reason) => json!({ "available": false, "reason": reason, "last": last }),
    }
}

/// Starts installing `release` (the newer one) the way this installation allows. Returns at once:
/// the work goes on in the background, and the page follows it with [`status`].
pub fn start(state: &AppState, who: &str, release: Release) -> Result<&'static str, String> {
    let install = crate::updates::this_install();
    let running = LAST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|l| l["state"] == "running" || l["state"] == "restarting");
    if running {
        return Err("An update is already being installed.".into());
    }
    let how = match method(&install) {
        Method::Docker { url, token, image } => {
            let state = state.clone();
            tokio::spawn(async move {
                let outcome = ask_updater(&url, &token, &image).await;
                finish(&state, outcome);
            });
            "docker"
        }
        Method::Windows => {
            let state = state.clone();
            let release = release.clone();
            tokio::spawn(async move {
                match replace_program(&release).await {
                    Ok(exe) => restart(&state, &exe),
                    Err(e) => finish(&state, Err(("failed", e))),
                }
            });
            "windows"
        }
        Method::Unavailable(_) => return Err("This installation cannot be updated from the portal.".into()),
    };
    set_last(json!({ "state": "running", "how": how, "version": release.tag, "started_at": crate::util::now_unix() }));
    state.db.audit(who, "update_started", &format!("{CURRENT} -> {} ({how})", release.tag.trim_start_matches(['v', 'V'])));
    Ok(how)
}

/// The update ended without restarting the portal: says why.
fn finish(state: &AppState, outcome: Result<(), (&'static str, String)>) {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| json!({}));
    match outcome {
        // The updater recreated the container: this process is about to be stopped.
        Ok(()) => last["state"] = json!("restarting"),
        Err((kind, message)) => {
            tracing::warn!("Update now: {message}");
            state.db.audit("system", "update_failed", &message);
            last["state"] = json!(kind);
            last["message"] = json!(message);
        }
    }
    set_last(last);
}

// ------------------------------------------------------------------------------------- Docker

/// Asks the updater to update the portal's image and waits for its answer (a minute or two while
/// it pulls the image). When it did update, this process is stopped before the answer arrives.
async fn ask_updater(url: &str, token: &str, image: &str) -> Result<(), (&'static str, String)> {
    let failed = |m: String| ("failed", m);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(11 * 60))
        .build()
        .map_err(|e| failed(e.to_string()))?;
    let image_param: String = percent_encoding::utf8_percent_encode(image, percent_encoding::NON_ALPHANUMERIC).to_string();
    let answer = client
        .post(format!("{url}/v1/update?image={image_param}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| {
            failed(format!(
                "The updater could not be reached at {url} ({e}). Is it started? docker compose --profile autoupdate up -d"
            ))
        })?;
    let code = answer.status().as_u16();
    let body: Value = answer.json().await.unwrap_or(Value::Null);
    updater_outcome(code, &body)
}

/// Reads the updater's answer (Watchtower's `/v1/update`).
fn updater_outcome(code: u16, body: &Value) -> Result<(), (&'static str, String)> {
    match code {
        200 | 202 => {
            let summary = &body["summary"];
            let count = |key: &str| summary[key].as_u64().unwrap_or(0);
            // "skipped": the updater found the portal but could not recreate it (its log says why).
            if count("failed") > 0 || count("skipped") > 0 || summary.get("scan_failed").is_some_and(|v| !v.is_null() && v != &json!(false)) {
                Err(("failed", "The updater could not update the portal: see its log (docker compose logs updater).".into()))
            } else if code == 200 && count("updated") == 0 {
                Err((
                    "nothing",
                    "The updater found no newer image of the portal. The image of a new release is ready about 20 minutes after the release is published: try again later.".into(),
                ))
            } else {
                Ok(())
            }
        }
        401 | 403 => Err(("failed", "The updater refused the request: UPDATER_TOKEN must be the same for the portal and the updater (in the .env file).".into())),
        429 => Err(("failed", "The updater is already busy with an update: try again in a minute.".into())),
        code => Err(("failed", format!("The updater answered HTTP {code}."))),
    }
}

// ------------------------------------------------------------------------------------ Windows

/// Where a release's files may be downloaded from: this project's releases on GitHub
/// (`UPDATE_DOWNLOAD_PREFIX` replaces it, for the tests and for a mirror).
fn download_prefix() -> String {
    std::env::var("UPDATE_DOWNLOAD_PREFIX")
        .ok()
        .filter(|p| p.starts_with("https://") || p.starts_with("http://"))
        .unwrap_or_else(|| format!("https://github.com/{REPOSITORY}/releases/download/"))
}

/// The release's zip for Windows and its checksum file.
fn windows_assets(release: &Release) -> Result<(&Asset, &Asset), String> {
    let zip = release
        .assets
        .iter()
        .find(|a| {
            let name = a.name.to_lowercase();
            name.contains("windows") && name.ends_with(".zip")
        })
        .ok_or_else(|| format!("Release {} has no program for Windows.", release.tag))?;
    let sum = release
        .assets
        .iter()
        .find(|a| a.name == format!("{}.sha256", zip.name))
        .ok_or_else(|| format!("Release {} has no checksum for {}: it is not installed.", release.tag, zip.name))?;
    let prefix = download_prefix();
    for asset in [zip, sum] {
        if !asset.url.starts_with(&prefix) {
            return Err(format!("{} is not offered by this project's releases: it is not installed.", asset.name));
        }
    }
    Ok((zip, sum))
}

/// Downloads a file (at most `max` bytes).
async fn download(client: &reqwest::Client, url: &str, max: usize) -> Result<Vec<u8>, String> {
    let answer = client.get(url).send().await.map_err(|e| format!("The download failed: {e}"))?;
    if !answer.status().is_success() {
        return Err(format!("The download failed: HTTP {}", answer.status().as_u16()));
    }
    crate::util::read_capped(answer, max)
        .await
        .map_err(|e| format!("The download failed: {e}"))?
        .ok_or_else(|| "The download is bigger than any release: it is not installed.".to_string())
}

/// The SHA-256 written in a `.sha256` file (`<hex>  <name>`), lowercase.
fn checksum_in(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?.to_ascii_lowercase();
    (first.len() == 64 && first.chars().all(|c| c.is_ascii_hexdigit())).then_some(first)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The program in a release zip: its one `orthanc-portal.exe` (in the zip's folder).
fn program_in_zip(zip: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let bad = |e: String| format!("The release zip cannot be read: {e}");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| bad(e.to_string()))?;
    let names: Vec<String> = archive
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.to_string()))
        .filter(|n| n == "orthanc-portal.exe" || n.ends_with("/orthanc-portal.exe"))
        .collect();
    let [name] = names.as_slice() else {
        return Err(bad(format!("{} programs named orthanc-portal.exe in it", names.len())));
    };
    let entry = archive.by_name(name).map_err(|e| bad(e.to_string()))?;
    if entry.size() > MAX_EXE {
        return Err(bad("the program is too big".into()));
    }
    let mut program = Vec::with_capacity(entry.size() as usize);
    entry.take(MAX_EXE).read_to_end(&mut program).map_err(|e| bad(e.to_string()))?;
    // A Windows program starts with "MZ".
    if !program.starts_with(b"MZ") {
        return Err(bad("orthanc-portal.exe is not a Windows program".into()));
    }
    Ok(program)
}

/// The names next to the program: the new one being written, and the old one kept until the next start.
fn side_files(exe: &Path) -> (PathBuf, PathBuf) {
    let name = exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "orthanc-portal.exe".into());
    (exe.with_file_name(format!("{name}.new")), exe.with_file_name(format!("{name}.old")))
}

/// Puts `program` in place of `exe`: the running program is renamed `.old` (Windows allows that),
/// the new one takes its name. On failure the running program keeps its name.
fn swap_program(exe: &Path, program: &[u8]) -> Result<(), String> {
    let (new, old) = side_files(exe);
    let folder = exe.parent().map(|p| p.display().to_string()).unwrap_or_default();
    std::fs::write(&new, program).map_err(|e| {
        format!("The portal cannot write in {folder} ({e}). Give its account the right to change that folder, or update it by hand.")
    })?;
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&new);
        return Err(format!("The running program cannot be renamed ({e}): it is not updated."));
    }
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&new);
        return Err(format!("The new program cannot be put in place ({e}): the running one is kept."));
    }
    Ok(())
}

/// Downloads and checks the release, then puts its program in place of this one. Gives its path.
async fn replace_program(release: &Release) -> Result<PathBuf, String> {
    let (zip_asset, sum_asset) = windows_assets(release)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10 * 60))
        .user_agent(concat!("orthanc-portal/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let sum_text = download(&client, &sum_asset.url, 4096).await?;
    let expected = checksum_in(&String::from_utf8_lossy(&sum_text))
        .ok_or_else(|| format!("{} holds no SHA-256: the release is not installed.", sum_asset.name))?;
    let zip = download(&client, &zip_asset.url, MAX_ZIP).await?;
    let exe = std::env::current_exe().map_err(|e| format!("The running program cannot be found: {e}"))?;
    tokio::task::spawn_blocking(move || {
        let found = sha256_hex(&zip);
        if found != expected {
            return Err(format!(
                "The download does not match its SHA-256 ({found} instead of {expected}): it is not installed."
            ));
        }
        let program = program_in_zip(&zip)?;
        swap_program(&exe, &program)?;
        Ok(exe)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Started as a Windows service? Services run without a logon session name.
fn is_service() -> bool {
    std::env::var_os("SESSIONNAME").is_none()
}

/// The exit code `main` ends with (a service stopped for an update: [`RESTART_EXIT_CODE`]).
static EXIT_CODE: Mutex<i32> = Mutex::new(0);

pub fn exit_code() -> i32 {
    *EXIT_CODE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the new program (unless a service manager will), then stops this one.
fn restart(state: &AppState, exe: &Path) {
    if is_service() {
        *EXIT_CODE.lock().unwrap_or_else(|e| e.into_inner()) = RESTART_EXIT_CODE;
        tracing::warn!("Update installed: stopping, the service manager starts the new version");
    } else {
        let started = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env(UPDATED_FROM, CURRENT)
            .spawn();
        if let Err(e) = started {
            // The new program is in place: it runs at the next start.
            finish(state, Err(("failed", format!("The update is installed but the new program could not be started ({e}): restart the portal."))));
            return;
        }
        tracing::warn!("Update installed: the new version is starting, this one stops");
    }
    finish(state, Ok(()));
    let state = state.clone();
    tokio::spawn(async move {
        // The answer to the page goes out first.
        tokio::time::sleep(Duration::from_millis(800)).await;
        state.stop();
    });
}

// ------------------------------------------------------------------------- at the next start

/// Where the version that ran last is kept (settings table).
const VERSION_KEY: &str = "running_version";

/// At start-up: writes `updated` in the audit log when the version differs from the one that ran
/// last. After the Windows self-update, first waits until the old process has freed `addr` (up to
/// a minute), and deletes the old program.
pub async fn after_update(state: &AppState, addr: &str) {
    // The version that ran last time: a different one means the portal was updated, by Update now,
    // the updater's nightly run or by hand. The audit log says so once.
    let previous = state.db.get_value(VERSION_KEY).ok().flatten();
    if previous.as_deref() != Some(CURRENT) {
        if let Err(e) = state.db.set_value(VERSION_KEY, CURRENT) {
            tracing::warn!("Cannot store the running version: {e}");
        }
    }
    let Ok(from) = std::env::var(UPDATED_FROM) else {
        if let Some(from) = previous.filter(|p| p != CURRENT) {
            state.db.audit("system", "updated", &format!("{from} -> {CURRENT}"));
            tracing::info!("Updated from {from} to {CURRENT}");
        }
        // Also after a service restart: the old program may still be there.
        remove_old_program().await;
        return;
    };
    // Started by the Windows self-update: the old process still holds the port for a moment.
    for _ in 0..120 {
        if std::net::TcpListener::bind(addr).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    state.db.audit("system", "updated", &format!("{from} -> {CURRENT}"));
    tracing::info!("Updated from {from} to {CURRENT}");
    remove_old_program().await;
}

/// Deletes `orthanc-portal.exe.old` (tries for a while: the old process may still be ending).
async fn remove_old_program() {
    let Ok(exe) = std::env::current_exe() else { return };
    let (_, old) = side_files(&exe);
    if !old.exists() {
        return;
    }
    tokio::spawn(async move {
        for _ in 0..30 {
            if std::fs::remove_file(&old).is_ok() || !old.exists() {
                return;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn install(kind: &'static str, os: &'static str) -> Install {
        Install { kind, os, compose_dir: None, exe: String::new(), source_dir: None, debug_build: false, systemd: false }
    }

    #[test]
    fn the_method_follows_the_installation() {
        let updater = Some(("http://updater:8080".to_string(), "t".to_string(), DEFAULT_IMAGE.to_string()));
        assert!(matches!(method_for(&install("docker", "linux"), updater), Method::Docker { .. }));
        assert_eq!(method_for(&install("docker", "linux"), None), Method::Unavailable("no_updater"));
        assert_eq!(method_for(&install("binary", "windows"), None), Method::Windows);
        assert_eq!(method_for(&install("binary", "linux"), None), Method::Unavailable("unsupported"));
        assert_eq!(method_for(&install("source", "windows"), None), Method::Unavailable("source"));
        assert!(valid_image("ghcr.io/huma2000/orthanc-portal:1"));
        assert!(!valid_image("ghcr.io/x?y=1&z") && !valid_image("Upper/Case") && !valid_image(""));
    }

    #[test]
    fn the_updater_answer_is_read() {
        let summary = |updated: u64, failed: u64| json!({ "summary": { "scanned": 3, "updated": updated, "failed": failed } });
        assert!(updater_outcome(200, &summary(1, 0)).is_ok());
        assert!(updater_outcome(202, &Value::Null).is_ok(), "accepted, running in the background");
        assert_eq!(updater_outcome(200, &summary(0, 0)).unwrap_err().0, "nothing");
        assert_eq!(updater_outcome(200, &summary(0, 1)).unwrap_err().0, "failed");
        let skipped = json!({"summary": {"scanned": 0, "updated": 0, "failed": 0, "skipped": 1}});
        assert_eq!(updater_outcome(200, &skipped).unwrap_err().0, "failed", "found but not recreated");
        assert!(updater_outcome(401, &Value::Null).unwrap_err().1.contains("UPDATER_TOKEN"));
        assert!(updater_outcome(429, &Value::Null).unwrap_err().1.contains("busy"));
    }

    fn release(assets: &[(&str, &str)]) -> Release {
        Release {
            tag: "v9.0.0".into(),
            name: String::new(),
            url: String::new(),
            published_at: String::new(),
            notes: String::new(),
            assets: assets.iter().map(|(name, url)| Asset { name: name.to_string(), url: url.to_string() }).collect(),
        }
    }

    #[test]
    fn only_this_projects_windows_zip_with_its_checksum() {
        let base = "https://github.com/huma2000/orthanc-portal/releases/download/v9.0.0/";
        let zip = "orthanc-portal-v9.0.0-windows-x64.zip";
        let good = release(&[(zip, &format!("{base}{zip}")), (&format!("{zip}.sha256"), &format!("{base}{zip}.sha256"))]);
        let (z, s) = windows_assets(&good).unwrap();
        assert_eq!((z.name.as_str(), s.name.as_str()), (zip, format!("{zip}.sha256").as_str()));
        let no_sum = release(&[(zip, &format!("{base}{zip}"))]);
        assert!(windows_assets(&no_sum).unwrap_err().contains("no checksum"));
        let elsewhere = release(&[
            (zip, "https://example.com/evil.zip"),
            (&format!("{zip}.sha256"), &format!("{base}{zip}.sha256")),
        ]);
        assert!(windows_assets(&elsewhere).unwrap_err().contains("not offered"));
        assert!(windows_assets(&release(&[])).unwrap_err().contains("no program for Windows"));
    }

    #[test]
    fn checksum_files_and_hashes() {
        let hex = "16bd663cbbfff267e41b9a3fa1dc49d21071f10d4d53ba216701aec986017d77";
        assert_eq!(checksum_in(&format!("{}  orthanc-portal.zip\n", hex.to_uppercase())).as_deref(), Some(hex));
        assert_eq!(checksum_in("not a checksum"), None);
        assert_eq!(checksum_in(""), None);
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            for (name, data) in files {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    #[test]
    fn the_program_is_taken_from_the_zip() {
        let good = zip_of(&[("orthanc-portal-v9/orthanc-portal.exe", b"MZ program"), ("orthanc-portal-v9/README.md", b"x")]);
        assert_eq!(program_in_zip(&good).unwrap(), b"MZ program");
        assert!(program_in_zip(&zip_of(&[("orthanc-portal-v9/README.md", b"x")])).is_err(), "no program");
        assert!(program_in_zip(&zip_of(&[("a/orthanc-portal.exe", b"MZ"), ("b/orthanc-portal.exe", b"MZ")])).is_err(), "two");
        assert!(program_in_zip(&zip_of(&[("v/orthanc-portal.exe", b"#!/bin/sh")])).is_err(), "not a Windows program");
        assert!(program_in_zip(b"not a zip").is_err());
    }

    #[test]
    fn the_program_is_swapped_and_the_old_one_kept() {
        let dir = std::env::temp_dir().join(format!("portal-swap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("orthanc-portal.exe");
        std::fs::write(&exe, b"MZ old").unwrap();
        swap_program(&exe, b"MZ new").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ new");
        assert_eq!(std::fs::read(dir.join("orthanc-portal.exe.old")).unwrap(), b"MZ old");
        assert!(!dir.join("orthanc-portal.exe.new").exists());
        // Again: the previous .old is replaced.
        swap_program(&exe, b"MZ newer").unwrap();
        assert_eq!(std::fs::read(dir.join("orthanc-portal.exe.old")).unwrap(), b"MZ new");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

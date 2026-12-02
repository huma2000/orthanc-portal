//! # routes/about.rs
//!
//! **Settings > About** (administrators): which program this is, under which licence, and what it
//! is built from.
//!
//! * `GET /api/admin/about`                        version, build, installation, running since,
//!   database, licence, project addresses, the Orthanc servers and their versions, the third-party
//!   software (name, version and licence of each crate)
//! * `GET /api/admin/about/third-party-licenses`   the notices of that software, as plain text
//!
//! The licence and the notices are compiled into the program (`LICENSE`,
//! `THIRD-PARTY-LICENSES.txt`, written by `tools/third_party_licenses.py` before each release), so
//! they are there on an intranet without internet access too. They are served straight from the
//! program's own memory: nothing is copied for a request.

use crate::auth::AuthUser;
use crate::error::AppResult;
use crate::permissions::Permission;
use crate::state::AppState;
use crate::updates::REPOSITORY;
use crate::util::now_unix;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Duration;

/// The portal's own licence.
const LICENSE: &str = include_str!("../../LICENSE");
/// The notices of the software built into the program.
const THIRD_PARTY: &str = include_str!("../../THIRD-PARTY-LICENSES.txt");
/// How long one Orthanc server may take to say its version.
const ORTHANC_TIMEOUT: Duration = Duration::from_secs(5);

/// When this run of the program started (set by `main`).
static STARTED_AT: OnceLock<i64> = OnceLock::new();

/// Notes the start of the program (called once by `main`).
pub fn mark_started() {
    let _ = STARTED_AT.set(now_unix());
}

/// The copyright line of the licence (`Copyright (c) 2026, Huma2000`).
fn copyright() -> &'static str {
    LICENSE.lines().map(str::trim).find(|l| l.starts_with("Copyright")).unwrap_or_default()
}

/// The software listed in the notices: `(name, version, licence)` of each crate. Each entry starts
/// after a line of `=` with "<name> <version>", then "Licence: ...".
pub fn third_party_crates(notices: &str) -> Vec<(&str, &str, &str)> {
    let mut found = Vec::new();
    let mut lines = notices.lines();
    while let Some(line) = lines.next() {
        if line.len() < 10 || !line.bytes().all(|b| b == b'=') {
            continue;
        }
        let Some(head) = lines.next() else { break };
        let mut parts = head.split_whitespace();
        let (Some(name), Some(version), None) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Some(licence) = lines.next().and_then(|l| l.strip_prefix("Licence:")) else { continue };
        found.push((name, version, licence.trim()));
    }
    found
}

/// One library the program is built from (borrowed from the compiled-in notices).
#[derive(Serialize)]
struct Crate {
    name: &'static str,
    version: &'static str,
    licence: &'static str,
}

/// The libraries of the notices, read once (the notices never change while the program runs):
/// about 200 entries pointing into the compiled-in text, nothing copied.
fn crates() -> &'static [Crate] {
    static CRATES: OnceLock<Vec<Crate>> = OnceLock::new();
    CRATES.get_or_init(|| {
        third_party_crates(THIRD_PARTY)
            .into_iter()
            .map(|(name, version, licence)| Crate { name, version, licence })
            .collect()
    })
}

/// `GET /api/admin/about`
pub async fn about(State(state): State<AppState>, AuthUser(user): AuthUser) -> AppResult<Json<Value>> {
    user.require(Permission::Admin)?;
    let settings = state.settings.get();
    let version = env!("CARGO_PKG_VERSION");
    let install = crate::updates::this_install();

    // The version of each Orthanc server, asked at the same time (a server that does not answer
    // within a few seconds is shown as not reachable).
    let servers = state.orthancs.all_enabled();
    let orthanc: Vec<Value> = futures_util::future::join_all(servers.iter().map(|(info, client)| async move {
        match tokio::time::timeout(ORTHANC_TIMEOUT, client.get_json("/system")).await {
            Ok(Ok(system)) => json!({
                "key": info.key, "label": info.label, "reachable": true,
                "version": system["Version"].as_str().unwrap_or_default(),
            }),
            Ok(Err(e)) => json!({ "key": info.key, "label": info.label, "reachable": false, "error": e.to_string() }),
            Err(_) => {
                json!({ "key": info.key, "label": info.label, "reachable": false, "error": "did not answer in time" })
            }
        }
    }))
    .await;

    let crates = crates();
    let (db_path, db_bytes) = state.db.file_info();

    Ok(Json(json!({
        "name": "Orthanc Portal",
        "version": version,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "install": install.kind,
        "program": install.exe,
        "started_at": STARTED_AT.get(),
        "now": now_unix(),
        "database": { "path": db_path, "size": db_bytes },
        "license": {
            "name": "BSD 3-Clause License",
            "spdx": env!("CARGO_PKG_LICENSE"),
            "copyright": copyright(),
            "text": LICENSE,
        },
        "repository": format!("https://github.com/{REPOSITORY}"),
        "release_notes": format!("https://github.com/{REPOSITORY}/releases/tag/v{version}"),
        "third_party": { "crates": crates, "notices_size": THIRD_PARTY.len() },
        // Weasis is put on patient CDs (Settings > Features): it keeps its own licence on each CD.
        "cd_viewer": (settings.cd_viewer == "weasis").then(|| json!({ "name": "Weasis", "licence": "EPL-2.0 OR Apache-2.0" })),
        "orthanc": orthanc,
        "update": crate::updates::newer_release(&state),
    })))
}

/// `GET /api/admin/about/third-party-licenses`: the notices, as they were shipped.
pub async fn third_party_licenses(AuthUser(user): AuthUser) -> AppResult<Response> {
    user.require(Permission::Admin)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            // The same for every request of this version; the page links to it with the version in
            // the address (`?v=`), so an upgraded portal is never shown an older copy.
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        THIRD_PARTY,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every crate of the notices is listed, with its version and licence, and nothing else is.
    #[test]
    fn the_software_listed_in_the_notices() {
        let crates = third_party_crates(THIRD_PARTY);
        assert!(crates.len() > 100, "{} crates", crates.len());
        assert!(crates.iter().all(|(name, version, licence)| !name.is_empty()
            && version.chars().next().is_some_and(|c| c.is_ascii_digit())
            && !licence.is_empty()));
        assert!(crates.iter().any(|(name, _, _)| *name == "axum"));
        // The header of the file (a title underlined with "=") is not a crate.
        assert!(!crates.iter().any(|(name, _, _)| *name == "The"));
        assert_eq!(copyright(), "Copyright (c) 2026, Huma2000");
    }
}

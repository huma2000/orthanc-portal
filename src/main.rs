//! # Orthanc Portal
//!
//! A web front-end for an **Orthanc PACS** (recent releases, 1.12.5 or newer),
//! written in Rust (axum).
//!
//! * Consult: search studies and series, filter by modality (CT, MR, US, RX...).
//! * Visualise: Weasis (desktop) or OHIF (in the browser), both fed through an
//!   authenticated read-only proxy so Orthanc is never exposed.
//! * Upload DICOM files / ZIPs.   * Download studies or series as ZIP.
//! * Send a study to a remote DICOM node (an Orthanc "modality") and follow it.
//! * Users with per-user permissions (read / visualize / upload / download / send / admin).
//! * **Everything is configured from the web interface** by administrators:
//!   Orthanc connection, ports, sessions, upload limit, roles, DICOM nodes, users.
//!
//! ## Intranet vs internet
//! The program listens on **two ports** (both changeable in Settings):
//! * default 0.0.0.0:8080 - the full interface, for staff on the intranet;
//! * default 0.0.0.0:8081 - INVITATION LINKS ONLY. Point the Cloudflare Tunnel at this
//!   one. There are no accounts, no search and no settings there: a guest opens a share
//!   link, types its password and can view (and download a limited number of times) that
//!   one study. See `routes/guest.rs`.
//!
//! ## Start-up in one paragraph
//! Only three things come from the environment because they are needed before
//! the database can be read: `DATABASE_PATH`, the first administrator
//! (`ADMIN_USERNAME`/`ADMIN_PASSWORD`) and the recovery flag `RESET_SETTINGS`.
//! All other settings are read from the database; the old environment variables
//! (`ORTHANC_URL`, `BIND_ADDR`...) are only used as the initial values until an
//! administrator saves the Settings form.
//!
//! ## Source layout
//! | File                 | Role                                                   |
//! |----------------------|--------------------------------------------------------|
//! | `main.rs`            | start-up, housekeeping, graceful shutdown              |
//! | `config.rs`          | the few bootstrap values read from the environment     |
//! | `settings.rs`        | all settings editable from the web (stored in SQLite)  |
//! | `server.rs`          | runs / re-opens the two HTTP listeners at runtime      |
//! | `error.rs`           | `AppError` -> HTTP status + JSON                       |
//! | `permissions.rs`     | the eight permissions of staff accounts                |
//! | `db.rs`              | SQLite: users, audit log, transfers, settings          |
//! | `auth.rs`            | passwords, sessions, tokens, throttling, guards        |
//! | `orthanc.rs`         | client for Orthanc's REST API (reconfigurable live)    |
//! | `branding.rs`        | uploaded logo / website icon: validation + memory copy |
//! | `sharing.rs`         | invitation links: password/token generation, guest rules |
//! | `thumbnails.rs`      | picks the preview image of a study/series + memory cache |
//! | `mailer.rs`          | share invitations sent by email (SMTP, Settings > Email) |
//! | `totp.rs`            | two-step sign-in: TOTP codes, recovery codes, QR codes |
//! | `forward.rs`         | auto-forward rules: follows Orthanc's changes, sends on |
//! | `models.rs`          | study / series / DICOM-node DTOs sent to the browser   |
//! | `util.rs`            | validation and helper functions                        |
//! | `state.rs`           | shared application state                               |
//! | `routes/*`           | HTTP endpoints (see `routes/mod.rs` for the URL map)   |

mod access;
mod auth;
mod branding;
mod cdviewer;
mod config;
mod db;
mod dicom_peek;
mod error;
mod forward;
mod mailer;
mod models;
mod orthanc;
mod permissions;
mod recycle;
mod routes;
mod selfupdate;
mod server;
mod servers;
mod settings;
mod sharing;
mod state;
mod thumbnails;
mod totp;
mod updates;
mod util;

use crate::auth::{LoginThrottle, TokenStore};
use crate::branding::BrandingStore;
use crate::config::Bootstrap;
use crate::db::Db;
use crate::orthanc::{OrthancClient, MIN_VERSION};
use crate::server::ListenerManager;
use crate::settings::{Settings, SettingsStore};
use crate::state::AppState;
use crate::thumbnails::ThumbnailCache;
use crate::util::now_unix;
use anyhow::anyhow;
use std::io::IsTerminal;
use std::sync::Arc;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 1. Load `.env` if present (ignored when absent), then start logging.
    //    Log level can be changed with RUST_LOG, e.g. RUST_LOG=debug.
    let _ = dotenvy::dotenv();
    routes::about::mark_started(); // "running since" in Settings > About
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        // Colour codes only when a person is watching a terminal, not in log files / Docker logs.
        .with_ansi(std::io::stdout().is_terminal())
        .init();

    // 2. Database and the very first administrator account.
    let boot = Bootstrap::from_env()?;
    let db = Db::open(&boot.database_path)?;
    auth::ensure_initial_admin(&db, &boot).await?;

    // 3. Settings: saved ones win, the environment only fills what was never saved.
    if boot.reset_settings {
        db.delete_settings()?;
        tracing::warn!("RESET_SETTINGS is on: the settings saved from the web interface were discarded");
    }
    let seed = Settings::from_env()?; // defaults + environment, also the port fallback below
    let mut settings = Settings::merged_with_stored(seed.clone(), db.load_settings()?);
    if boot.listeners_from_env {
        // Docker (and anyone who wants it): the ports are set where the container is
        // configured (.env / docker-compose), never by a value saved in the database.
        settings.take_listen_addresses_from(&seed);
        tracing::info!(
            "LISTENERS_FROM_ENV is on: listening addresses come from BIND_ADDR / REMOTE_BIND_ADDR \
             and cannot be changed in Settings"
        );
    }

    // 4. Shared state, used by both listeners (which differ only in the routes they serve).
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let stop_tx = Arc::new(stop_tx);
    let mut stop_wait = stop_rx.clone();
    let listeners = ListenerManager::new(stop_rx);
    let orthanc = OrthancClient::new(&settings)?;
    let branding = BrandingStore::load(&db)?; // uploaded logo / website icon
    let state = AppState {
        settings: SettingsStore::new(settings.clone()),
        db,
        orthanc: orthanc.clone(),
        orthancs: servers::OrthancPool::new(orthanc.clone(), &settings)?,
        sessions: TokenStore::default(),
        weasis_tokens: TokenStore::default(),
        share_sessions: TokenStore::default(),
        guest_members: Default::default(),
        login_tickets: TokenStore::default(),
        upload_sessions: TokenStore::default(),
        throttle: LoginThrottle::default(),
        guest_throttle: LoginThrottle::default(),
        listeners: listeners.clone(),
        thumbs: ThumbnailCache::new(),
        branding,
        admin_lock: Arc::new(tokio::sync::Mutex::new(())),
        listeners_from_env: boot.listeners_from_env,
        stopper: stop_tx.clone(),
    };

    // Compute the throw-away password hash used for unknown user names now, so the very first
    // failed login does not take longer than the following ones.
    tokio::spawn(async {
        let _ = auth::verify_password(None, "warm-up".into()).await;
    });

    // 5. Orthanc check in the background: an unreachable or too-old Orthanc must not
    //    keep the portal down, because an administrator fixes it in the Settings screen.
    tokio::spawn(check_orthanc(orthanc));

    // 5b. Auto-forward rules (Settings > Auto-forward): follows Orthanc's changes in the background.
    tokio::spawn(forward::run(state.clone()));
    // 5c. New versions on GitHub (Settings > General): once a day, administrators are told.
    tokio::spawn(updates::run(state.clone()));
    // 5d. Weasis for patient CDs: downloaded once, when it is the CD viewer and it is missing.
    cdviewer::download_if_wanted(&state);
    // Patient CD exports interrupted by the last stop leave files behind: remove them.
    routes::export::clean_export_dir(&routes::export::export_dir(&state));

    // 6. Housekeeping task: every 10 minutes forget expired sessions/tokens, and delete
    //    audit/transfer records older than the retention period (Settings; 0 = keep all).
    //    Also: the anonymized copies of share links that ended, and the automatic backups.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(600));
            loop {
                tick.tick().await;
                state.sessions.purge_expired();
                state.weasis_tokens.purge_expired();
                state.share_sessions.purge_expired();
                state.upload_sessions.purge_expired();
                state.login_tickets.purge_expired();
                state.throttle.purge_old();
                state.guest_throttle.purge_old();
                routes::shares::delete_ended_copies(&state).await;
                routes::backup::backup_if_due(&state).await;
                // The recycle bin's expired copies, and the retention rule (once a day).
                recycle::housekeeping(&state).await;
                // The kept passwords of links that have expired are not needed any more (and none
                // at all while keeping them is switched off: one written as it was switched off).
                let all = !state.settings.get().share_keep_passwords;
                if let Err(e) = state.db.forget_share_passwords(now_unix(), all) {
                    tracing::warn!("could not erase the passwords of expired share links: {e}");
                }

                let days = state.settings.get().audit_retention_days;
                if days > 0 {
                    // Blocking work (possibly millions of rows the first time): off the async workers.
                    let db = state.db.clone();
                    let cutoff = now_unix() - (days as i64) * 86_400;
                    match tokio::task::spawn_blocking(move || db.purge_older_than(cutoff)).await {
                        Ok(Ok(removed)) if removed > 0 => {
                            tracing::info!("Deleted {removed} audit/transfer records older than {days} days")
                        }
                        Ok(Ok(_)) => {}
                        Ok(Err(e)) => tracing::warn!("audit clean-up failed: {e}"),
                        Err(e) => tracing::warn!("audit clean-up task failed: {e}"),
                    }
                }
            }
        });
    }

    // 7. Stop signal (Ctrl+C / SIGTERM = docker stop) shared by both listeners.
    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = stop_tx.send(true);
    });

    // 8. Start the listeners. The intranet one is essential; if its saved address
    //    cannot be opened (port taken after a reboot...) fall back to the address of
    //    the environment (BIND_ADDR, default 0.0.0.0:8080) so an administrator can
    //    still reach the Settings screen and fix it.
    let mut effective = settings.clone();
    effective.remote_enabled = false;
    // Started by "Update now" on the Windows program: the old process is still freeing the port.
    selfupdate::after_update(&state, &effective.bind_addr).await;
    if let Err(e) = listeners.apply(&state, &effective).await {
        if effective.bind_addr == seed.bind_addr {
            return Err(anyhow!(
                "cannot start the intranet listener: {e}. Another program probably uses this port: \
                 choose a free one with BIND_ADDR (e.g. BIND_ADDR=0.0.0.0:9080) in .env or the environment"
            ));
        }
        tracing::error!("{e}. Falling back to {} (BIND_ADDR) so you can correct it in Settings", seed.bind_addr);
        effective.bind_addr = seed.bind_addr.clone();
        listeners.apply(&state, &effective).await.map_err(|e| {
            anyhow!("cannot start the intranet listener: {e}. Choose a free port with BIND_ADDR in .env")
        })?;
    }
    if settings.remote_enabled {
        effective.remote_enabled = true;
        effective.remote_bind_addr = settings.remote_bind_addr.clone();
        if let Err(e) = listeners.apply(&state, &effective).await {
            tracing::error!(
                "The internet (share links only) listener could not start: {e}. If another program uses \
                 this port, choose a free one in Settings > Network or with REMOTE_BIND_ADDR"
            );
        }
    } else {
        tracing::warn!("The internet listener is disabled: share links cannot be opened from outside");
    }

    // 9. Run until asked to stop, then let the listeners finish their requests.
    let _ = stop_wait.wait_for(|stopping| *stopping).await;
    listeners.shutdown().await;
    tracing::info!("Shut down cleanly");
    // A Windows service stopped to finish an update: its exit code asks the service manager to start it again.
    let code = selfupdate::exit_code();
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

/// Waits (up to ~30 s) for Orthanc and reports what it finds in the log.
async fn check_orthanc(orthanc: OrthancClient) {
    let mut last_error = String::new();
    for attempt in 1..=15 {
        match orthanc.info().await {
            Ok(info) if info.supported => {
                tracing::info!("Connected to Orthanc {}", info.version);
                return;
            }
            Ok(info) => {
                tracing::error!(
                    "Orthanc {} is not supported: this portal needs Orthanc {}.{}.{} or newer with the \
                     'HasExtendedFind' capability. Searches will fail until Orthanc is upgraded.",
                    info.version,
                    MIN_VERSION.0,
                    MIN_VERSION.1,
                    MIN_VERSION.2
                );
                return;
            }
            Err(e) => {
                last_error = e.to_string();
                if attempt < 15 {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    }
    tracing::warn!("Orthanc is not reachable ({last_error}). Check Settings > Orthanc connection.");
}

/// Completes when the process is asked to stop (Ctrl+C or SIGTERM).
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

//! # routes/bin.rs
//!
//! **Configuration > Recycle bin** (administrators): the deleted studies and series kept for a
//! while, and the retention rule. See `recycle.rs`.
//!
//! * `GET    /api/admin/recycle`               the bin, newest first, and its total size
//! * `POST   /api/admin/recycle/{id}/restore`  sends it back to its Orthanc server
//! * `DELETE /api/admin/recycle/{id}`          deletes it for good now
//! * `GET    /api/admin/retention`             what the retention rule deletes: count and examples
//! * `POST   /api/admin/retention/run`         applies the rule now (otherwise once a day)

use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::models::StudySummary;
use crate::permissions::Permission;
use crate::recycle;
use crate::state::AppState;
use crate::util::now_unix;
use axum::extract::{Path, State};
use axum::Json;
use serde_json::{json, Value};

pub async fn list(State(state): State<AppState>, AuthUser(admin): AuthUser) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    let entries = state.db.bin_entries()?;
    let settings = state.settings.get();
    let total: i64 = entries.iter().map(|e| e.size).sum();
    let days = settings.recycle_bin_days as i64;
    let rows: Vec<Value> = entries
        .iter()
        .map(|e| {
            let mut row = json!(e);
            // When it leaves the bin for good (none while the bin is switched off).
            row["expires_at"] = if days > 0 { json!(e.deleted_at + days * 86_400) } else { Value::Null };
            row
        })
        .collect();
    Ok(Json(json!({
        "entries": rows,
        "total_size": total,
        "days": settings.recycle_bin_days,
        "folder": recycle::bin_dir(&state).to_string_lossy(),
    })))
}

/// One restore or retention run at a time (a double click must not send a ZIP twice; they can
/// take minutes, so the lock of the user administration is not used).
static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn entry(state: &AppState, id: i64) -> AppResult<crate::db::BinEntry> {
    state.db.bin_entry(id)?.ok_or(AppError::NotFound)
}

fn describe(e: &crate::db::BinEntry) -> String {
    format!(
        "{} {}:{} ({} | {} | {})",
        e.level,
        e.server,
        e.orthanc_id,
        e.patient_name.replace('^', " "),
        e.study_date,
        e.description
    )
}

pub async fn restore(
    State(state): State<AppState>,
    AuthUser(admin): AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    let entry = entry(&state, id)?;
    // One restore at a time per entry: a double click must not send the ZIP twice.
    let _one = BUSY.lock().await;
    let entry = state.db.bin_entry(entry.id)?.ok_or(AppError::NotFound)?;
    let study = recycle::restore(&state, &entry).await?;
    state.db.audit_access(
        &admin.username,
        "recycle_restored",
        &describe(&entry),
        Some(entry.patient_id.as_str()).filter(|p| !p.is_empty()),
        Some(entry.study_uid.as_str()).filter(|u| !u.is_empty()),
    );
    Ok(Json(json!({ "restored": study })))
}

pub async fn purge(
    State(state): State<AppState>,
    AuthUser(admin): AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    let entry = entry(&state, id)?;
    recycle::purge(&state, &entry).await?;
    state.db.audit_access(
        &admin.username,
        "recycle_purged",
        &describe(&entry),
        Some(entry.patient_id.as_str()).filter(|p| !p.is_empty()),
        Some(entry.study_uid.as_str()).filter(|u| !u.is_empty()),
    );
    Ok(Json(json!({ "ok": true })))
}

/// What the retention rule deletes now, on each server: how many studies, and the first ones.
pub async fn retention(State(state): State<AppState>, AuthUser(admin): AuthUser) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    let settings = state.settings.get();
    let now = now_unix();
    let Some(query) = recycle::retention_query(&settings, now) else {
        return Ok(Json(json!({ "enabled": false, "servers": [] })));
    };
    let mut servers = Vec::new();
    for (info, orthanc) in state.orthancs.all_enabled() {
        let count = orthanc.post_json("/tools/count-resources", &query).await.ok().and_then(|v| v["Count"].as_u64());
        let mut first = query.clone();
        first["Limit"] = json!(10);
        first["ResponseContent"] = json!(["MainDicomTags"]);
        first["OrderBy"] = json!([{ "Type": "DicomTag", "Key": "StudyDate", "Direction": "ASC" }]);
        let examples: Vec<StudySummary> = match orthanc.find(&first).await {
            Ok(found) => found.iter().map(|s| StudySummary::from_orthanc(s).on_server(&info.key)).collect(),
            Err(e) => {
                servers.push(json!({ "key": info.key, "label": info.label, "error": e.to_string() }));
                continue;
            }
        };
        servers.push(json!({ "key": info.key, "label": info.label, "count": count, "examples": examples }));
    }
    Ok(Json(json!({
        "enabled": true,
        "years": settings.retention_years,
        "before": recycle::retention_cutoff(settings.retention_years, now),
        "keep_label": settings.retention_keep_label,
        "recycle_bin_days": settings.recycle_bin_days,
        "servers": servers,
    })))
}

pub async fn run_retention(State(state): State<AppState>, AuthUser(admin): AuthUser) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    if state.settings.get().retention_years == 0 {
        return Err(AppError::BadRequest("The retention rule is switched off".into()));
    }
    let _one = BUSY.lock().await;
    let deleted = recycle::run_retention(&state).await?;
    state.db.audit(&admin.username, "retention_run", &format!("{deleted} studies deleted"));
    Ok(Json(json!({ "deleted": deleted })))
}

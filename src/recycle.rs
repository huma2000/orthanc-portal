//! # recycle.rs
//!
//! **The recycle bin and the retention rule.**
//!
//! * Deleting a study or a series (Delete buttons, the retention rule) first saves Orthanc's ZIP
//!   of it in the data folder (`recycle/`), then deletes it from Orthanc. If the copy cannot be
//!   made, nothing is deleted. The copy stays for `recycle_bin_days` (Settings; 0 = deleting is
//!   final), and an administrator can restore it (Configuration > Recycle bin): the ZIP is sent
//!   back to the same Orthanc server, which files the images again under the same UIDs, and the
//!   study gets its labels back. Single images are deleted for good (no bin).
//! * Retention: once a day, the studies older than `retention_years` (by their study date) are
//!   deleted through the bin, except those with the label `retention_keep_label`. Off by default;
//!   Configuration > Recycle bin shows what the rule would delete before it is switched on.

use crate::db::BinEntry;
use crate::error::{AppError, AppResult};
use crate::models::StudySummary;
use crate::orthanc::{ArchiveKind, OrthancClient};
use crate::settings::Settings;
use crate::state::AppState;
use crate::util::{civil_from_days, days_from_civil, is_valid_orthanc_id, now_unix};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::io::AsyncWriteExt;

/// The folder of the bin's ZIP files.
pub fn bin_dir(state: &AppState) -> PathBuf {
    state.db.data_dir().join("recycle")
}

/// What can go to the bin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinLevel {
    Study,
    Series,
}

impl BinLevel {
    fn path(self) -> &'static str {
        match self {
            BinLevel::Study => "studies",
            BinLevel::Series => "series",
        }
    }
}

fn io_error(what: &str, e: std::io::Error) -> AppError {
    AppError::Internal(format!("{what}: {e}"))
}

/// Deletes a study or series from Orthanc, keeping a copy in the bin while it is switched on.
/// Gives the bin entry's id (`None`: deleted for good).
pub async fn delete(
    state: &AppState,
    orthanc: &OrthancClient,
    server: &str,
    level: BinLevel,
    id: &str,
    by: &str,
    reason: &str,
) -> AppResult<Option<i64>> {
    let path = format!("/{}/{id}", level.path());
    if state.settings.get().recycle_bin_days == 0 {
        orthanc.delete(&path).await?;
        return Ok(None);
    }
    // What it is (the bin's list names the patient and the study).
    let (study, series_description) = match level {
        BinLevel::Study => (orthanc.get_json(&path).await?, None),
        BinLevel::Series => {
            let series = orthanc.get_json(&path).await?;
            let parent = series["ParentStudy"].as_str().unwrap_or_default();
            let study = if is_valid_orthanc_id(parent) {
                orthanc.get_json(&format!("/studies/{parent}")).await.unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            let description = series["MainDicomTags"]["SeriesDescription"].as_str().unwrap_or_default().to_string();
            let modality = series["MainDicomTags"]["Modality"].as_str().unwrap_or_default().to_string();
            (study, Some(format!("{modality} {description}").trim().to_string()))
        }
    };
    let labels: Vec<String> = match level {
        BinLevel::Study => orthanc
            .get_json(&format!("/studies/{id}/labels"))
            .await
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default(),
        BinLevel::Series => Vec::new(),
    };
    let summary = StudySummary::from_orthanc(&study);

    // The copy first: without it, nothing is deleted.
    let dir = bin_dir(state);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| io_error("cannot create the recycle bin folder", e))?;
    let now = now_unix();
    let token = crate::util::random_token();
    let file = format!("{now}-{}.zip", &token[..token.len().min(16)]);
    let full = dir.join(&file);
    let kind = match level {
        BinLevel::Study => ArchiveKind::Study,
        BinLevel::Series => ArchiveKind::Series,
    };
    let size = match save_archive(orthanc, kind, id, &full).await {
        Ok(size) => size,
        Err(e) => {
            let _ = tokio::fs::remove_file(&full).await;
            return Err(AppError::Upstream(format!(
                "the copy for the recycle bin could not be made, so nothing was deleted ({e})"
            )));
        }
    };
    let description = match series_description {
        Some(series) => format!("{} > {series}", summary.study_description),
        None => summary.study_description.clone(),
    };
    let entry = BinEntry {
        id: 0,
        server: server.to_string(),
        level: match level {
            BinLevel::Study => "study".into(),
            BinLevel::Series => "series".into(),
        },
        orthanc_id: id.to_string(),
        study_uid: summary.study_instance_uid.clone(),
        patient_id: summary.patient_id.clone(),
        patient_name: summary.patient_name.clone(),
        study_date: summary.study_date.clone(),
        description,
        labels,
        file: file.clone(),
        size,
        deleted_by: by.to_string(),
        deleted_at: now,
        reason: reason.to_string(),
    };
    let bin_id = state.db.add_to_bin(&entry)?;
    if let Err(e) = orthanc.delete(&path).await {
        let _ = state.db.remove_from_bin(bin_id);
        let _ = tokio::fs::remove_file(&full).await;
        return Err(e);
    }
    Ok(Some(bin_id))
}

/// Writes Orthanc's ZIP of a study or series to `path`, as it arrives. Gives its size.
async fn save_archive(orthanc: &OrthancClient, kind: ArchiveKind, id: &str, path: &PathBuf) -> AppResult<i64> {
    let answer = orthanc.archive(kind, id, false).await?;
    let mut out = tokio::fs::File::create(path).await.map_err(|e| io_error("cannot write to the recycle bin", e))?;
    let mut stream = answer.bytes_stream();
    let mut size: i64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        out.write_all(&chunk).await.map_err(|e| io_error("cannot write to the recycle bin", e))?;
        size += chunk.len() as i64;
    }
    out.flush().await.map_err(|e| io_error("cannot write to the recycle bin", e))?;
    out.sync_all().await.map_err(|e| io_error("cannot write to the recycle bin", e))?;
    if size == 0 {
        return Err(AppError::Upstream("Orthanc sent an empty archive".into()));
    }
    Ok(size)
}

/// Sends an entry of the bin back to its Orthanc server; the entry and its file are then removed.
/// Gives the restored study (`key:id`).
pub async fn restore(state: &AppState, entry: &BinEntry) -> AppResult<String> {
    let orthanc = state.orthancs.stored(&entry.server).map_err(|_| {
        AppError::BadRequest(format!(
            "The Orthanc server it was deleted from ({}) is not available: switch it on again in Settings > Orthanc servers",
            entry.server
        ))
    })?;
    let full = bin_dir(state).join(&entry.file);
    let file = tokio::fs::File::open(&full)
        .await
        .map_err(|_| AppError::Internal(format!("the copy {} is missing from the recycle bin folder", entry.file)))?;
    let length = file.metadata().await.map(|m| m.len()).ok();
    // Orthanc takes a whole ZIP at once and answers with one result per file.
    let answer = orthanc.upload_instance(reqwest::Body::from(file), length).await?;
    let parent = |v: &Value| v["ParentStudy"].as_str().map(str::to_string);
    let study = match &answer {
        Value::Array(list) => list.iter().find_map(parent),
        other => parent(other),
    }
    .filter(|id| is_valid_orthanc_id(id))
    .unwrap_or_default();
    if entry.level == "study" && !study.is_empty() {
        for label in &entry.labels {
            if crate::routes::labels::valid_label(label) {
                let _ = orthanc.put_empty(&format!("/studies/{study}/labels/{label}")).await;
            }
        }
        crate::access::forget_all();
    }
    state.db.remove_from_bin(entry.id)?;
    let _ = tokio::fs::remove_file(&full).await;
    Ok(if study.is_empty() { String::new() } else { crate::servers::compound(&entry.server, &study) })
}

/// Removes an entry of the bin and its file for good.
pub async fn purge(state: &AppState, entry: &BinEntry) -> AppResult<()> {
    match tokio::fs::remove_file(bin_dir(state).join(&entry.file)).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_error("cannot delete the copy", e)),
    }
    state.db.remove_from_bin(entry.id)
}

/// Housekeeping: empties what has been in the bin longer than the settings say (nothing while
/// the bin is switched off: what it holds waits for an administrator), and applies the retention
/// rule once a day.
pub async fn housekeeping(state: &AppState) {
    let days = state.settings.get().recycle_bin_days;
    if days > 0 {
        let cutoff = now_unix() - (days as i64) * 86_400;
        match state.db.bin_expired(cutoff) {
            Ok(entries) => {
                for entry in entries {
                    match purge(state, &entry).await {
                        Ok(()) => state.db.audit(
                            "system",
                            "recycle_bin_emptied",
                            &format!("{} {} ({}) after {days} days", entry.level, entry.orthanc_id, entry.patient_id),
                        ),
                        Err(e) => tracing::warn!("recycle bin: cannot remove entry {}: {e}", entry.id),
                    }
                }
            }
            Err(e) => tracing::warn!("recycle bin: {e}"),
        }
    }
    retention_if_due(state).await;
}

// ================================================================== retention

/// When the retention rule last ran (it runs once a day).
static LAST_RETENTION: AtomicI64 = AtomicI64::new(0);
/// Studies deleted by one run at most (the next day goes on).
const RETENTION_BATCH: usize = 200;

/// The study date before which studies expire: `years` before today (YYYYMMDD; 29 February
/// becomes the 28th).
pub fn retention_cutoff(years: u64, now: i64) -> String {
    let (y, m, d) = civil_from_days(now.div_euclid(86_400));
    let y = y - years as i64;
    let d = if m == 2 && d == 29 { 28 } else { d };
    // Through days_from_civil and back, so the date is always a real one.
    let (y, m, d) = civil_from_days(days_from_civil(y, m) + d as i64 - 1);
    format!("{y:04}{m:02}{d:02}")
}

/// The Orthanc search of the expired studies (`None`: the rule is off).
pub fn retention_query(settings: &Settings, now: i64) -> Option<Value> {
    if settings.retention_years == 0 {
        return None;
    }
    // Strictly before the cut-off day ("A-B" includes B, so the day before). With a lower bound:
    // Orthanc compares dates as text, and an open range "-B" would also take the studies whose
    // date is empty.
    let cutoff = retention_cutoff(settings.retention_years, now);
    let range = format!("{EARLIEST_DATE}-{}", day_before(&cutoff));
    let mut query = json!({ "Level": "Study", "Query": { "StudyDate": range } });
    if !settings.retention_keep_label.is_empty() {
        query["Labels"] = json!([settings.retention_keep_label]);
        query["LabelsConstraint"] = json!("None");
    }
    Some(query)
}

/// The lower bound of the retention range: any real study date is after it.
const EARLIEST_DATE: &str = "18000101";

fn day_before(date: &str) -> String {
    let (y, m, d) = (
        date[0..4].parse::<i64>().unwrap_or(1970),
        date[4..6].parse::<u32>().unwrap_or(1),
        date[6..8].parse::<i64>().unwrap_or(1),
    );
    let (y, m, d) = civil_from_days(days_from_civil(y, m) + d - 2);
    format!("{y:04}{m:02}{d:02}")
}

async fn retention_if_due(state: &AppState) {
    let now = now_unix();
    if state.settings.get().retention_years == 0 || now - LAST_RETENTION.load(Ordering::Relaxed) < 86_400 {
        return;
    }
    LAST_RETENTION.store(now, Ordering::Relaxed);
    match run_retention(state).await {
        Ok(0) => {}
        Ok(n) => tracing::info!("retention: {n} expired studies deleted"),
        Err(e) => tracing::warn!("retention: {e}"),
    }
}

/// Deletes (through the bin) up to [`RETENTION_BATCH`] expired studies of every server.
pub async fn run_retention(state: &AppState) -> AppResult<usize> {
    let settings = state.settings.get();
    let Some(mut query) = retention_query(&settings, now_unix()) else { return Ok(0) };
    query["Limit"] = json!(RETENTION_BATCH);
    query["ResponseContent"] = json!(["MainDicomTags"]);
    let mut deleted = 0;
    for (info, orthanc) in state.orthancs.all_enabled() {
        let found = match orthanc.find(&query).await {
            Ok(found) => found,
            Err(e) => {
                tracing::warn!("retention: Orthanc server '{}' did not answer: {e}", info.key);
                continue;
            }
        };
        for study in found {
            let Some(id) = study["ID"].as_str().filter(|id| is_valid_orthanc_id(id)) else { continue };
            let s = StudySummary::from_orthanc(&study);
            match delete(state, &orthanc, &info.key, BinLevel::Study, id, "retention", "retention").await {
                Ok(_) => {
                    deleted += 1;
                    state.db.audit_access(
                        "retention",
                        "retention_deleted",
                        &format!(
                            "{} ({} | {} | {}) older than {} years",
                            crate::servers::compound(&info.key, id),
                            s.patient_name.replace('^', " "),
                            s.study_date,
                            s.study_description,
                            settings.retention_years
                        ),
                        Some(&s.patient_id),
                        Some(&s.study_instance_uid),
                    );
                }
                Err(e) => tracing::warn!("retention: cannot delete study {id}: {e}"),
            }
        }
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cutoff_is_years_before_today() {
        let day = |y, m, d| (days_from_civil(y, m) + d - 1) * 86_400 + 3600;
        assert_eq!(retention_cutoff(10, day(2026, 12, 4)), "20161204");
        assert_eq!(retention_cutoff(1, day(2024, 2, 29)), "20230228");
        assert_eq!(day_before("20160101"), "20151231");
        assert_eq!(day_before("20240301"), "20240229");
    }

    #[test]
    fn the_rule_spares_the_keep_label() {
        let mut settings = Settings::defaults();
        assert!(retention_query(&settings, 0).is_none(), "off by default");
        settings.retention_years = 5;
        let q = retention_query(&settings, (days_from_civil(2026, 12) + 3) * 86_400).unwrap();
        assert_eq!(q["Query"]["StudyDate"], "18000101-20211203", "never an open range: empty dates would match");
        assert_eq!(q["Labels"], json!(["keep"]));
        assert_eq!(q["LabelsConstraint"], "None");
        settings.retention_keep_label.clear();
        assert!(retention_query(&settings, 0).unwrap().get("Labels").is_none());
    }
}

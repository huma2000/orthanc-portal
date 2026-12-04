//! # routes/notes.rs
//!
//! **Notes on a study**: free text the staff write on a study ("called the owner", "second
//! opinion asked"...), with their history. Kept in the portal's database by StudyInstanceUID.
//! A note is never rewritten: a change is a new version, a deletion a mark; both stay in the
//! history. Anyone who may see the study (`read`) reads and writes notes; a note is changed or
//! deleted by its author or an administrator. Every change is in the audit log.
//!
//! * `GET    /api/studies/{id}/notes`             the notes (current ones and the history)
//! * `POST   /api/studies/{id}/notes`             `{ text, replaces? }` a note, or a new version
//! * `DELETE /api/studies/{id}/notes/{note}`      deletes one (it stays in the history)

use crate::auth::AuthUser;
use crate::db::User;
use crate::error::{AppError, AppResult};
use crate::permissions::Permission;
use crate::state::AppState;
use crate::util::{feature, is_valid_dicom_uid, now_unix};
use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

/// The longest note, in characters.
const MAX_NOTE: usize = 4000;

/// The study (checked: this person may see it), its UID and its patient.
async fn study_of(state: &AppState, user: &User, id: &str) -> AppResult<(String, String, String)> {
    user.require(Permission::Read)?;
    feature(state.settings.get().study_notes, "Notes on studies are switched off")?;
    let (orthanc, study) = crate::access::resolve(state, user, id, crate::access::Level::Study).await?;
    let json = orthanc.get_json(&format!("/studies/{}", study.id)).await?;
    let uid = json["MainDicomTags"]["StudyInstanceUID"].as_str().unwrap_or_default().to_string();
    if !is_valid_dicom_uid(&uid) {
        return Err(AppError::Upstream("the study has no valid StudyInstanceUID".into()));
    }
    let patient = json["PatientMainDicomTags"]["PatientID"].as_str().unwrap_or_default().to_string();
    Ok((study.compound(), uid, patient))
}

fn answer(state: &AppState, user: &User, uid: &str) -> AppResult<Json<Value>> {
    let notes = state.db.study_notes(uid)?;
    Ok(Json(json!({
        "notes": notes,
        "me": user.username,
        "admin": user.permissions.contains(Permission::Admin),
    })))
}

pub async fn list(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let (_, uid, _) = study_of(&state, &user, &id).await?;
    answer(&state, &user, &uid)
}

#[derive(Deserialize)]
pub struct NewNote {
    text: String,
    /// The note this one changes (a new version of it).
    #[serde(default)]
    replaces: Option<i64>,
}

/// May this person change or delete that note? Its author, or an administrator.
fn may_change(state: &AppState, user: &User, uid: &str, note: i64) -> AppResult<()> {
    let author = state.db.study_note_author(uid, note)?.ok_or(AppError::NotFound)?;
    if author != user.username && !user.permissions.contains(Permission::Admin) {
        return Err(AppError::Denied("Only its author or an administrator can change a note".into()));
    }
    Ok(())
}

pub async fn add(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    Json(req): Json<NewNote>,
) -> AppResult<Json<Value>> {
    let (study, uid, patient) = study_of(&state, &user, &id).await?;
    let text = req.text.trim();
    if text.is_empty() {
        return Err(AppError::BadRequest("Write something in the note".into()));
    }
    if text.chars().count() > MAX_NOTE {
        return Err(AppError::BadRequest(format!("A note can have at most {MAX_NOTE} characters")));
    }
    if let Some(old) = req.replaces {
        may_change(&state, &user, &uid, old)?;
    }
    let note = state.db.add_study_note(&uid, &user.username, text, req.replaces, now_unix())?;
    let (action, what) = match req.replaces {
        Some(old) => ("note_changed", format!("note {old} -> {note} on study {study}")),
        None => ("note_added", format!("note {note} on study {study}")),
    };
    state.db.audit_access(&user.username, action, &what, Some(&patient), Some(&uid));
    answer(&state, &user, &uid)
}

pub async fn delete(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((id, note)): Path<(String, i64)>,
) -> AppResult<Json<Value>> {
    let (study, uid, patient) = study_of(&state, &user, &id).await?;
    may_change(&state, &user, &uid, note)?;
    state.db.delete_study_note(&uid, note, &user.username, now_unix())?;
    state.db.audit_access(
        &user.username,
        "note_deleted",
        &format!("note {note} on study {study}"),
        Some(&patient),
        Some(&uid),
    );
    answer(&state, &user, &uid)
}

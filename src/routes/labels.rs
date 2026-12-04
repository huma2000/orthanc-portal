//! # routes/labels.rs
//!
//! **Labels** on studies (Orthanc's own labels, so they are also visible in Orthanc's tools):
//! short words such as `urgent`, `insurance` or `teaching` that staff put on studies to find
//! them again. Intranet listener only.
//!
//! * `GET    /api/labels`                      every label, with how many studies carry it (read)
//! * `PUT    /api/studies/{id}/labels/{label}` put a label on a study (labels or admin)
//! * `DELETE /api/studies/{id}/labels/{label}` take it off (labels or admin)
//!
//! An administrator can restrict the labels that may be created (Settings > Search & labels):
//! then only those can be put on studies (labels already in Orthanc can still be taken off).
//! The search itself (filter by labels, "without labels") is in `routes/studies.rs`.

use crate::auth::AuthUser;
use crate::db::User;
use crate::error::{AppError, AppResult};
use crate::orthanc::OrthancClient;
use crate::permissions::Permission;
use crate::servers::ResourceRef;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::Json;
use futures_util::{stream, StreamExt};
use serde_json::{json, Value};

/// Orthanc's rule for labels: letters, digits, `_` and `-` (we also cap the length).
pub fn valid_label(label: &str) -> bool {
    (1..=64).contains(&label.len()) && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// May this user put labels on studies and take them off? The `labels` permission, or an administrator.
pub fn can_edit_labels(user: &User) -> bool {
    user.permissions.contains(Permission::Labels) || user.permissions.contains(Permission::Admin)
}

/// Every label one Orthanc server knows (`GET /tools/labels`).
pub async fn server_labels(orthanc: &OrthancClient) -> AppResult<Vec<String>> {
    let value = orthanc.get_json("/tools/labels").await?;
    Ok(value.as_array().map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect()).unwrap_or_default())
}

/// The labels to offer: those in Orthanc plus the allowed ones not used yet, with the number of
/// studies of each (when counting is switched on and Orthanc can count).
/// Labels can be switched off altogether (Settings > Search & labels).
fn labels_on(state: &AppState) -> AppResult<()> {
    if state.settings.get().labels_enabled {
        Ok(())
    } else {
        Err(AppError::Denied("Labels are switched off (Settings > Search & labels)".into()))
    }
}

pub async fn list_labels(State(state): State<AppState>, AuthUser(user): AuthUser) -> AppResult<Json<Value>> {
    user.require(Permission::Read)?;
    labels_on(&state)?;
    let settings = state.settings.get();
    // The labels of every server this person may use (one that does not answer is left out,
    // unless none answers).
    let servers: Vec<OrthancClient> = state.orthancs.usable(&user).into_iter().map(|(_, client)| client).collect();
    let answers = futures_util::future::join_all(servers.iter().map(server_labels)).await;
    let mut names: Vec<String> = Vec::new();
    let mut first_error = None;
    let mut answered = false;
    for answer in answers {
        match answer {
            Ok(list) => {
                answered = true;
                for name in list {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            Err(e) => first_error = first_error.or(Some(e)),
        }
    }
    if let (false, Some(e)) = (answered, first_error) {
        return Err(e);
    }
    for allowed in &settings.available_labels {
        if !names.contains(allowed) {
            names.push(allowed.clone());
        }
    }
    // An account limited to some labels is offered those only (the others name studies it
    // cannot see).
    if let Some(mine) = crate::access::restriction(&user) {
        names.retain(|n| mine.contains(n));
        for label in mine {
            if !names.contains(label) {
                names.push(label.clone());
            }
        }
    }
    names.sort_by_key(|n| n.to_lowercase());

    let servers = &servers;
    let counting = settings.label_counts;
    let labels: Vec<Value> = stream::iter(names)
        .map(|name| async move {
            // The studies with that label on every server (none when no server can count).
            let count = if counting {
                let body = json!({ "Level": "Study", "Query": {}, "Labels": [name], "LabelsConstraint": "All" });
                let counts = futures_util::future::join_all(servers.iter().map(|orthanc| async {
                    orthanc.post_json("/tools/count-resources", &body).await.ok().and_then(|v| v["Count"].as_u64())
                }))
                .await;
                counts.into_iter().flatten().reduce(|a, b| a + b)
            } else {
                None
            };
            json!({ "name": name, "count": count })
        })
        .buffered(8)
        .collect()
        .await;
    let offered = match crate::access::restriction(&user) {
        Some(mine) => mine.to_vec(),
        None => settings.available_labels.clone(),
    };
    Ok(Json(json!({
        "labels": labels,
        "allowed": offered,
        "can_edit": can_edit_labels(&user),
        "restricted": crate::access::restriction(&user).is_some(),
    })))
}

/// Checks the request and gives the client of the study's server and the study.
async fn check_target(state: &AppState, user: &User, id: &str, label: &str) -> AppResult<(OrthancClient, ResourceRef)> {
    if !can_edit_labels(user) {
        return Err(AppError::Forbidden("labels"));
    }
    let target = crate::access::resolve(state, user, id, crate::access::Level::Study).await?;
    if !valid_label(label) {
        return Err(AppError::BadRequest(
            "A label can have 1 to 64 letters, digits, '-' or '_' (no spaces or accents)".into(),
        ));
    }
    // An account limited to some labels changes only those (the others are not its to see).
    if crate::access::restriction(user).is_some_and(|mine| !mine.iter().any(|l| l == label)) {
        return Err(AppError::Denied(format!("Your account cannot change the label '{label}'")));
    }
    Ok(target)
}

/// The labels of a study after a change (only those this person may see). Who may see the study
/// may have changed: the remembered checks are forgotten.
async fn labels_of(orthanc: &OrthancClient, user: &User, id: &str) -> AppResult<Json<Value>> {
    crate::access::forget_all();
    let labels = orthanc.get_json(&format!("/studies/{id}/labels")).await?;
    let mut labels: Vec<String> = serde_json::from_value(labels).unwrap_or_default();
    if let Some(mine) = crate::access::restriction(user) {
        labels.retain(|l| mine.contains(l));
    }
    Ok(Json(json!({ "labels": labels })))
}

pub async fn add_label(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((id, label)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let (orthanc, study) = check_target(&state, &user, &id, &label).await?;
    labels_on(&state)?;
    let allowed = &state.settings.get().available_labels;
    if !allowed.is_empty() && !allowed.contains(&label) {
        return Err(AppError::BadRequest(format!(
            "'{label}' is not one of the labels allowed by the administrator: {}",
            allowed.join(", ")
        )));
    }
    orthanc.put_empty(&format!("/studies/{}/labels/{label}", study.id)).await?;
    state.db.audit(&user.username, "label_added", &format!("{label} on study {study}"));
    labels_of(&orthanc, &user, &study.id).await
}

pub async fn remove_label(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((id, label)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let (orthanc, study) = check_target(&state, &user, &id, &label).await?;
    labels_on(&state)?;
    orthanc.delete(&format!("/studies/{}/labels/{label}", study.id)).await?;
    state.db.audit(&user.username, "label_removed", &format!("{label} from study {study}"));
    labels_of(&orthanc, &user, &study.id).await
}

#[cfg(test)]
mod tests {
    use super::valid_label;

    #[test]
    fn label_names() {
        assert!(valid_label("urgent") && valid_label("second-opinion") && valid_label("TEACHING_2026"));
        assert!(!valid_label("") && !valid_label("with space") && !valid_label("é") && !valid_label("a/b"));
        assert!(!valid_label(&"x".repeat(65)));
    }
}

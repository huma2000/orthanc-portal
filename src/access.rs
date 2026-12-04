//! # access.rs
//!
//! **Who saw which patient's images.** Every access to images is written to the audit log with
//! the patient's ID and the study's UID in columns of their own (`Db::audit_access`), so
//! Settings > Audit log can answer "who looked at this patient" or "at this study":
//!
//! * opening a study (its series), its images (the image list, a picture, the DICOM tags, a PDF);
//! * every viewer (OHIF, Stone, VolView, Weasis...): through the portal's DICOMweb proxy, by the
//!   study UID each request names; guests of a share link too;
//! * downloads, CD exports, sending, sharing...
//!
//! A viewer reads hundreds of images a minute: a view is written once per person, study and kind
//! of access every [`VIEW_INTERVAL`] (downloads and other explicit actions every time). Which
//! patient a series, an image or a UID belongs to is asked to Orthanc in the background: the
//! request that triggered it never waits.
//!
//! **Which studies an account may see.** An account (or its role) can be limited to the studies
//! carrying at least one of a list of labels (a referring vet, a department...): `User::labels`.
//! The other studies do not exist for it: searches only find the allowed ones, and every study,
//! series or image named in a request is checked ([`resolve`], [`check`], [`check_uid`]) and
//! answers "not found" otherwise. Administrators always see every study.

use crate::db::User;
use crate::error::{AppError, AppResult};
use crate::orthanc::OrthancClient;
use crate::permissions::Permission;
use crate::servers::ResourceRef;
use crate::state::AppState;
use crate::util::now_unix;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// A view of the same study by the same person is written at most once in this time.
const VIEW_INTERVAL: i64 = 15 * 60;
/// At most this many recent views are remembered (only to skip repeats).
const MAX_REMEMBERED: usize = 20_000;

/// (who, action, what) -> when last written.
type Recent = HashMap<(String, &'static str, String), i64>;
static RECENT: LazyLock<Mutex<Recent>> = LazyLock::new(Default::default);

/// True when this view was not written for a while (and notes it now).
fn first_in_a_while(who: &str, action: &'static str, what: &str, now: i64) -> bool {
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let key = (who.to_string(), action, what.to_string());
    if recent.get(&key).is_some_and(|at| now - at < VIEW_INTERVAL) {
        return false;
    }
    if recent.len() >= MAX_REMEMBERED {
        recent.retain(|_, at| now - *at < VIEW_INTERVAL);
        if recent.len() >= MAX_REMEMBERED {
            recent.clear();
        }
    }
    recent.insert(key, now);
    true
}

/// What was accessed, as Orthanc knows it.
pub enum Target {
    /// A study, by Orthanc ID.
    Study(String),
    /// A series, by Orthanc ID.
    Series(String),
    /// An image, by Orthanc ID.
    Instance(String),
    /// A study, by StudyInstanceUID (what viewers name).
    Uid(String),
}

impl Target {
    fn key(&self) -> &str {
        match self {
            Target::Study(id) | Target::Series(id) | Target::Instance(id) | Target::Uid(id) => id,
        }
    }
}

/// The patient's ID, the study's UID and a readable line of an expanded Orthanc study.
pub fn describe(study: &Value) -> (String, String, String) {
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
    let main = &study["MainDicomTags"];
    let patient = &study["PatientMainDicomTags"];
    let line = format!(
        "{} | {} | {}",
        text(&patient["PatientName"]).replace('^', " "),
        text(&main["StudyDate"]),
        text(&main["StudyDescription"])
    );
    (text(&patient["PatientID"]), text(&main["StudyInstanceUID"]), line)
}

/// Writes an access to a study already read (its expanded JSON). `once`: a view, written at most
/// once per [`VIEW_INTERVAL`]; otherwise an explicit action, written every time.
pub fn record_study(state: &AppState, who: &str, action: &'static str, study: &Value, shown: &str, once: bool) {
    let (patient, uid, line) = describe(study);
    let what = if uid.is_empty() { shown.to_string() } else { uid.clone() };
    if once && !first_in_a_while(who, action, &what, now_unix()) {
        return;
    }
    state.db.audit_access(who, action, &format!("{shown} ({line})"), Some(&patient), Some(&uid));
}

/// Writes an access to `target`, the patient and study being asked to Orthanc in the background.
/// `shown` is how the resource is named in the log (its ID, `key:id` on another server).
pub fn record(
    state: &AppState,
    who: &str,
    action: &'static str,
    orthanc: &OrthancClient,
    target: Target,
    shown: &str,
    once: bool,
) {
    if once && !first_in_a_while(who, action, target.key(), now_unix()) {
        return;
    }
    let (state, who, orthanc, shown) = (state.clone(), who.to_string(), orthanc.clone(), shown.to_string());
    tokio::spawn(async move {
        let study = match &target {
            Target::Study(id) => orthanc.get_json(&format!("/studies/{id}")).await.ok(),
            Target::Series(id) => orthanc.get_json(&format!("/series/{id}/study")).await.ok(),
            Target::Instance(id) => orthanc.get_json(&format!("/instances/{id}/study")).await.ok(),
            Target::Uid(uid) if crate::util::is_valid_dicom_uid(uid) => {
                let query = json!({
                    "Level": "Study", "Query": { "StudyInstanceUID": uid },
                    "ResponseContent": ["MainDicomTags"], "Limit": 1,
                });
                orthanc.find(&query).await.ok().and_then(|found| found.into_iter().next())
            }
            Target::Uid(_) => None,
        };
        match study {
            Some(study) => {
                let (patient, uid, line) = describe(&study);
                state.db.audit_access(&who, action, &format!("{shown} ({line})"), Some(&patient), Some(&uid));
            }
            // Not found (deleted meanwhile, Orthanc not answering): written with what is known.
            None => {
                let uid = match &target {
                    Target::Uid(uid) => Some(uid.as_str()),
                    _ => None,
                };
                state.db.audit_access(&who, action, &shown, None, uid);
            }
        }
    });
}

// ======================================================================= label restrictions

/// The labels this person is limited to: `None` = every study (administrators always).
pub fn restriction(user: &User) -> Option<&[String]> {
    if user.permissions.contains(Permission::Admin) {
        return None;
    }
    user.labels.as_deref()
}

/// The level of a resource named in a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Level {
    Study,
    Series,
    Instance,
}

/// How long a check is trusted (labels change: a study given or taken a label).
const CHECK_TTL: i64 = 60;
/// At most this many checks are remembered.
const MAX_CHECKS: usize = 50_000;

/// (user id, server key, level, Orthanc ID or UID) -> (allowed, when checked). A level of `None`
/// is a study named by its UID.
type Checks = HashMap<(i64, String, Option<Level>, String), (bool, i64)>;
static CHECKS: LazyLock<Mutex<Checks>> = LazyLock::new(Default::default);

fn checks() -> std::sync::MutexGuard<'static, Checks> {
    CHECKS.lock().unwrap_or_else(|e| e.into_inner())
}

fn cached(key: &(i64, String, Option<Level>, String), now: i64) -> Option<bool> {
    checks().get(key).filter(|(_, at)| now - at < CHECK_TTL).map(|(allowed, _)| *allowed)
}

fn remember(key: (i64, String, Option<Level>, String), allowed: bool, now: i64) {
    let mut map = checks();
    if map.len() >= MAX_CHECKS {
        map.retain(|_, (_, at)| now - *at < CHECK_TTL);
        if map.len() >= MAX_CHECKS {
            map.clear();
        }
    }
    map.insert(key, (allowed, now));
}

/// Forgets the checks of one account (its labels changed).
pub fn forget_user(user_id: i64) {
    checks().retain(|(id, ..), _| *id != user_id);
}

/// Forgets every check (a study was given or taken a label).
pub fn forget_all() {
    checks().clear();
}

/// What a study the person may not see answers: the same as a study that does not exist.
fn hidden() -> AppError {
    AppError::NotFound
}

/// May this person see this study, series or image? `NotFound` when not.
pub async fn check(user: &User, orthanc: &OrthancClient, resource: &ResourceRef, level: Level) -> AppResult<()> {
    let Some(allowed) = restriction(user) else { return Ok(()) };
    let now = now_unix();
    let key = (user.id, resource.server.clone(), Some(level), resource.id.clone());
    if let Some(ok) = cached(&key, now) {
        return if ok { Ok(()) } else { Err(hidden()) };
    }
    let study = match level {
        Level::Study => resource.id.clone(),
        Level::Series => orthanc.get_json(&format!("/series/{}", resource.id)).await?["ParentStudy"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        Level::Instance => orthanc.get_json(&format!("/instances/{}/study", resource.id)).await?["ID"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    };
    let ok = if crate::util::is_valid_orthanc_id(&study) {
        let labels = orthanc.get_json(&format!("/studies/{study}/labels")).await?;
        labels.as_array().is_some_and(|l| l.iter().filter_map(Value::as_str).any(|l| allowed.iter().any(|a| a == l)))
    } else {
        false
    };
    remember(key, ok, now);
    if ok {
        Ok(())
    } else {
        Err(hidden())
    }
}

/// May this person see the study with this StudyInstanceUID (what viewers name)? `NotFound` when not.
pub async fn check_uid(user: &User, orthanc: &OrthancClient, uid: &str) -> AppResult<()> {
    let Some(allowed) = restriction(user) else { return Ok(()) };
    if !crate::util::is_valid_dicom_uid(uid) {
        return Err(hidden());
    }
    let now = now_unix();
    let key = (user.id, String::new(), None, uid.to_string());
    if let Some(ok) = cached(&key, now) {
        return if ok { Ok(()) } else { Err(hidden()) };
    }
    let query = json!({
        "Level": "Study", "Query": { "StudyInstanceUID": uid },
        "Labels": allowed, "LabelsConstraint": "Any", "Limit": 1,
    });
    let ok = !orthanc.find(&query).await?.is_empty();
    remember(key, ok, now);
    if ok {
        Ok(())
    } else {
        Err(hidden())
    }
}

/// Reads an ID from a request (`id` or `key:id`), gives the client of its server, and checks this
/// person may see it: what every route that names a study, series or image goes through.
pub async fn resolve(
    state: &AppState,
    user: &User,
    raw: &str,
    level: Level,
) -> AppResult<(OrthancClient, ResourceRef)> {
    let (orthanc, resource) = state.orthancs.resolve(user, raw)?;
    check(user, &orthanc, &resource, level).await?;
    Ok((orthanc, resource))
}

/// Several studies that one Orthanc handles together (a ZIP, a CD, a link): each one checked.
pub async fn resolve_together(
    state: &AppState,
    user: &User,
    raws: &[&str],
) -> AppResult<(OrthancClient, String, Vec<String>)> {
    let (orthanc, server, ids) = state.orthancs.resolve_together(user, raws)?;
    if restriction(user).is_some() {
        for id in &ids {
            check(user, &orthanc, &ResourceRef { server: server.clone(), id: id.clone() }, Level::Study).await?;
        }
    }
    Ok((orthanc, server, ids))
}

/// The client of the server of a stored resource, checked like [`resolve`].
pub async fn of(state: &AppState, user: &User, resource: &ResourceRef, level: Level) -> AppResult<OrthancClient> {
    let orthanc = state.orthancs.of(user, resource)?;
    check(user, &orthanc, resource, level).await?;
    Ok(orthanc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_are_written_once_in_a_while() {
        assert!(first_in_a_while("alice", "view_images", "1.2.3", 1000));
        assert!(!first_in_a_while("alice", "view_images", "1.2.3", 1000 + VIEW_INTERVAL - 1));
        assert!(first_in_a_while("bob", "view_images", "1.2.3", 1000), "another person");
        assert!(first_in_a_while("alice", "view_tags", "1.2.3", 1000), "another kind of access");
        assert!(first_in_a_while("alice", "view_images", "1.2.3", 1000 + VIEW_INTERVAL), "later");
    }

    #[test]
    fn a_study_is_described_by_its_patient_and_uid() {
        let study = json!({
            "MainDicomTags": { "StudyInstanceUID": "1.2.3", "StudyDate": "20240517", "StudyDescription": "CT CHEST" },
            "PatientMainDicomTags": { "PatientID": "P-001", "PatientName": "DOE^JOHN" },
        });
        assert_eq!(describe(&study), ("P-001".into(), "1.2.3".into(), "DOE JOHN | 20240517 | CT CHEST".into()));
    }
}

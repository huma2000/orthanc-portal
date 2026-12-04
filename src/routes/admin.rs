//! # routes/admin.rs
//!
//! User management and audit trail. Every handler requires the `admin` permission.
//!
//! * `GET    /api/admin/users`       list users + available permissions + role presets
//! * `POST   /api/admin/users`       create a user
//! * `PUT    /api/admin/users/{id}`  change permissions / enable-disable / reset password
//! * `DELETE /api/admin/users/{id}`  delete a user
//! * `GET    /api/admin/audit`       latest audit entries
//!
//! Safety rules enforced here:
//!   * an administrator cannot disable, delete or demote **themself**;
//!   * the last active administrator can never be removed.

use crate::auth::{self, AuthUser};
use crate::db::{AuditFilter, User};
use crate::error::{AppError, AppResult};
use crate::mailer;
use crate::permissions::{Permission, PermissionSet};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

/// Usernames: 3-64 characters, letters, digits and `. _ @ -`.
fn validate_username(name: &str) -> AppResult<()> {
    let ok = (3..=64).contains(&name.chars().count())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-'));
    if ok {
        Ok(())
    } else {
        Err(AppError::BadRequest("The username must have 3-64 characters: letters, digits and . _ @ -".into()))
    }
}

/// A role key sent by the user form: empty (custom permissions) or one of the roles of
/// Settings > Security & roles.
fn validate_role(state: &AppState, role: &str) -> AppResult<String> {
    let role = role.trim();
    if role.is_empty() || state.settings.get().roles.iter().any(|r| r.key == role) {
        Ok(role.to_string())
    } else {
        Err(AppError::BadRequest(format!("Unknown role '{role}'")))
    }
}

/// `"servers"` in a user form: absent = keep (`None`), `null` = every server (`Some(None)`),
/// a list = only those (`Some(Some(list))`).
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Vec<String>>>, D::Error> {
    Option::<Vec<String>>::deserialize(d).map(Some)
}

/// The Orthanc servers of a user form, tidied and checked.
fn validate_servers(state: &AppState, servers: Option<Vec<String>>) -> AppResult<Option<Vec<String>>> {
    let servers = servers.map(|mut list| {
        crate::settings::tidy_server_keys(&mut list);
        list
    });
    state.settings.get().validate_server_access(&servers).map_err(|e| {
        let mut chars = e.chars();
        let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
        AppError::BadRequest(first + chars.as_str())
    })?;
    Ok(servers)
}

/// The labels of a user form (`None` = every study), tidied and checked.
fn validate_labels(labels: Option<Vec<String>>) -> AppResult<Option<Vec<String>>> {
    let labels = labels.map(|mut list| {
        crate::settings::tidy_server_keys(&mut list);
        list
    });
    crate::settings::validate_label_access(&labels).map_err(|e| {
        let mut chars = e.chars();
        let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
        AppError::BadRequest(first + chars.as_str())
    })?;
    Ok(labels)
}

/// How the servers (or labels) of an account are written in the audit log.
fn servers_text(servers: &Option<Vec<String>>) -> String {
    servers.as_ref().map_or_else(|| "all".into(), |list| list.join(","))
}

/// Lists all users together with the metadata the admin form needs.
pub async fn list_users(State(state): State<AppState>, AuthUser(admin): AuthUser) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    let permissions: Vec<Value> =
        Permission::ALL.iter().map(|p| json!({ "key": p.as_str(), "description": p.description() })).collect();
    // Each user with the role it is treated as and the view that gives (Settings > Appearance).
    let settings = state.settings.get();
    let users: Vec<Value> = state
        .db
        .list_users()?
        .into_iter()
        .map(|u| {
            let role = settings.role_of(&u.role, &u.permissions);
            let mut value = serde_json::to_value(&u).unwrap_or_default();
            value["effective_role"] = json!(role.map(|r| &r.key));
            value
        })
        .collect();
    Ok(Json(json!({
        "users": users,
        "permissions": permissions,
        // Roles are a setting: edited in Settings > Roles.
        "presets": settings.roles,
        // Every Orthanc server, for the "Servers this account can use" choice.
        "orthanc_servers": settings
            .servers()
            .iter()
            .map(|s| json!({ "key": s.key, "label": s.name(), "enabled": s.enabled }))
            .collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct CreateUser {
    username: String,
    password: String,
    /// Permission names, e.g. `["read", "visualize"]`.
    permissions: Vec<String>,
    /// Key of the role picked in the form (empty or absent = custom).
    #[serde(default)]
    role: String,
    /// Where the portal writes to this person (optional).
    #[serde(default)]
    email: String,
    /// The Orthanc servers it may use: `null` = all; absent = those of its role (all without one).
    #[serde(default, deserialize_with = "present")]
    servers: Option<Option<Vec<String>>>,
    /// The labels of the studies it may see: `null` = every study; absent = those of its role.
    #[serde(default, deserialize_with = "present")]
    labels: Option<Option<Vec<String>>>,
}

pub async fn create_user(
    State(state): State<AppState>,
    AuthUser(admin): AuthUser,
    Json(req): Json<CreateUser>,
) -> AppResult<Json<User>> {
    admin.require(Permission::Admin)?;
    let _one_at_a_time = state.admin_lock.lock().await;
    let username = req.username.trim().to_string();
    validate_username(&username)?;
    auth::validate_password(&req.password)?;
    let permissions = PermissionSet::parse_list(&req.permissions)?;
    let role = validate_role(&state, &req.role)?;
    let email = mailer::single_address(&req.email).map_err(AppError::BadRequest)?;
    let servers = match req.servers {
        Some(servers) => validate_servers(&state, servers)?,
        None => state.settings.get().roles.iter().find(|r| r.key == role).and_then(|r| r.servers.clone()),
    };
    let labels = match req.labels {
        Some(labels) => validate_labels(labels)?,
        None => state.settings.get().roles.iter().find(|r| r.key == role).and_then(|r| r.labels.clone()),
    };

    let hash = auth::hash_password(req.password).await?;
    let mut user = state.db.create_user(&username, &hash, &permissions, &role)?;
    if !email.is_empty() {
        state.db.set_user_email(user.id, &email)?;
        user.email = email;
    }
    if servers.is_some() {
        state.db.set_user_servers(user.id, &servers)?;
        user.servers = servers;
    }
    if labels.is_some() {
        state.db.set_user_labels(user.id, &labels)?;
        user.labels = labels;
    }
    state.db.audit(
        &admin.username,
        "user_created",
        &format!(
            "{} [{}] role={} servers={} labels={}",
            user.username,
            permissions.to_db_string(),
            if role.is_empty() { "custom" } else { &role },
            servers_text(&user.servers),
            servers_text(&user.labels)
        ),
    );
    Ok(Json(user))
}

/// Every field is optional: only the ones present are changed.
#[derive(Deserialize)]
pub struct UpdateUser {
    permissions: Option<Vec<String>>,
    active: Option<bool>,
    /// New password (reset). Leave out to keep the current one.
    password: Option<String>,
    /// Role key ("" = custom). Leave out to keep the current one.
    role: Option<String>,
    /// Email address ("" = none). Leave out to keep it.
    email: Option<String>,
    /// Forget the account's two-step sign-in (a lost phone): it signs in with the password alone,
    /// or sets it up again at the next sign-in when it is required.
    #[serde(default)]
    reset_two_factor: bool,
    /// The Orthanc servers it may use: `null` = all. Leave out to keep them.
    #[serde(default, deserialize_with = "present")]
    servers: Option<Option<Vec<String>>>,
    /// The labels of the studies it may see: `null` = every study. Leave out to keep them.
    #[serde(default, deserialize_with = "present")]
    labels: Option<Option<Vec<String>>>,
}

pub async fn update_user(
    State(state): State<AppState>,
    AuthUser(admin): AuthUser,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<UpdateUser>,
) -> AppResult<Json<User>> {
    admin.require(Permission::Admin)?;
    // Serialised: the "is another administrator left?" check and the change must be one step.
    let _one_at_a_time = state.admin_lock.lock().await;
    let target = state.db.get_user(id)?.ok_or(AppError::NotFound)?;

    let new_permissions = req.permissions.as_deref().map(PermissionSet::parse_list).transpose()?;
    let role = req.role.as_deref().map(|r| validate_role(&state, r)).transpose()?;
    let password = req.password.filter(|p| !p.is_empty());
    if let Some(p) = &password {
        auth::validate_password(p)?;
    }

    // Lock-out protection.
    let final_permissions = new_permissions.as_ref().unwrap_or(&target.permissions);
    let final_active = req.active.unwrap_or(target.active);
    let keeps_admin_rights = final_active && final_permissions.contains(Permission::Admin);
    let is_active_admin = target.active && target.permissions.contains(Permission::Admin);
    if is_active_admin && !keeps_admin_rights {
        if target.id == admin.id {
            return Err(AppError::Conflict(
                "You cannot disable or remove the administrator rights of your own account".into(),
            ));
        }
        if state.db.count_active_admins()? <= 1 {
            return Err(AppError::Conflict("At least one active administrator is required".into()));
        }
    }

    let email = req.email.as_deref().map(mailer::single_address).transpose().map_err(AppError::BadRequest)?;
    let servers = req.servers.map(|s| validate_servers(&state, s)).transpose()?;
    let labels = req.labels.map(validate_labels).transpose()?;

    let hash = match password {
        Some(p) => Some(auth::hash_password(p).await?),
        None => None,
    };
    state.db.update_user(id, new_permissions.as_ref(), req.active, hash.as_deref(), role.as_deref())?;
    if let Some(email) = &email {
        state.db.set_user_email(id, email)?;
    }
    if let Some(servers) = &servers {
        state.db.set_user_servers(id, servers)?;
    }
    if let Some(labels) = &labels {
        state.db.set_user_labels(id, labels)?;
        crate::access::forget_user(id); // what this account may see changed: checked again
    }
    if req.reset_two_factor && (target.two_factor || target.totp_pending.is_some()) {
        state.db.disable_totp(id)?;
        state.login_tickets.revoke_user(id);
        state.db.audit(&admin.username, "two_factor_reset", &target.username);
    }

    // A new password (or a disabled account) ends every session and Weasis link of that user.
    // An administrator changing their OWN password keeps only the session they are using now:
    // if the old password had leaked, whoever used it is signed out too.
    if hash.is_some() || req.active == Some(false) {
        if target.id == admin.id {
            let current = auth::read_cookie(&headers, auth::SESSION_COOKIE).unwrap_or_default();
            state.sessions.revoke_user_except(id, &current);
        } else {
            state.sessions.revoke_user(id);
        }
        state.weasis_tokens.revoke_user(id);
        // A sign-in waiting for its second step was given for the old password (or the account).
        state.login_tickets.revoke_user(id);
    }

    let updated = state.db.get_user(id)?.ok_or(AppError::NotFound)?;
    state.db.audit(
        &admin.username,
        "user_updated",
        &format!(
            "{} [{}] role={} servers={} labels={} active={}{}",
            updated.username,
            updated.permissions.to_db_string(),
            if updated.role.is_empty() { "custom" } else { &updated.role },
            servers_text(&updated.servers),
            servers_text(&updated.labels),
            updated.active,
            if hash.is_some() { " password reset" } else { "" }
        ),
    );
    Ok(Json(updated))
}

pub async fn delete_user(
    State(state): State<AppState>,
    AuthUser(admin): AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    let _one_at_a_time = state.admin_lock.lock().await;
    let target = state.db.get_user(id)?.ok_or(AppError::NotFound)?;
    if target.id == admin.id {
        return Err(AppError::Conflict("You cannot delete your own account".into()));
    }
    if target.active && target.permissions.contains(Permission::Admin) && state.db.count_active_admins()? <= 1 {
        return Err(AppError::Conflict("At least one active administrator is required".into()));
    }

    state.db.delete_user(id)?;
    state.sessions.revoke_user(id);
    state.weasis_tokens.revoke_user(id);
    state.login_tickets.revoke_user(id);
    state.db.audit(&admin.username, "user_deleted", &target.username);
    Ok(Json(json!({ "ok": true })))
}

/// The filters of the Audit log page (all optional): `user`, `action`, `patient` (PatientID),
/// `study` (StudyInstanceUID), `q` (text in the details), `from` / `to` (dates `YYYY-MM-DD`, both
/// days included), `before` (paging: the id of the last entry shown) and `limit`.
#[derive(Deserialize)]
pub struct AuditParams {
    limit: Option<i64>,
    user: Option<String>,
    action: Option<String>,
    patient: Option<String>,
    study: Option<String>,
    q: Option<String>,
    from: Option<String>,
    to: Option<String>,
    before: Option<i64>,
}

impl AuditParams {
    fn filter(&self) -> AppResult<AuditFilter> {
        let day = |value: &Option<String>| -> AppResult<Option<i64>> {
            let Some(v) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) else { return Ok(None) };
            let digits = crate::util::dicom_date(v)?; // YYYYMMDD, checked
            let (y, m, d) = (digits[..4].parse::<i64>(), digits[4..6].parse::<u32>(), digits[6..].parse::<i64>());
            let (Ok(y), Ok(m), Ok(d)) = (y, m, d) else {
                return Err(AppError::BadRequest(format!("Invalid date '{v}'")));
            };
            if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
                return Err(AppError::BadRequest(format!("Invalid date '{v}'")));
            }
            Ok(Some((crate::util::days_from_civil(y, m) + d - 1) * 86_400))
        };
        let text = |v: &Option<String>| {
            v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(|v| v.chars().take(200).collect())
        };
        Ok(AuditFilter {
            user: text(&self.user),
            action: text(&self.action),
            patient: text(&self.patient),
            study: text(&self.study),
            text: text(&self.q),
            from: day(&self.from)?,
            // The day given is included: up to the start of the next one.
            to: day(&self.to)?.map(|t| t + 86_400),
            before: self.before,
        })
    }
}

pub async fn audit_log(
    State(state): State<AppState>,
    AuthUser(admin): AuthUser,
    Query(params): Query<AuditParams>,
) -> AppResult<Json<Value>> {
    admin.require(Permission::Admin)?;
    let limit = params.limit.unwrap_or(200).clamp(1, 1000);
    let filter = params.filter()?;
    let entries = state.db.search_audit(&filter, limit)?;
    // The next page starts after the last entry shown (none when this page is not full).
    let next_before = (entries.len() as i64 == limit).then(|| entries.last().map(|e| e.id)).flatten();
    Ok(Json(json!({ "entries": entries, "next_before": next_before, "actions": state.db.audit_actions()? })))
}

/// `GET /api/admin/audit/export?...`: the entries matching the same filters, as a CSV file (for a
/// spreadsheet, or a request to see the access log of a patient). Read and sent in batches: the
/// whole log is never held in memory, and the database is free between batches.
pub async fn audit_export(
    State(state): State<AppState>,
    AuthUser(admin): AuthUser,
    Query(params): Query<AuditParams>,
) -> AppResult<axum::response::Response> {
    admin.require(Permission::Admin)?;
    let mut filter = params.filter()?;
    state.db.audit(&admin.username, "audit_exported", &describe_filter(&filter));
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(4);
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        let mut chunk = String::from("id,time (UTC),user,action,patient ID,study UID,details\r\n");
        loop {
            let entries = match db.search_audit(&filter, 1000) {
                Ok(entries) => entries,
                Err(e) => {
                    let _ = tx.blocking_send(Err(std::io::Error::other(e.to_string())));
                    return;
                }
            };
            for e in &entries {
                let cells = [
                    e.id.to_string(),
                    utc_time(e.ts),
                    e.username.clone(),
                    e.action.clone(),
                    e.patient.clone().unwrap_or_default(),
                    e.study.clone().unwrap_or_default(),
                    e.detail.clone(),
                ];
                chunk.push_str(&cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
                chunk.push_str("\r\n");
            }
            if tx.blocking_send(Ok(axum::body::Bytes::from(std::mem::take(&mut chunk)))).is_err() {
                return; // the download was cancelled
            }
            match entries.last() {
                Some(last) if entries.len() == 1000 => filter.before = Some(last.id),
                _ => return,
            }
        }
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
    let name = format!("audit-log-{}.csv", utc_time(crate::util::now_unix()).replace([' ', ':'], "-"));
    axum::response::Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))
        .header(axum::http::header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from_stream(stream))
        .map_err(|e| AppError::Internal(e.to_string()))
}

/// The filters of an export, for its own line in the audit log.
fn describe_filter(f: &AuditFilter) -> String {
    let mut parts = Vec::new();
    for (name, value) in
        [("user", &f.user), ("action", &f.action), ("patient", &f.patient), ("study", &f.study), ("text", &f.text)]
    {
        if let Some(v) = value {
            parts.push(format!("{name}={v}"));
        }
    }
    for (name, value) in [("from", f.from), ("to", f.to)] {
        if let Some(v) = value {
            parts.push(format!("{name}={}", utc_time(v)));
        }
    }
    if parts.is_empty() {
        "everything".into()
    } else {
        parts.join(" ")
    }
}

/// `2026-12-04 10:30:00` (UTC).
pub(crate) fn utc_time(ts: i64) -> String {
    let (y, m, d) = crate::util::civil_from_days(ts.div_euclid(86_400));
    let s = ts.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// One CSV cell: quoted when needed. A cell a spreadsheet would read as a formula (`=`, `+`, `-`,
/// `@`...) gets a leading `'`: patient names and descriptions come from DICOM files anyone can write.
pub(crate) fn csv_cell(value: &str) -> String {
    let value =
        if value.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{value}") } else { value.to_string() };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cells_are_quoted_and_never_formulas() {
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell("DOE, JOHN"), "\"DOE, JOHN\"");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_cell("-1"), "'-1");
        assert_eq!(utc_time(0), "1970-01-01 00:00:00");
    }
}

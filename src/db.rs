//! # db.rs
//!
//! Persistent storage (SQLite, a single file) for:
//!   * **users**: name, password hash, permissions, active flag;
//!   * **audit_log**: who did what and when (login, upload, download, user changes...);
//!   * **transfers**: studies sent to remote DICOM nodes, with the Orthanc job id;
//!   * **settings**: the configuration saved from the web interface (one JSON document);
//!   * **branding**: the logo and website icon uploaded from the Settings screen;
//!   * **shares**: invitation links that give one outside person access to one study;
//!   * **upload_links**: links that let one outside person SEND studies in;
//!   * **recent_views**: each person's recently viewed studies.
//!
//! Users also carry their email address and their two-step sign-in (secret, recovery code hashes).
//!
//! The connection is wrapped in a `std::sync::Mutex`. Queries here are tiny
//! (a handful of users), so they finish in microseconds and it is fine to run
//! them directly inside async handlers. The lock is NEVER held across an
//! `.await`, which would risk a deadlock.

use crate::error::AppError;
use crate::permissions::{Permission, PermissionSet};
use crate::util::now_unix;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// One portal account.
#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    /// Argon2 hash. `skip` guarantees it is never serialised into any API answer.
    #[serde(skip)]
    pub password_hash: String,
    pub permissions: PermissionSet,
    /// Key of the role chosen for this account in the user form ("" = custom permissions).
    /// Roles are shortcuts: the permissions above are what counts for access; the role
    /// decides which view (normal or simplified) the user gets (Settings > Appearance).
    pub role: String,
    /// Disabled accounts cannot log in and their sessions stop working immediately.
    pub active: bool,
    pub created_at: i64,
    pub last_login: Option<i64>,
    /// Where the portal writes to this person (share link notifications). Empty = nowhere.
    pub email: String,
    /// Two-step sign-in is set up for this account (an authenticator app).
    pub two_factor: bool,
    /// One-time recovery codes not used yet (for a lost phone).
    pub recovery_codes_left: usize,
    /// The secret of the authenticator app (base32). Never sent to the browser.
    #[serde(skip)]
    pub totp_secret: Option<String>,
    /// A secret being set up (shown once as a QR code, confirmed with a first code).
    #[serde(skip)]
    pub totp_pending: Option<String>,
    /// The Orthanc servers this account may use, by key: `None` = all of them. Administrators
    /// always reach every server (they could give themselves access anyway).
    pub servers: Option<Vec<String>>,
    /// The studies this account may see: `None` = all of them; otherwise only those carrying at
    /// least one of these labels (see `access.rs`). Administrators always see every study.
    pub labels: Option<Vec<String>>,
}

impl User {
    /// Server-side permission gate used at the top of every protected handler.
    pub fn require(&self, permission: Permission) -> Result<(), AppError> {
        if self.permissions.contains(permission) {
            Ok(())
        } else {
            Err(AppError::Forbidden(permission.as_str()))
        }
    }

    /// The permission, or administrator (who may do everything the optional features offer).
    pub fn require_or_admin(&self, permission: Permission) -> Result<(), AppError> {
        if self.permissions.contains(Permission::Admin) {
            Ok(())
        } else {
            self.require(permission)
        }
    }

    /// Does the user have the permission, or are they an administrator?
    pub fn may(&self, permission: Permission) -> bool {
        self.permissions.contains(permission) || self.permissions.contains(Permission::Admin)
    }

    /// May this account use the Orthanc server `key`? Checked by `servers::OrthancPool` on
    /// every request: the studies of the other servers do not exist for this person.
    pub fn may_use_server(&self, key: &str) -> bool {
        self.permissions.contains(Permission::Admin)
            || self.servers.as_ref().is_none_or(|servers| servers.iter().any(|s| s == key))
    }
}

/// An invitation: a password-protected link that lets ONE outside person look at ONE study
/// (and download it a limited number of times) until it expires. See `routes/guest.rs`.
#[derive(Debug, Clone, Serialize)]
pub struct Share {
    pub id: i64,
    /// Random, unguessable part of the link (`/s/<token>`).
    pub token: String,
    /// Argon2 hash of the generated password: what the guest's password is checked against.
    #[serde(skip)]
    pub password_hash: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub created_by: String,
    /// Orthanc id of the study (used to read and download it).
    pub study_id: String,
    /// DICOM StudyInstanceUID (what the viewer asks for; the only study a guest may reach).
    pub study_uid: String,
    /// Readable description kept for the Shares list: patient / date / description.
    pub label: String,
    /// Optional free text of the person who created it ("Dr. Smith, second opinion").
    pub note: String,
    pub max_downloads: i64,
    pub downloads_used: i64,
    pub revoked_at: Option<i64>,
    /// How many times the password was entered correctly, and the last time.
    pub access_count: i64,
    pub last_access_at: Option<i64>,
    /// A copy of the password is kept, so the Shares list can show it again (see
    /// [`Db::share_password`]). The copy itself is never read with the other fields.
    #[serde(skip)]
    pub has_password: bool,
    /// The other studies of a link that shares several (the first one is `study_id` / `study_uid`).
    pub extra_studies: Vec<SharedStudy>,
    /// Address told when the guest opens the link or downloads (the creator's, if they asked).
    #[serde(skip)]
    pub notify_email: Option<String>,
    /// The link shares anonymized copies made for it (Orthanc ids), deleted when the link ends.
    pub owned_copies: Vec<String>,
    /// Those copies were deleted: the link cannot be used or extended any more.
    pub copies_deleted: bool,
}

/// One more study of an invitation link.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct SharedStudy {
    pub id: String,
    pub uid: String,
}

impl Share {
    /// Every study of the link, the first one first.
    pub fn studies(&self) -> Vec<SharedStudy> {
        let mut all = vec![SharedStudy { id: self.study_id.clone(), uid: self.study_uid.clone() }];
        all.extend(self.extra_studies.iter().cloned());
        all
    }

    /// The StudyInstanceUIDs a guest of this link may read.
    pub fn study_uids(&self) -> Vec<String> {
        self.studies().into_iter().map(|s| s.uid).collect()
    }

    /// Can the link still be used at time `now`? (Viewing does not depend on downloads left.)
    pub fn is_active(&self, now: i64) -> bool {
        self.revoked_at.is_none() && now < self.expires_at
    }

    pub fn downloads_left(&self) -> i64 {
        (self.max_downloads - self.downloads_used).max(0)
    }
}

/// What is needed to create a [`Share`].
pub struct NewShare<'a> {
    pub token: &'a str,
    pub password_hash: &'a str,
    pub expires_at: i64,
    pub created_by: &'a str,
    pub study_id: &'a str,
    pub study_uid: &'a str,
    pub label: &'a str,
    pub note: &'a str,
    pub max_downloads: i64,
    /// The other studies (JSON list of [`SharedStudy`], empty for one study).
    pub extra_studies: &'a [SharedStudy],
    /// The password itself, kept so it can be shown again (`None` = Settings > Share links says not to).
    pub password_copy: Option<&'a str>,
    /// Tell this address when the guest opens the link or downloads.
    pub notify_email: Option<&'a str>,
    /// Anonymized copies made for this link (deleted when it ends).
    pub owned_copies: &'a [String],
}

/// How long the kept password of an expired link is kept: it can be extended meanwhile and keep it.
pub const EXPIRED_PASSWORD_GRACE: i64 = 30 * 86_400;

const SHARE_COLUMNS: &str =
    "id, token, password_hash, created_at, expires_at, created_by, study_id, study_uid, label, \
                             note, max_downloads, downloads_used, revoked_at, access_count, last_access_at, \
                             password_copy IS NOT NULL, extra_studies, notify_email, owned_copies, copies_deleted";

/// A JSON list stored in a text column (`NULL` = empty).
fn json_list<T: serde::de::DeserializeOwned>(text: Option<String>) -> Vec<T> {
    text.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

/// The opposite of [`json_list`]: `None` for an empty list.
fn list_json<T: Serialize>(list: &[T]) -> Option<String> {
    if list.is_empty() {
        None
    } else {
        serde_json::to_string(list).ok()
    }
}

/// A link that lets ONE outside person SEND studies in (a CD of earlier imaging, a referral...),
/// with a generated password, until it expires or its size limit is reached. The person sees
/// nothing of the archive. See `routes/inbound.rs`.
#[derive(Debug, Clone, Serialize)]
pub struct UploadLink {
    pub id: i64,
    pub token: String,
    #[serde(skip)]
    pub password_hash: String,
    #[serde(skip)]
    pub has_password: bool,
    pub created_at: i64,
    pub expires_at: i64,
    pub created_by: String,
    /// For the staff ("Mrs Doe's previous MRI").
    pub note: String,
    /// Orthanc label put on every study received (empty = none).
    pub label: String,
    pub max_bytes: i64,
    pub bytes_received: i64,
    pub files_received: i64,
    /// Files Orthanc did not accept (not DICOM: a viewer program on a CD, a text file...).
    pub files_rejected: i64,
    /// Orthanc ids of the studies received.
    pub studies: Vec<String>,
    pub revoked_at: Option<i64>,
    pub access_count: i64,
    pub last_upload_at: Option<i64>,
    #[serde(skip)]
    pub notify_email: Option<String>,
    /// The key of the Orthanc server the studies sent through it go to.
    pub server: String,
}

impl UploadLink {
    pub fn is_active(&self, now: i64) -> bool {
        self.revoked_at.is_none() && now < self.expires_at
    }
}

/// What is needed to create an [`UploadLink`].
pub struct NewUploadLink<'a> {
    pub token: &'a str,
    pub password_hash: &'a str,
    pub password_copy: Option<&'a str>,
    pub expires_at: i64,
    pub created_by: &'a str,
    pub note: &'a str,
    pub label: &'a str,
    pub max_bytes: i64,
    pub notify_email: Option<&'a str>,
    pub server: &'a str,
}

const UPLOAD_LINK_COLUMNS: &str = "id, token, password_hash, password_copy IS NOT NULL, created_at, expires_at, \
     created_by, note, label, max_bytes, bytes_received, files_received, files_rejected, studies, revoked_at, \
     access_count, last_upload_at, notify_email, server";

fn row_to_upload_link(row: &Row) -> rusqlite::Result<UploadLink> {
    Ok(UploadLink {
        id: row.get(0)?,
        token: row.get(1)?,
        password_hash: row.get(2)?,
        has_password: row.get(3)?,
        created_at: row.get(4)?,
        expires_at: row.get(5)?,
        created_by: row.get(6)?,
        note: row.get(7)?,
        label: row.get(8)?,
        max_bytes: row.get(9)?,
        bytes_received: row.get(10)?,
        files_received: row.get(11)?,
        files_rejected: row.get(12)?,
        studies: json_list(row.get(13)?),
        revoked_at: row.get(14)?,
        access_count: row.get(15)?,
        last_upload_at: row.get(16)?,
        notify_email: row.get(17)?,
        server: row.get(18)?,
    })
}

/// At most this many studies are remembered per upload link (more still arrive, only the list stops).
pub const MAX_UPLOAD_LINK_STUDIES: usize = 500;

/// How many studies each person's "recently viewed" list remembers.
pub const RECENT_VIEWS_KEPT: i64 = 30;

fn row_to_share(row: &Row) -> rusqlite::Result<Share> {
    Ok(Share {
        id: row.get(0)?,
        token: row.get(1)?,
        password_hash: row.get(2)?,
        created_at: row.get(3)?,
        expires_at: row.get(4)?,
        created_by: row.get(5)?,
        study_id: row.get(6)?,
        study_uid: row.get(7)?,
        label: row.get(8)?,
        note: row.get(9)?,
        max_downloads: row.get(10)?,
        downloads_used: row.get(11)?,
        revoked_at: row.get(12)?,
        access_count: row.get(13)?,
        has_password: row.get(15)?,
        last_access_at: row.get(14)?,
        extra_studies: json_list(row.get(16)?),
        notify_email: row.get(17)?,
        owned_copies: json_list(row.get(18)?),
        copies_deleted: row.get::<_, i64>(19)? != 0,
    })
}

/// One line of the audit trail.
#[derive(Debug, Serialize)]
pub struct AuditEntry {
    pub id: i64,
    pub ts: i64,
    pub username: String,
    pub action: String,
    pub detail: String,
    /// The PatientID of the patient whose images were concerned (views, downloads...), if any.
    pub patient: Option<String>,
    /// The StudyInstanceUID of the study concerned, if any.
    pub study: Option<String>,
}

/// What the audit log is searched for (every field optional; all given ones must match).
#[derive(Debug, Default)]
pub struct AuditFilter {
    /// Exact user name (case ignored).
    pub user: Option<String>,
    pub action: Option<String>,
    /// Exact PatientID.
    pub patient: Option<String>,
    /// Exact StudyInstanceUID.
    pub study: Option<String>,
    /// Text contained in the details (case ignored).
    pub text: Option<String>,
    /// Time range, unix seconds (`from` included, `to` excluded).
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Entries older than this one (paging: the `id` of the last entry of the previous page).
    pub before: Option<i64>,
}

impl AuditFilter {
    /// The WHERE clause and its parameters. Only the filters given go in the SQL, so SQLite can
    /// use the index of the one that narrows most (patient, study, user, action).
    fn sql(&self) -> (String, Vec<rusqlite::types::Value>) {
        use rusqlite::types::Value as V;
        let mut clauses: Vec<&str> = Vec::new();
        let mut values: Vec<V> = Vec::new();
        let mut text = |clause: &'static str, value: &Option<String>| {
            if let Some(v) = value.as_ref().filter(|v| !v.is_empty()) {
                clauses.push(clause);
                values.push(V::Text(v.clone()));
            }
        };
        text("username = ? COLLATE NOCASE", &self.user);
        text("action = ?", &self.action);
        text("patient = ?", &self.patient);
        text("study = ?", &self.study);
        if let Some(t) = self.text.as_ref().filter(|t| !t.is_empty()) {
            clauses.push("detail LIKE ? ESCAPE '\\'");
            let escaped = t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            values.push(V::Text(format!("%{escaped}%")));
        }
        for (clause, value) in [("ts >= ?", self.from), ("ts < ?", self.to), ("id < ?", self.before)] {
            if let Some(v) = value {
                clauses.push(clause);
                values.push(V::Integer(v));
            }
        }
        let sql = if clauses.is_empty() { String::new() } else { format!("WHERE {}", clauses.join(" AND ")) };
        (sql, values)
    }
}

/// A "send study to a remote DICOM node" request started from the portal.
/// The live state (pending / running / success / failure) is read from the
/// Orthanc job when the Transfers tab is displayed.
#[derive(Debug, Clone, Serialize)]
pub struct Transfer {
    pub id: i64,
    pub ts: i64,
    pub username: String,
    /// Orthanc id of the study that was sent.
    pub study_id: String,
    /// Human readable description (patient / date / description).
    pub label: String,
    /// Alias of the destination in Orthanc's `DicomModalities`.
    pub target: String,
    /// Orthanc job id, used to follow the progress.
    pub job_id: String,
    /// Final outcome (`Success` / `Failure` / `Unknown`) once it has been seen. From then
    /// on Orthanc is no longer asked about this transfer (see `routes/send.rs`).
    #[serde(skip)]
    pub final_state: Option<String>,
    #[serde(skip)]
    pub final_error: Option<String>,
    /// What a finished transfer did, as JSON `{ "instances", "failed", "runtime" }` (kept so the
    /// Transfers tab can still say "120 images in 2 min" once Orthanc has forgotten the job).
    #[serde(skip)]
    pub final_info: Option<String>,
    /// `send` (to `target`) or `retrieve` (from `target`; `study_id` is then the StudyInstanceUID).
    pub direction: String,
}

/// What a role edited in Settings gives one of its users:
/// `(user id, role, permissions, servers, labels)`.
pub type RoleChange<'a> = (i64, &'a str, &'a PermissionSet, &'a Option<Vec<String>>, &'a Option<Vec<String>>);

/// The columns of a [`BinEntry`], in its order.
const BIN_COLUMNS: &str = "id, server, level, orthanc_id, study_uid, patient_id, patient_name, study_date, description, \
                           labels, file, size, deleted_by, deleted_at, reason";

/// A study or series in the recycle bin.
#[derive(Debug, Clone, Serialize)]
pub struct BinEntry {
    pub id: i64,
    pub server: String,
    /// "study" or "series".
    pub level: String,
    pub orthanc_id: String,
    pub study_uid: String,
    pub patient_id: String,
    pub patient_name: String,
    pub study_date: String,
    pub description: String,
    pub labels: Vec<String>,
    /// The ZIP file's name in the bin folder.
    #[serde(skip)]
    pub file: String,
    pub size: i64,
    pub deleted_by: String,
    pub deleted_at: i64,
    /// "deleted" (by a person) or "retention" (an expired study).
    pub reason: String,
}

/// A note on a study (see the `study_notes` table).
#[derive(Debug, Clone, Serialize)]
pub struct StudyNote {
    pub id: i64,
    pub author: String,
    pub text: String,
    pub ts: i64,
    /// The note this one changed (an earlier version).
    pub replaces: Option<i64>,
    /// A later version exists.
    pub replaced: bool,
    pub deleted_by: Option<String>,
    pub deleted_at: Option<i64>,
}

/// One stored branding image: `(kind, content type, bytes, updated_at)`.
pub type BrandingRow = (String, String, Vec<u8>, i64);

/// Cleans a text before it is written to the audit log: no control characters, bounded size.
fn clean_for_audit(text: &str, max_chars: usize) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(max_chars).collect()
}

/// Cheap-to-clone handle to the database.
#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    /// The file, for backups (made through a second connection, see [`Db::backup_into`]).
    path: Arc<String>,
}

/// Columns read for a user, always in this order (see [`row_to_user`]).
/// The recovery codes are only counted, by SQLite (a list that cannot be read counts 0): the user
/// is read on every request, every image of a viewer included. The SQL is built at compile time.
macro_rules! user_columns {
    () => {
        "id, username, password_hash, permissions, active, created_at, last_login, role, email, totp_enabled, \
         totp_secret, totp_pending, \
         CASE WHEN json_valid(recovery_codes) THEN json_array_length(recovery_codes) ELSE 0 END, servers, labels"
    };
}

/// Converts one SQL row into a [`User`].
fn row_to_user(row: &Row) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        password_hash: row.get(2)?,
        permissions: PermissionSet::from_db_string(&row.get::<_, String>(3)?),
        active: row.get::<_, i64>(4)? != 0,
        created_at: row.get(5)?,
        last_login: row.get(6)?,
        role: row.get(7)?,
        email: row.get(8)?,
        two_factor: row.get::<_, i64>(9)? != 0,
        totp_secret: row.get(10)?,
        totp_pending: row.get(11)?,
        recovery_codes_left: row.get::<_, Option<i64>>(12)?.unwrap_or(0).max(0) as usize,
        servers: server_list(row.get(13)?),
        labels: server_list(row.get(14)?),
    })
}

/// The stored list of servers of an account: NULL = every server, otherwise a JSON list. A list
/// that cannot be read gives NO server rather than all of them.
fn server_list(stored: Option<String>) -> Option<Vec<String>> {
    stored.map(|s| serde_json::from_str(&s).unwrap_or_default())
}

/// How [`server_list`] reads it back.
fn stored_server_list(servers: &Option<Vec<String>>) -> Option<String> {
    servers.as_ref().map(|list| serde_json::to_string(list).unwrap_or_else(|_| "[]".into()))
}

/// Adds the columns a table lacks (databases created by older versions). `columns` = (name, type).
fn add_missing_columns(conn: &Connection, table: &str, columns: &[(&str, &str)]) -> rusqlite::Result<()> {
    for (name, kind) in columns {
        let exists = conn
            .prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"))?
            .exists(params![name])?;
        if !exists {
            conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind}"), [])?;
        }
    }
    Ok(())
}

/// Makes a file readable and writable by its owner only (Unix; no-op elsewhere).
fn restrict_file_permissions(path: &str) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::path::Path::new(path).exists() {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

impl Db {
    /// Opens (or creates) the database file and makes sure the tables exist.
    pub fn open(path: &str) -> Result<Self, AppError> {
        let conn = Connection::open(path)?;
        restrict_file_permissions(path);
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;      -- better behaviour with concurrent readers
             PRAGMA synchronous = NORMAL;
             -- After a big write (a clean-up of the audit log) the journal file shrinks back.
             PRAGMA journal_size_limit = 67108864;

             CREATE TABLE IF NOT EXISTS users (
                 id            INTEGER PRIMARY KEY AUTOINCREMENT,
                 username      TEXT    NOT NULL UNIQUE COLLATE NOCASE, -- case-insensitive login
                 password_hash TEXT    NOT NULL,
                 permissions   TEXT    NOT NULL,                       -- e.g. 'read,visualize'
                 active        INTEGER NOT NULL DEFAULT 1,
                 created_at    INTEGER NOT NULL,                       -- unix seconds
                 last_login    INTEGER,
                 role          TEXT    NOT NULL DEFAULT ''                -- role key chosen in the user form
             );

             CREATE TABLE IF NOT EXISTS audit_log (
                 id       INTEGER PRIMARY KEY AUTOINCREMENT,
                 ts       INTEGER NOT NULL,
                 username TEXT    NOT NULL,
                 action   TEXT    NOT NULL,
                 detail   TEXT    NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_audit_ts ON audit_log (ts);
             -- Statistics: entries of one action over a period (Configuration > Statistics).
             CREATE INDEX IF NOT EXISTS idx_audit_action_ts ON audit_log (action, ts);

             CREATE TABLE IF NOT EXISTS transfers (
                 id       INTEGER PRIMARY KEY AUTOINCREMENT,
                 ts       INTEGER NOT NULL,
                 username TEXT    NOT NULL,
                 study_id TEXT    NOT NULL,
                 label    TEXT    NOT NULL,
                 target   TEXT    NOT NULL,
                 job_id   TEXT    NOT NULL,
                 final_state TEXT,                                      -- set once the job has ended
                 final_error TEXT,
                 final_info  TEXT                                       -- JSON: images, failed, run time
             );

             -- Invitation links for people outside (see routes/guest.rs).
             CREATE TABLE IF NOT EXISTS shares (
                 id             INTEGER PRIMARY KEY AUTOINCREMENT,
                 token          TEXT    NOT NULL UNIQUE,
                 password_hash  TEXT    NOT NULL,
                 created_at     INTEGER NOT NULL,
                 expires_at     INTEGER NOT NULL,
                 created_by     TEXT    NOT NULL,
                 study_id       TEXT    NOT NULL,
                 study_uid      TEXT    NOT NULL,
                 label          TEXT    NOT NULL,
                 note           TEXT    NOT NULL DEFAULT '',
                 max_downloads  INTEGER NOT NULL,
                 downloads_used INTEGER NOT NULL DEFAULT 0,
                 revoked_at     INTEGER,
                 access_count   INTEGER NOT NULL DEFAULT 0,
                 last_access_at INTEGER,
                 password_copy  TEXT                                    -- kept to show it again; erased when the link ends
             );

             -- Logo and website icon uploaded from the Settings screen (kind = 'logo' | 'favicon').
             CREATE TABLE IF NOT EXISTS branding (
                 kind         TEXT PRIMARY KEY,
                 content_type TEXT    NOT NULL,
                 data         BLOB    NOT NULL,
                 updated_at   INTEGER NOT NULL
             );

             -- Configuration saved from the Settings screen: a single row, key 'main'.
             -- Descriptions of the DICOM nodes (Settings > DICOM nodes), shown to the staff:
             -- Orthanc itself only knows the short alias, the AE title and the address.
             CREATE TABLE IF NOT EXISTS node_descriptions (
                 alias       TEXT PRIMARY KEY,
                 description TEXT NOT NULL
             );

             CREATE TABLE IF NOT EXISTS settings (
                 key   TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );

             -- Upload links: people outside SEND studies in (see routes/inbound.rs).
             CREATE TABLE IF NOT EXISTS upload_links (
                 id               INTEGER PRIMARY KEY AUTOINCREMENT,
                 token            TEXT    NOT NULL UNIQUE,
                 password_hash    TEXT    NOT NULL,
                 password_copy    TEXT,
                 created_at       INTEGER NOT NULL,
                 expires_at       INTEGER NOT NULL,
                 created_by       TEXT    NOT NULL,
                 note             TEXT    NOT NULL DEFAULT '',
                 label            TEXT    NOT NULL DEFAULT '',
                 max_bytes        INTEGER NOT NULL,
                 bytes_received   INTEGER NOT NULL DEFAULT 0,
                 files_received   INTEGER NOT NULL DEFAULT 0,
                 files_rejected   INTEGER NOT NULL DEFAULT 0,
                 studies          TEXT,                                  -- JSON list of Orthanc study ids
                 revoked_at       INTEGER,
                 access_count     INTEGER NOT NULL DEFAULT 0,
                 last_upload_at   INTEGER,
                 notify_email     TEXT,
                 last_notified_at INTEGER
             );

             -- The studies each person opened last (home page > Recently viewed). Personal.
             CREATE TABLE IF NOT EXISTS recent_views (
                 user_id   INTEGER NOT NULL,
                 study_id  TEXT    NOT NULL,
                 study_uid TEXT    NOT NULL,
                 ts        INTEGER NOT NULL,
                 PRIMARY KEY (user_id, study_id)
             );

             -- The emails the auto-forward rules sent: one per study and rule, even when the study
             -- gets more images later and becomes stable again.
             CREATE TABLE IF NOT EXISTS rule_notices (
                 rule     TEXT    NOT NULL,
                 study_id TEXT    NOT NULL,
                 ts       INTEGER NOT NULL,
                 PRIMARY KEY (rule, study_id)
             );
             CREATE INDEX IF NOT EXISTS rule_notices_ts ON rule_notices (ts);

             -- The recycle bin: deleted studies and series, kept as Orthanc's ZIP archive in the
             -- data folder (`recycle/`) until restored or past the number of days of the settings.
             CREATE TABLE IF NOT EXISTS recycle_bin (
                 id           INTEGER PRIMARY KEY AUTOINCREMENT,
                 server       TEXT    NOT NULL,
                 level        TEXT    NOT NULL,
                 orthanc_id   TEXT    NOT NULL,
                 study_uid    TEXT    NOT NULL DEFAULT '',
                 patient_id   TEXT    NOT NULL DEFAULT '',
                 patient_name TEXT    NOT NULL DEFAULT '',
                 study_date   TEXT    NOT NULL DEFAULT '',
                 description  TEXT    NOT NULL DEFAULT '',
                 labels       TEXT    NOT NULL DEFAULT '[]',
                 file         TEXT    NOT NULL,
                 size         INTEGER NOT NULL DEFAULT 0,
                 deleted_by   TEXT    NOT NULL,
                 deleted_at   INTEGER NOT NULL,
                 reason       TEXT    NOT NULL DEFAULT 'deleted'
             );
             CREATE INDEX IF NOT EXISTS recycle_bin_deleted_at ON recycle_bin (deleted_at);

             -- Notes of the staff on a study (by StudyInstanceUID: they follow the study from one
             -- server to another and back from the recycle bin). Never rewritten: a change is a new
             -- note that `replaces` the old one, which stays as history; a deleted note is marked.
             CREATE TABLE IF NOT EXISTS study_notes (
                 id         INTEGER PRIMARY KEY AUTOINCREMENT,
                 study_uid  TEXT    NOT NULL,
                 author     TEXT    NOT NULL,
                 text       TEXT    NOT NULL,
                 ts         INTEGER NOT NULL,
                 replaces   INTEGER,
                 replaced   INTEGER NOT NULL DEFAULT 0,
                 deleted_by TEXT,
                 deleted_at INTEGER
             );
             CREATE INDEX IF NOT EXISTS study_notes_uid ON study_notes (study_uid, id);",
        )?;
        add_missing_columns(
            &conn,
            "users",
            &[
                ("email", "TEXT NOT NULL DEFAULT ''"),
                ("totp_enabled", "INTEGER NOT NULL DEFAULT 0"),
                ("totp_secret", "TEXT"),
                ("totp_pending", "TEXT"),
                ("totp_last_step", "INTEGER"),
                ("recovery_codes", "TEXT"),
                // The Orthanc servers the account may use (NULL = all).
                ("servers", "TEXT"),
                // The labels of the studies the account may see (NULL = every study).
                ("labels", "TEXT"),
            ],
        )?;
        // The Orthanc server an upload link sends into (links made before several servers: the default).
        add_missing_columns(&conn, "upload_links", &[("server", "TEXT NOT NULL DEFAULT 'main'")])?;
        add_missing_columns(
            &conn,
            "shares",
            &[
                ("notify_email", "TEXT"),
                ("notified_open", "INTEGER NOT NULL DEFAULT 0"),
                ("owned_copies", "TEXT"),
                ("copies_deleted", "INTEGER NOT NULL DEFAULT 0"),
            ],
        )?;

        // Databases created by older versions have no `final_state` / `final_error` / `final_info` columns.
        for column in ["final_state", "final_error", "final_info", "direction"] {
            let exists = conn
                .prepare("SELECT 1 FROM pragma_table_info('transfers') WHERE name = ?1")?
                .exists(params![column])?;
            if !exists {
                conn.execute(&format!("ALTER TABLE transfers ADD COLUMN {column} TEXT"), [])?;
            }
        }

        // Databases created by older versions keep no copy of the share passwords.
        let has_copy =
            conn.prepare("SELECT 1 FROM pragma_table_info('shares') WHERE name = 'password_copy'")?.exists([])?;
        if !has_copy {
            conn.execute("ALTER TABLE shares ADD COLUMN password_copy TEXT", [])?;
        }
        // ...nor the other studies of a link that shares several.
        let has_extra =
            conn.prepare("SELECT 1 FROM pragma_table_info('shares') WHERE name = 'extra_studies'")?.exists([])?;
        if !has_extra {
            conn.execute("ALTER TABLE shares ADD COLUMN extra_studies TEXT", [])?;
        }

        // Databases created by older versions do not remember the role of each user.
        let has_role = conn.prepare("SELECT 1 FROM pragma_table_info('users') WHERE name = 'role'")?.exists([])?;
        if !has_role {
            conn.execute("ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT ''", [])?;
        }

        // Transfers: the housekeeping clean-up and the statistics read them by time, and the
        // Transfers tab of a person who is not an administrator (refreshed every few seconds while
        // a job runs) by user name. Without these, both read the whole table, which keeps
        // growing when the audit retention is 0 (keep everything, the default).
        // The audit log says whose images each access concerned (the patient's ID and the study's
        // UID), indexed: "who saw this patient's images" is one search. And by user name.
        add_missing_columns(&conn, "audit_log", &[("patient", "TEXT"), ("study", "TEXT")])?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_audit_patient ON audit_log (patient, id) WHERE patient IS NOT NULL;
             CREATE INDEX IF NOT EXISTS idx_audit_study ON audit_log (study, id) WHERE study IS NOT NULL;
             CREATE INDEX IF NOT EXISTS idx_audit_user ON audit_log (username COLLATE NOCASE, id);",
        )?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_transfers_ts ON transfers (ts);
             CREATE INDEX IF NOT EXISTS idx_transfers_user ON transfers (username COLLATE NOCASE, id);",
        )?;

        // Room for every statement of this file in the prepared-statement cache (see `lock`).
        conn.set_prepared_statement_cache_capacity(64);

        // The file holds password hashes and the Orthanc password: only its owner may read it.
        // (The -wal / -shm files SQLite creates next to it copy these permissions.)
        restrict_file_permissions(path);
        Ok(Self { conn: Arc::new(Mutex::new(conn)), path: Arc::new(path.to_string()) })
    }

    /// The database file and the space it takes (with its journal), for Settings > About.
    pub fn file_info(&self) -> (String, u64) {
        let size = |p: &str| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let path = self.path.as_str();
        (path.to_string(), size(path) + size(&format!("{path}-wal")))
    }

    /// The folder of the database file: where the portal may write (backups made for a download,
    /// patient CD exports being assembled). In Docker this is the `/data` volume.
    pub fn data_dir(&self) -> std::path::PathBuf {
        let path = std::path::Path::new(self.path.as_str());
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => std::path::PathBuf::from("."),
        }
    }

    /// Writes a consistent copy of the whole database to `dest` (`VACUUM INTO`), through a second
    /// connection so the portal keeps answering meanwhile. `dest` must not exist yet.
    pub fn backup_into(&self, dest: &std::path::Path) -> Result<(), AppError> {
        let conn = Connection::open(self.path.as_str())?;
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.execute("VACUUM INTO ?1", params![dest.to_string_lossy()])?;
        restrict_file_permissions(&dest.to_string_lossy());
        Ok(())
    }

    // ------------------------------------------------------- small stored values

    /// A value kept between restarts (the last change of Orthanc already looked at...).
    pub fn get_value(&self, key: &str) -> Result<Option<String>, AppError> {
        let conn = self.lock();
        let value = conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row(params![format!("value:{key}")], |r| r.get(0))
            .optional()?;
        Ok(value)
    }

    pub fn set_value(&self, key: &str, value: &str) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?
        .execute(params![format!("value:{key}"), value])?;
        Ok(())
    }

    /// Locks the connection. A poisoned mutex (a panic while locked) is recovered
    /// because SQLite itself stays consistent.
    ///
    /// Every query below goes through `prepare_cached`: the SQL is compiled once and the
    /// compiled statement is reused. That matters for the lookups done on EVERY request
    /// (the user behind a session, the invitation behind a guest cookie), which the viewers
    /// repeat hundreds of times while a study loads.
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ----------------------------------------------------------------- users

    pub fn count_users(&self) -> Result<i64, AppError> {
        let conn = self.lock();
        let value = conn.prepare_cached("SELECT COUNT(*) FROM users")?.query_row([], |r| r.get(0))?;
        Ok(value)
    }

    /// Inserts a new active user. Returns `Conflict` if the name is already taken.
    pub fn create_user(
        &self,
        username: &str,
        password_hash: &str,
        permissions: &PermissionSet,
        role: &str,
    ) -> Result<User, AppError> {
        let id = {
            let conn = self.lock();
            let result = conn
                .prepare_cached(
                    "INSERT INTO users (username, password_hash, permissions, active, created_at, role)
                 VALUES (?1, ?2, ?3, 1, ?4, ?5)",
                )?
                .execute(params![username, password_hash, permissions.to_db_string(), now_unix(), role]);
            match result {
                Ok(_) => conn.last_insert_rowid(),
                Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation => {
                    return Err(AppError::Conflict("That username is already taken".into()));
                }
                Err(e) => return Err(e.into()),
            }
        }; // lock released here, before get_user() locks again
        self.get_user(id)?.ok_or(AppError::NotFound)
    }

    pub fn get_user(&self, id: i64) -> Result<Option<User>, AppError> {
        let conn = self.lock();
        const SQL: &str = concat!("SELECT ", user_columns!(), " FROM users WHERE id = ?1");
        let value = conn.prepare_cached(SQL)?.query_row(params![id], row_to_user).optional()?;
        Ok(value)
    }

    pub fn get_user_by_name(&self, username: &str) -> Result<Option<User>, AppError> {
        let conn = self.lock();
        const SQL: &str = concat!("SELECT ", user_columns!(), " FROM users WHERE username = ?1");
        let value = conn.prepare_cached(SQL)?.query_row(params![username], row_to_user).optional()?;
        Ok(value)
    }

    pub fn list_users(&self) -> Result<Vec<User>, AppError> {
        let conn = self.lock();
        const SQL: &str = concat!("SELECT ", user_columns!(), " FROM users ORDER BY username");
        let mut stmt = conn.prepare_cached(SQL)?;
        let rows = stmt.query_map([], row_to_user)?;
        let users = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(users)
    }

    /// Applies only the fields that are `Some`, all inside one transaction.
    pub fn update_user(
        &self,
        id: i64,
        permissions: Option<&PermissionSet>,
        active: Option<bool>,
        password_hash: Option<&str>,
        role: Option<&str>,
    ) -> Result<(), AppError> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        if let Some(r) = role {
            tx.execute("UPDATE users SET role = ?1 WHERE id = ?2", params![r, id])?;
        }
        if let Some(p) = permissions {
            tx.execute("UPDATE users SET permissions = ?1 WHERE id = ?2", params![p.to_db_string(), id])?;
        }
        if let Some(a) = active {
            tx.execute("UPDATE users SET active = ?1 WHERE id = ?2", params![a as i64, id])?;
        }
        if let Some(h) = password_hash {
            tx.execute("UPDATE users SET password_hash = ?1 WHERE id = ?2", params![h, id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The Orthanc servers an account may use (`None` = all).
    pub fn set_user_servers(&self, id: i64, servers: &Option<Vec<String>>) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE users SET servers = ?1 WHERE id = ?2")?
            .execute(params![stored_server_list(servers), id])?;
        Ok(())
    }

    /// The labels of the studies an account may see (`None` = every study).
    pub fn set_user_labels(&self, id: i64, labels: &Option<Vec<String>>) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE users SET labels = ?1 WHERE id = ?2")?
            .execute(params![stored_server_list(labels), id])?;
        Ok(())
    }

    /// Gives several accounts new permissions, servers, labels and role (a role edited in
    /// Settings), all or none.
    pub fn set_users_role_permissions(&self, changes: &[RoleChange]) -> Result<(), AppError> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        for (id, role, permissions, servers, labels) in changes {
            tx.execute(
                "UPDATE users SET permissions = ?1, role = ?2, servers = ?3, labels = ?4 WHERE id = ?5",
                params![permissions.to_db_string(), role, stored_server_list(servers), stored_server_list(labels), id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes an account. What it created (share and upload links, transfers) is recorded by user
    /// name, so it is handed to `<name> (deleted #<id>)`: a later account given the same name must
    /// not become their owner (and see kept passwords, the studies received...). No user name can
    /// contain a space or `#`, so the tag never matches one. Links keep working for their guests;
    /// administrators still see and manage them.
    pub fn delete_user(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        let name: Option<String> =
            tx.query_row("SELECT username FROM users WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
        if let Some(name) = name {
            let tag = format!("{name} (deleted #{id})");
            tx.execute("UPDATE shares SET created_by = ?2 WHERE created_by = ?1 COLLATE NOCASE", params![name, tag])?;
            tx.execute(
                "UPDATE upload_links SET created_by = ?2 WHERE created_by = ?1 COLLATE NOCASE",
                params![name, tag],
            )?;
            tx.execute("UPDATE transfers SET username = ?2 WHERE username = ?1 COLLATE NOCASE", params![name, tag])?;
        }
        tx.execute("DELETE FROM users WHERE id = ?1", params![id])?;
        tx.execute("DELETE FROM recent_views WHERE user_id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    /// The address the portal writes to this person ("" = none).
    pub fn set_user_email(&self, id: i64, email: &str) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE users SET email = ?2 WHERE id = ?1")?.execute(params![id, email])?;
        Ok(())
    }

    // ------------------------------------------------------- two-step sign-in

    /// Remembers the secret being set up (`None` forgets it).
    pub fn set_totp_pending(&self, id: i64, secret: Option<&str>) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE users SET totp_pending = ?2 WHERE id = ?1")?.execute(params![id, secret])?;
        Ok(())
    }

    /// Switches two-step sign-in on with `secret`, whose code at time step `step` was just typed
    /// (so that code cannot be used again), and these hashed recovery codes. Only while `secret`
    /// is still the one being set up: of two confirmations at the same moment, one wins (the
    /// other gets `false`), so the recovery codes shown are always the ones stored.
    pub fn enable_totp(&self, id: i64, secret: &str, step: i64, recovery_hashes: &[String]) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE users SET totp_enabled = 1, totp_secret = ?2, totp_pending = NULL, totp_last_step = ?3,
                                  recovery_codes = ?4 WHERE id = ?1 AND totp_pending = ?2",
            )?
            .execute(params![id, secret, step, list_json(recovery_hashes)])?;
        Ok(changed == 1)
    }

    /// Switches two-step sign-in off and forgets its secret and recovery codes.
    pub fn disable_totp(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached(
            "UPDATE users SET totp_enabled = 0, totp_secret = NULL, totp_pending = NULL, totp_last_step = NULL,
                              recovery_codes = NULL WHERE id = ?1",
        )?
        .execute(params![id])?;
        Ok(())
    }

    /// Accepts the code of time step `step` once: false if that step (or a later one) was used.
    /// One statement, so two sign-ins with the same code at the same moment cannot both pass.
    pub fn use_totp_step(&self, id: i64, step: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE users SET totp_last_step = ?2 WHERE id = ?1 AND (totp_last_step IS NULL OR totp_last_step < ?2)",
            )?
            .execute(params![id, step])?;
        Ok(changed == 1)
    }

    /// Replaces the recovery codes (their hashes).
    pub fn set_recovery_codes(&self, id: i64, hashes: &[String]) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE users SET recovery_codes = ?2 WHERE id = ?1")?
            .execute(params![id, list_json(hashes)])?;
        Ok(())
    }

    /// Uses up the recovery code with this hash: true if it was one of the account's (it is gone now).
    pub fn use_recovery_code(&self, id: i64, hash: &str) -> Result<bool, AppError> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        let stored: Option<String> = tx
            .query_row("SELECT recovery_codes FROM users WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?
            .flatten();
        let mut codes: Vec<String> = json_list(stored);
        let before = codes.len();
        codes.retain(|c| c != hash);
        if codes.len() == before {
            return Ok(false);
        }
        tx.execute("UPDATE users SET recovery_codes = ?2 WHERE id = ?1", params![id, list_json(&codes)])?;
        tx.commit()?;
        Ok(true)
    }

    /// Remembers the time of the last successful login.
    pub fn touch_login(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE users SET last_login = ?1 WHERE id = ?2")?.execute(params![now_unix(), id])?;
        Ok(())
    }

    /// Number of enabled administrators. Used to refuse changes that would leave
    /// the portal without anyone able to manage users.
    pub fn count_active_admins(&self) -> Result<usize, AppError> {
        // Counted by SQLite, without reading every account (permissions are stored `read,admin,...`).
        let conn = self.lock();
        let count: i64 = conn
            .prepare_cached(
                "SELECT COUNT(*) FROM users
                 WHERE active = 1 AND (',' || REPLACE(permissions, ' ', '') || ',') LIKE ?1",
            )?
            .query_row(params![format!("%,{},%", Permission::Admin.as_str())], |r| r.get(0))?;
        Ok(count as usize)
    }

    // ----------------------------------------------------------------- audit

    /// Appends an entry to the audit trail. Failures are logged, never propagated:
    /// a broken audit table must not block clinical work.
    pub fn audit(&self, username: &str, action: &str, detail: &str) {
        self.audit_access(username, action, detail, None, None);
    }

    /// An entry about a patient's images: their PatientID and the StudyInstanceUID are kept in
    /// their own columns (searched by Settings > Audit log: who accessed this patient, this study).
    pub fn audit_access(&self, username: &str, action: &str, detail: &str, patient: Option<&str>, study: Option<&str>) {
        let (username, action, detail) =
            (clean_for_audit(username, 64), clean_for_audit(action, 40), clean_for_audit(detail, 500));
        let patient = patient.filter(|p| !p.is_empty()).map(|p| clean_for_audit(p, 64));
        let study = study.filter(|s| !s.is_empty()).map(|s| clean_for_audit(s, 64));
        let conn = self.lock();
        let written = conn
            .prepare_cached(
                "INSERT INTO audit_log (ts, username, action, detail, patient, study) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .and_then(|mut insert| insert.execute(params![now_unix(), username, action, detail, patient, study]));
        if let Err(e) = written {
            tracing::warn!("could not write audit log entry: {e}");
        }
    }

    /// The most recent audit entries, newest first.
    #[cfg(test)]
    pub fn recent_audit(&self, limit: i64) -> Result<Vec<AuditEntry>, AppError> {
        self.search_audit(&AuditFilter::default(), limit)
    }

    /// The entries matching `filter`, newest first, at most `limit` (the next page: `before` = the
    /// `id` of the last one).
    pub fn search_audit(&self, filter: &AuditFilter, limit: i64) -> Result<Vec<AuditEntry>, AppError> {
        let (clause, mut values) = filter.sql();
        values.push(rusqlite::types::Value::Integer(limit));
        let sql = format!(
            "SELECT id, ts, username, action, detail, patient, study FROM audit_log {clause} ORDER BY id DESC LIMIT ?"
        );
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |r| {
            Ok(AuditEntry {
                id: r.get(0)?,
                ts: r.get(1)?,
                username: r.get(2)?,
                action: r.get(3)?,
                detail: r.get(4)?,
                patient: r.get(5)?,
                study: r.get(6)?,
            })
        })?;
        let entries = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    /// The actions found in the audit log (for the filter of the Audit log page).
    pub fn audit_actions(&self) -> Result<Vec<String>, AppError> {
        let conn = self.lock();
        // Answered from the (action, ts) index, without reading the table.
        let mut stmt = conn.prepare_cached("SELECT DISTINCT action FROM audit_log ORDER BY action")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ------------------------------------------------------------- transfers

    /// Remembers that `username` started sending a study; returns the new row id.
    pub fn add_transfer(
        &self,
        username: &str,
        study_id: &str,
        label: &str,
        target: &str,
        job_id: &str,
        direction: &str,
    ) -> Result<i64, AppError> {
        let conn = self.lock();
        conn.prepare_cached(
            "INSERT INTO transfers (ts, username, study_id, label, target, job_id, direction)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?
        .execute(params![now_unix(), username, study_id, label, target, job_id, direction])?;
        Ok(conn.last_insert_rowid())
    }

    /// Latest transfers, newest first. `only_user = Some(name)` restricts the list
    /// to that user's own transfers (administrators pass `None` to see them all).
    pub fn recent_transfers(&self, only_user: Option<&str>, limit: i64) -> Result<Vec<Transfer>, AppError> {
        const COLUMNS: &str =
            "id, ts, username, study_id, label, target, job_id, final_state, final_error, final_info, direction";
        let conn = self.lock();
        // Two statements rather than `(?1 IS NULL OR username = ?1)`, which SQLite cannot answer
        // from an index: one person's transfers come from `idx_transfers_user`, newest first.
        let (sql, user) = match only_user {
            Some(user) => (
                format!("SELECT {COLUMNS} FROM transfers WHERE username = ?1 COLLATE NOCASE ORDER BY id DESC LIMIT ?2"),
                user,
            ),
            None => (format!("SELECT {COLUMNS} FROM transfers WHERE ?1 = ?1 ORDER BY id DESC LIMIT ?2"), ""),
        };
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![user, limit], |r| {
            Ok(Transfer {
                id: r.get(0)?,
                ts: r.get(1)?,
                username: r.get(2)?,
                study_id: r.get(3)?,
                label: r.get(4)?,
                target: r.get(5)?,
                job_id: r.get(6)?,
                final_state: r.get(7)?,
                final_error: r.get(8)?,
                final_info: r.get(9)?,
                direction: r.get::<_, Option<String>>(10)?.unwrap_or_else(|| "send".into()),
            })
        })?;
        let transfers = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(transfers)
    }

    // -------------------------------------------------------------- settings

    /// The settings document saved from the web interface, if any (JSON text).
    pub fn load_settings(&self) -> Result<Option<String>, AppError> {
        let conn = self.lock();
        let value = conn
            .prepare_cached("SELECT value FROM settings WHERE key = 'main'")?
            .query_row([], |r| r.get(0))
            .optional()?;
        Ok(value)
    }

    /// Stores (replaces) the settings document.
    pub fn save_settings(&self, json: &str) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached(
            "INSERT INTO settings (key, value) VALUES ('main', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?
        .execute(params![json])?;
        Ok(())
    }

    /// Forgets the saved settings (emergency recovery with `RESET_SETTINGS=true`).
    pub fn delete_settings(&self) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("DELETE FROM settings WHERE key = 'main'")?.execute([])?;
        Ok(())
    }

    // -------------------------------------------------------------- branding

    /// Every uploaded branding image: `(kind, content type, bytes, updated_at)`.
    pub fn load_branding(&self) -> Result<Vec<BrandingRow>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached("SELECT kind, content_type, data, updated_at FROM branding")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        let all = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(all)
    }

    /// Stores (replaces) the image of one kind.
    pub fn save_branding(&self, kind: &str, content_type: &str, data: &[u8], updated_at: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached(
            "INSERT INTO branding (kind, content_type, data, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(kind) DO UPDATE SET content_type = excluded.content_type,
                                             data = excluded.data, updated_at = excluded.updated_at",
        )?
        .execute(params![kind, content_type, data, updated_at])?;
        Ok(())
    }

    /// Removes the image of one kind (the default is used again).
    pub fn delete_branding(&self, kind: &str) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("DELETE FROM branding WHERE kind = ?1")?.execute(params![kind])?;
        Ok(())
    }

    /// Marks a transfer whose outcome can never be known (a copy cut off by a restart), unless an
    /// outcome was saved meanwhile. `false` when one was (it is kept).
    pub fn set_transfer_unknown(&self, id: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE transfers SET final_state = 'Unknown', final_info = '{}' WHERE id = ?1 AND final_state IS NULL",
            )?
            .execute(params![id])?;
        Ok(changed == 1)
    }

    /// Remembers how a transfer ended, so Orthanc is not asked about it again.
    pub fn set_transfer_final(&self, id: i64, state: &str, error: Option<&str>, info: &str) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE transfers SET final_state = ?1, final_error = ?2, final_info = ?3 WHERE id = ?4")?
            .execute(params![state, error, info, id])?;
        Ok(())
    }

    // ------------------------------------------------------- DICOM node descriptions

    /// Every description, by alias.
    pub fn node_descriptions(&self) -> Result<std::collections::HashMap<String, String>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached("SELECT alias, description FROM node_descriptions")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Sets the description of a node; an empty one removes it.
    pub fn set_node_description(&self, alias: &str, description: &str) -> Result<(), AppError> {
        let conn = self.lock();
        if description.is_empty() {
            conn.prepare_cached("DELETE FROM node_descriptions WHERE alias = ?1")?.execute(params![alias])?;
        } else {
            conn.prepare_cached(
                "INSERT INTO node_descriptions (alias, description) VALUES (?1, ?2)
                 ON CONFLICT(alias) DO UPDATE SET description = excluded.description",
            )?
            .execute(params![alias, description])?;
        }
        Ok(())
    }

    /// Housekeeping: deletes audit entries and transfers older than `cutoff` (unix
    /// seconds). Returns how many rows were removed.
    ///
    /// Blocking (it can delete millions of rows: the first clean-up of an audit log kept for
    /// years): call it from `spawn_blocking`. The big tables are emptied in batches, each its own
    /// short transaction, so the lock every request needs is never held for long, and the journal
    /// does not grow by the whole backlog at once. Only one clean-up runs at a time.
    pub fn purge_older_than(&self, cutoff: i64) -> Result<usize, AppError> {
        use std::sync::atomic::{AtomicBool, Ordering};
        static PURGING: AtomicBool = AtomicBool::new(false);
        if PURGING.swap(true, Ordering::AcqRel) {
            return Ok(0); // another clean-up is already doing it
        }
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                PURGING.store(false, Ordering::Release);
            }
        }
        let _done = Done;
        const BATCH: usize = 5000;
        let mut removed = 0;
        for sql in [
            "DELETE FROM audit_log WHERE id IN (SELECT id FROM audit_log WHERE ts < ?1 LIMIT 5000)",
            "DELETE FROM transfers WHERE id IN (SELECT id FROM transfers WHERE ts < ?1 LIMIT 5000)",
        ] {
            loop {
                let deleted = self.lock().prepare_cached(sql)?.execute(params![cutoff])?;
                removed += deleted;
                if deleted < BATCH {
                    break;
                }
            }
        }
        let conn = self.lock();
        // Links that expired before the cut-off are no use any more either (once the anonymized
        // copies they own are deleted: the row is what remembers them). Few rows: one statement each.
        // Never before EXPIRED_PASSWORD_GRACE: until then an expired link can still be extended
        // (with a retention shorter than that, it would otherwise disappear while it still can).
        let links = cutoff.min(now_unix() - EXPIRED_PASSWORD_GRACE);
        removed += conn
            .prepare_cached(
                "DELETE FROM shares WHERE expires_at < ?1 AND (owned_copies IS NULL OR copies_deleted = 1)",
            )?
            .execute(params![links])?;
        removed += conn.prepare_cached("DELETE FROM upload_links WHERE expires_at < ?1")?.execute(params![links])?;
        Ok(removed)
    }

    // ------------------------------------------------------------ statistics

    /// How many audit entries of each of `actions` there were per month (`YYYY-MM`, UTC) since `since`.
    pub fn audit_per_month(&self, actions: &[&str], since: i64) -> Result<Vec<(String, String, i64)>, AppError> {
        let conn = self.lock();
        let mut out = Vec::new();
        let mut stmt = conn.prepare_cached(
            "SELECT strftime('%Y-%m', ts, 'unixepoch'), COUNT(*) FROM audit_log
             WHERE action = ?1 AND ts >= ?2 GROUP BY 1",
        )?;
        for action in actions {
            let rows = stmt.query_map(params![action, since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            for row in rows {
                let (month, count) = row?;
                out.push((action.to_string(), month, count));
            }
        }
        Ok(out)
    }

    /// Who did `action` most often since `since`: (user name, count), most first.
    pub fn top_users(&self, action: &str, since: i64, limit: i64) -> Result<Vec<(String, i64)>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT username, COUNT(*) FROM audit_log WHERE action = ?1 AND ts >= ?2
             GROUP BY username COLLATE NOCASE ORDER BY 2 DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![action, since, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Rows of `table` per month of `column` since `since` (only the tables and columns below).
    pub fn rows_per_month(&self, table: &str, since: i64) -> Result<Vec<(String, i64)>, AppError> {
        let (table, column) = match table {
            "shares" => ("shares", "created_at"),
            "upload_links" => ("upload_links", "created_at"),
            "transfers" => ("transfers", "ts"),
            _ => return Err(AppError::Internal(format!("no statistics for {table}"))),
        };
        let conn = self.lock();
        let sql = format!(
            "SELECT strftime('%Y-%m', {column}, 'unixepoch'), COUNT(*) FROM {table} WHERE {column} >= ?1 GROUP BY 1"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![since], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Invitation links and upload links that work at `now`.
    pub fn active_link_counts(&self, now: i64) -> Result<(i64, i64), AppError> {
        let conn = self.lock();
        let shares = conn
            .prepare_cached("SELECT COUNT(*) FROM shares WHERE revoked_at IS NULL AND expires_at > ?1")?
            .query_row(params![now], |r| r.get(0))?;
        let uploads = conn
            .prepare_cached("SELECT COUNT(*) FROM upload_links WHERE revoked_at IS NULL AND expires_at > ?1")?
            .query_row(params![now], |r| r.get(0))?;
        Ok((shares, uploads))
    }

    // --------------------------------------------------------- recently viewed

    /// Notes that the rule `rule` emailed about `study_id`. `false` when it already had (the study
    /// became stable again after more images): no second email. Forgotten after 90 days.
    pub fn first_rule_notice(&self, rule: &str, study_id: &str, now: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        conn.prepare_cached("DELETE FROM rule_notices WHERE ts < ?1")?.execute(params![now - 90 * 86_400])?;
        let added = conn
            .prepare_cached("INSERT OR IGNORE INTO rule_notices (rule, study_id, ts) VALUES (?1, ?2, ?3)")?
            .execute(params![rule, study_id, now])?;
        Ok(added == 1)
    }

    /// `user` looked at a study: it goes to the top of their list (which keeps [`RECENT_VIEWS_KEPT`]).
    pub fn note_view(&self, user: i64, study_id: &str, study_uid: &str, now: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached(
            "INSERT INTO recent_views (user_id, study_id, study_uid, ts) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(user_id, study_id) DO UPDATE SET ts = excluded.ts, study_uid = excluded.study_uid",
        )?
        .execute(params![user, study_id, study_uid, now])?;
        conn.prepare_cached(
            "DELETE FROM recent_views WHERE user_id = ?1 AND study_id NOT IN
               (SELECT study_id FROM recent_views WHERE user_id = ?1 ORDER BY ts DESC LIMIT ?2)",
        )?
        .execute(params![user, RECENT_VIEWS_KEPT])?;
        Ok(())
    }

    /// The studies `user` looked at last, newest first: (Orthanc id, StudyInstanceUID).
    pub fn recent_views(&self, user: i64, limit: i64) -> Result<Vec<(String, String)>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT study_id, study_uid FROM recent_views WHERE user_id = ?1 ORDER BY ts DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![user, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Forgets studies of the list (gone from the archive), or the whole list when `study_ids` is empty.
    pub fn forget_views(&self, user: i64, study_ids: &[String]) -> Result<(), AppError> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        if study_ids.is_empty() {
            tx.prepare_cached("DELETE FROM recent_views WHERE user_id = ?1")?.execute(params![user])?;
        }
        {
            let mut delete = tx.prepare_cached("DELETE FROM recent_views WHERE user_id = ?1 AND study_id = ?2")?;
            for id in study_ids {
                delete.execute(params![user, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // ---------------------------------------------------------------- shares

    /// Creates an invitation and returns it.
    pub fn create_share(&self, new: &NewShare) -> Result<Share, AppError> {
        let id = {
            let conn = self.lock();
            conn.prepare_cached(
                "INSERT INTO shares (token, password_hash, created_at, expires_at, created_by, study_id, study_uid,
                                     label, note, max_downloads, password_copy, extra_studies, notify_email,
                                     owned_copies)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?
            .execute(params![
                new.token,
                new.password_hash,
                now_unix(),
                new.expires_at,
                new.created_by,
                new.study_id,
                new.study_uid,
                new.label,
                new.note,
                new.max_downloads,
                new.password_copy,
                list_json(new.extra_studies),
                new.notify_email,
                list_json(new.owned_copies),
            ])?;
            conn.last_insert_rowid()
        };
        self.get_share(id)?.ok_or(AppError::NotFound)
    }

    /// The kept password of a link that still works at `now` (`None`: no copy, or the link ended).
    pub fn share_password(&self, id: i64, now: i64) -> Result<Option<String>, AppError> {
        let conn = self.lock();
        let value = conn
            .prepare_cached(
                "SELECT password_copy FROM shares
                 WHERE id = ?1 AND revoked_at IS NULL AND expires_at > ?2 AND password_copy IS NOT NULL",
            )?
            .query_row(params![id, now], |r| r.get(0))
            .optional()?;
        Ok(value)
    }

    /// Erases the kept passwords that are no longer needed at `now`: revoked links, and links that
    /// expired more than [`EXPIRED_PASSWORD_GRACE`] ago (until then an expired link can be extended
    /// and keep its password). Every kept password when `all` (showing passwords again was switched
    /// off). Returns how many were erased.
    pub fn forget_share_passwords(&self, now: i64, all: bool) -> Result<usize, AppError> {
        let conn = self.lock();
        let erased = conn
            .prepare_cached(
                "UPDATE shares SET password_copy = NULL
                 WHERE password_copy IS NOT NULL AND (?1 OR revoked_at IS NOT NULL OR expires_at <= ?2)",
            )?
            .execute(params![all, now - EXPIRED_PASSWORD_GRACE])?;
        // The same for upload links.
        let erased_uploads = conn
            .prepare_cached(
                "UPDATE upload_links SET password_copy = NULL
                 WHERE password_copy IS NOT NULL AND (?1 OR revoked_at IS NOT NULL OR expires_at <= ?2)",
            )?
            .execute(params![all, now - EXPIRED_PASSWORD_GRACE])?;
        Ok(erased + erased_uploads)
    }

    /// Changes an invitation that was not revoked (Shares > Edit). `None` keeps a value:
    /// `expires_at` (unix seconds), `downloads_left` (how many more downloads from now on) and `note`.
    /// Returns false when the link was revoked meanwhile.
    pub fn update_share(
        &self,
        id: i64,
        expires_at: Option<i64>,
        downloads_left: Option<i64>,
        note: Option<&str>,
    ) -> Result<bool, AppError> {
        let conn = self.lock();
        // "downloads_used + left" in SQL: a download finishing at this very moment is still counted.
        let changed = conn
            .prepare_cached(
                "UPDATE shares SET expires_at = COALESCE(?2, expires_at),
                                   max_downloads = COALESCE(downloads_used + ?3, max_downloads),
                                   note = COALESCE(?4, note)
                 WHERE id = ?1 AND revoked_at IS NULL AND copies_deleted = 0",
            )?
            .execute(params![id, expires_at, downloads_left, note])?;
        Ok(changed == 1)
    }

    /// Gives a link that was not revoked a new password (its hash, and the copy when passwords are kept).
    pub fn set_share_password(&self, id: i64, hash: &str, copy: Option<&str>) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE shares SET password_hash = ?2, password_copy = ?3
                 WHERE id = ?1 AND revoked_at IS NULL AND copies_deleted = 0",
            )?
            .execute(params![id, hash, copy])?;
        Ok(changed == 1)
    }

    pub fn get_share(&self, id: i64) -> Result<Option<Share>, AppError> {
        let conn = self.lock();
        let sql = format!("SELECT {SHARE_COLUMNS} FROM shares WHERE id = ?1");
        let value = conn.prepare_cached(&sql)?.query_row(params![id], row_to_share).optional()?;
        Ok(value)
    }

    pub fn get_share_by_token(&self, token: &str) -> Result<Option<Share>, AppError> {
        let conn = self.lock();
        let sql = format!("SELECT {SHARE_COLUMNS} FROM shares WHERE token = ?1");
        let value = conn.prepare_cached(&sql)?.query_row(params![token], row_to_share).optional()?;
        Ok(value)
    }

    /// Newest first. `only_user = Some(name)` lists just the invitations that user created.
    pub fn list_shares(&self, only_user: Option<&str>, limit: i64) -> Result<Vec<Share>, AppError> {
        let conn = self.lock();
        let sql = format!(
            "SELECT {SHARE_COLUMNS} FROM shares WHERE (?1 IS NULL OR created_by = ?1 COLLATE NOCASE)
             ORDER BY id DESC LIMIT ?2"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![only_user, limit], row_to_share)?;
        let shares = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(shares)
    }

    /// Takes ONE download from the invitation, atomically: the condition and the increment
    /// are a single SQL statement, so two simultaneous downloads cannot both use the last
    /// one. Returns `false` when nothing was taken (none left, expired or revoked).
    pub fn reserve_download(&self, id: i64, now: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE shares SET downloads_used = downloads_used + 1
             WHERE id = ?1 AND revoked_at IS NULL AND expires_at > ?2 AND downloads_used < max_downloads",
            )?
            .execute(params![id, now])?;
        Ok(changed == 1)
    }

    /// Gives a reserved download back (the archive could not even be started).
    pub fn refund_download(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE shares SET downloads_used = MAX(downloads_used - 1, 0) WHERE id = ?1")?
            .execute(params![id])?;
        Ok(())
    }

    /// Switches an invitation off. Returns `false` if it was already revoked or does not exist.
    pub fn revoke_share(&self, id: i64, now: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE shares SET revoked_at = ?2, password_copy = NULL WHERE id = ?1 AND revoked_at IS NULL",
            )?
            .execute(params![id, now])?;
        Ok(changed == 1)
    }

    /// Counts a successful password entry.
    pub fn record_share_access(&self, id: i64, now: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE shares SET access_count = access_count + 1, last_access_at = ?2 WHERE id = ?1")?
            .execute(params![id, now])?;
        Ok(())
    }

    /// True the FIRST time it is called for a link: "your link was opened" is said once.
    pub fn first_open_notice(&self, id: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached("UPDATE shares SET notified_open = 1 WHERE id = ?1 AND notified_open = 0")?
            .execute(params![id])?;
        Ok(changed == 1)
    }

    /// Links whose anonymized copies must go: revoked links, and links that ended more than
    /// [`EXPIRED_PASSWORD_GRACE`] ago (until then they can be extended). `(id, copies)`.
    pub fn copies_to_delete(&self, now: i64) -> Result<Vec<(i64, Vec<String>)>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, owned_copies FROM shares WHERE owned_copies IS NOT NULL
               AND (copies_deleted = 2 OR (copies_deleted = 0 AND (revoked_at IS NOT NULL OR expires_at <= ?1)))",
        )?;
        let rows = stmt.query_map(params![now - EXPIRED_PASSWORD_GRACE], |r| Ok((r.get(0)?, json_list(r.get(1)?))))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Is this study (`key:id` on another server than the default one) an anonymized copy made for
    /// a share link? Such copies are temporary: deleted with the link, so they are never forwarded.
    pub fn is_share_copy(&self, study: &str) -> Result<bool, AppError> {
        let conn = self.lock();
        let found = conn
            .prepare_cached(
                "SELECT 1 FROM shares WHERE owned_copies IS NOT NULL AND instr(owned_copies, ?1) > 0 LIMIT 1",
            )?
            .exists(params![format!("\"{study}\"")])?;
        Ok(found)
    }

    /// Claims a link's anonymized copies for deletion, if it is still due (revoked, or ended more
    /// than [`EXPIRED_PASSWORD_GRACE`] ago): from then on it cannot be used, extended or given a
    /// new password. One statement, so a link extended at this moment is either extended first
    /// (and not claimed) or claimed first (and the extension refused). `false`: not claimed.
    pub fn claim_copies(&self, id: i64, now: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE shares SET copies_deleted = 1, password_copy = NULL
                 WHERE id = ?1
                   AND (copies_deleted = 2 OR (copies_deleted = 0 AND (revoked_at IS NOT NULL OR expires_at <= ?2)))",
            )?
            .execute(params![id, now - EXPIRED_PASSWORD_GRACE])?;
        Ok(changed == 1)
    }

    /// A claim whose deletion did not finish (an Orthanc server not answering): `copies_deleted = 2`,
    /// "deletion started, some copies left". The next clean-up tries again; meanwhile the link stays
    /// ended (every check refuses a value other than 0: some of its studies may be gone already),
    /// and it is not purged (that waits for 1, every copy deleted).
    pub fn release_copies(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE shares SET copies_deleted = 2 WHERE id = ?1 AND copies_deleted = 1")?
            .execute(params![id])?;
        Ok(())
    }

    // ---------------------------------------------------------- upload links

    pub fn create_upload_link(&self, new: &NewUploadLink) -> Result<UploadLink, AppError> {
        let id = {
            let conn = self.lock();
            conn.prepare_cached(
                "INSERT INTO upload_links (token, password_hash, password_copy, created_at, expires_at, created_by,
                                           note, label, max_bytes, notify_email, server)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?
            .execute(params![
                new.token,
                new.password_hash,
                new.password_copy,
                now_unix(),
                new.expires_at,
                new.created_by,
                new.note,
                new.label,
                new.max_bytes,
                new.notify_email,
                new.server
            ])?;
            conn.last_insert_rowid()
        };
        self.get_upload_link(id)?.ok_or(AppError::NotFound)
    }

    pub fn get_upload_link(&self, id: i64) -> Result<Option<UploadLink>, AppError> {
        let conn = self.lock();
        let sql = format!("SELECT {UPLOAD_LINK_COLUMNS} FROM upload_links WHERE id = ?1");
        let value = conn.prepare_cached(&sql)?.query_row(params![id], row_to_upload_link).optional()?;
        Ok(value)
    }

    pub fn get_upload_link_by_token(&self, token: &str) -> Result<Option<UploadLink>, AppError> {
        let conn = self.lock();
        let sql = format!("SELECT {UPLOAD_LINK_COLUMNS} FROM upload_links WHERE token = ?1");
        let value = conn.prepare_cached(&sql)?.query_row(params![token], row_to_upload_link).optional()?;
        Ok(value)
    }

    /// Newest first; `only_user` = the links that person created.
    pub fn list_upload_links(&self, only_user: Option<&str>, limit: i64) -> Result<Vec<UploadLink>, AppError> {
        let conn = self.lock();
        let sql = format!(
            "SELECT {UPLOAD_LINK_COLUMNS} FROM upload_links WHERE (?1 IS NULL OR created_by = ?1 COLLATE NOCASE)
             ORDER BY id DESC LIMIT ?2"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![only_user, limit], row_to_upload_link)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn revoke_upload_link(&self, id: i64, now: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE upload_links SET revoked_at = ?2, password_copy = NULL WHERE id = ?1 AND revoked_at IS NULL",
            )?
            .execute(params![id, now])?;
        Ok(changed == 1)
    }

    /// Changes an upload link that was not revoked: more time (unix seconds) and a bigger size limit.
    pub fn update_upload_link(
        &self,
        id: i64,
        expires_at: Option<i64>,
        max_bytes: Option<i64>,
    ) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE upload_links SET expires_at = COALESCE(?2, expires_at), max_bytes = COALESCE(?3, max_bytes)
                 WHERE id = ?1 AND revoked_at IS NULL",
            )?
            .execute(params![id, expires_at, max_bytes])?;
        Ok(changed == 1)
    }

    /// The kept password of an upload link that still works.
    pub fn upload_link_password(&self, id: i64, now: i64) -> Result<Option<String>, AppError> {
        let conn = self.lock();
        let value = conn
            .prepare_cached(
                "SELECT password_copy FROM upload_links
                 WHERE id = ?1 AND revoked_at IS NULL AND expires_at > ?2 AND password_copy IS NOT NULL",
            )?
            .query_row(params![id, now], |r| r.get(0))
            .optional()?;
        Ok(value)
    }

    /// Takes `bytes` of the link's size limit for a file about to be sent, atomically. False when
    /// it would go over the limit (or the link ended).
    pub fn reserve_upload_bytes(&self, id: i64, bytes: i64, now: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE upload_links SET bytes_received = bytes_received + ?2
                 WHERE id = ?1 AND revoked_at IS NULL AND expires_at > ?3 AND bytes_received + ?2 <= max_bytes",
            )?
            .execute(params![id, bytes, now])?;
        Ok(changed == 1)
    }

    /// Gives reserved bytes back (Orthanc did not take the file).
    pub fn refund_upload_bytes(&self, id: i64, bytes: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE upload_links SET bytes_received = MAX(bytes_received - ?2, 0) WHERE id = ?1")?
            .execute(params![id, bytes])?;
        Ok(())
    }

    /// Records a received file: accepted (and the study it went to) or rejected.
    pub fn record_upload_file(&self, id: i64, study: Option<&str>, now: i64) -> Result<(), AppError> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        match study {
            Some(study) => {
                let stored: Option<String> = tx
                    .query_row("SELECT studies FROM upload_links WHERE id = ?1", params![id], |r| r.get(0))
                    .optional()?
                    .flatten();
                let mut studies: Vec<String> = json_list(stored);
                if !studies.iter().any(|s| s == study) && studies.len() < MAX_UPLOAD_LINK_STUDIES {
                    studies.push(study.to_string());
                    tx.prepare_cached("UPDATE upload_links SET studies = ?2 WHERE id = ?1")?
                        .execute(params![id, list_json(&studies)])?;
                }
                // The list (up to 500 IDs) is only written again when it changes: a CD is thousands
                // of files of the same few studies.
                tx.prepare_cached(
                    "UPDATE upload_links SET files_received = files_received + 1, last_upload_at = ?2 WHERE id = ?1",
                )?
                .execute(params![id, now])?;
            }
            None => {
                tx.execute(
                    "UPDATE upload_links SET files_rejected = files_rejected + 1, last_upload_at = ?2 WHERE id = ?1",
                    params![id, now],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn record_upload_link_access(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("UPDATE upload_links SET access_count = access_count + 1 WHERE id = ?1")?
            .execute(params![id])?;
        Ok(())
    }

    // ------------------------------------------------------------------ recycle bin

    pub fn add_to_bin(&self, e: &BinEntry) -> Result<i64, AppError> {
        let conn = self.lock();
        conn.prepare_cached(
            "INSERT INTO recycle_bin (server, level, orthanc_id, study_uid, patient_id, patient_name, study_date,
                                      description, labels, file, size, deleted_by, deleted_at, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )?
        .execute(params![
            e.server,
            e.level,
            e.orthanc_id,
            e.study_uid,
            e.patient_id,
            e.patient_name,
            e.study_date,
            e.description,
            serde_json::to_string(&e.labels).unwrap_or_else(|_| "[]".into()),
            e.file,
            e.size,
            e.deleted_by,
            e.deleted_at,
            e.reason
        ])?;
        Ok(conn.last_insert_rowid())
    }

    fn bin_row(row: &Row) -> rusqlite::Result<BinEntry> {
        let labels: String = row.get(9)?;
        Ok(BinEntry {
            id: row.get(0)?,
            server: row.get(1)?,
            level: row.get(2)?,
            orthanc_id: row.get(3)?,
            study_uid: row.get(4)?,
            patient_id: row.get(5)?,
            patient_name: row.get(6)?,
            study_date: row.get(7)?,
            description: row.get(8)?,
            labels: serde_json::from_str(&labels).unwrap_or_default(),
            file: row.get(10)?,
            size: row.get(11)?,
            deleted_by: row.get(12)?,
            deleted_at: row.get(13)?,
            reason: row.get(14)?,
        })
    }

    /// The bin, newest first.
    pub fn bin_entries(&self) -> Result<Vec<BinEntry>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(&format!("SELECT {BIN_COLUMNS} FROM recycle_bin ORDER BY id DESC"))?;
        let rows = stmt.query_map([], Self::bin_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn bin_entry(&self, id: i64) -> Result<Option<BinEntry>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(&format!("SELECT {BIN_COLUMNS} FROM recycle_bin WHERE id = ?1"))?;
        Ok(stmt.query_row(params![id], Self::bin_row).optional()?)
    }

    /// The entries deleted before `cutoff` (to be emptied).
    pub fn bin_expired(&self, cutoff: i64) -> Result<Vec<BinEntry>, AppError> {
        let conn = self.lock();
        let mut stmt =
            conn.prepare_cached(&format!("SELECT {BIN_COLUMNS} FROM recycle_bin WHERE deleted_at < ?1 LIMIT 500"))?;
        let rows = stmt.query_map(params![cutoff], Self::bin_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn remove_from_bin(&self, id: i64) -> Result<(), AppError> {
        let conn = self.lock();
        conn.prepare_cached("DELETE FROM recycle_bin WHERE id = ?1")?.execute(params![id])?;
        Ok(())
    }

    // ------------------------------------------------------------------ study notes

    /// The notes of a study, oldest first (every version: the interface shows the current ones and
    /// the history).
    pub fn study_notes(&self, study_uid: &str) -> Result<Vec<StudyNote>, AppError> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, author, text, ts, replaces, replaced, deleted_by, deleted_at
             FROM study_notes WHERE study_uid = ?1 ORDER BY id LIMIT 1000",
        )?;
        let rows = stmt.query_map(params![study_uid], |r| {
            Ok(StudyNote {
                id: r.get(0)?,
                author: r.get(1)?,
                text: r.get(2)?,
                ts: r.get(3)?,
                replaces: r.get(4)?,
                replaced: r.get::<_, i64>(5)? != 0,
                deleted_by: r.get(6)?,
                deleted_at: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// How many current notes each of these studies has (search results show a mark).
    pub fn note_counts(&self, study_uids: &[String]) -> Result<HashMap<String, i64>, AppError> {
        let mut counts = HashMap::new();
        if study_uids.is_empty() {
            return Ok(counts);
        }
        let conn = self.lock();
        for chunk in study_uids.chunks(500) {
            let marks = vec!["?"; chunk.len()].join(",");
            let mut stmt = conn.prepare(&format!(
                "SELECT study_uid, COUNT(*) FROM study_notes
                 WHERE replaced = 0 AND deleted_at IS NULL AND study_uid IN ({marks}) GROUP BY study_uid"
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| Ok((r.get(0)?, r.get(1)?)))?;
            for row in rows {
                let (uid, n): (String, i64) = row?;
                counts.insert(uid, n);
            }
        }
        Ok(counts)
    }

    /// Writes a note (or a new version of note `replaces`, which must be a current note of the same
    /// study). Gives its id.
    pub fn add_study_note(
        &self,
        study_uid: &str,
        author: &str,
        text: &str,
        replaces: Option<i64>,
        now: i64,
    ) -> Result<i64, AppError> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        if let Some(old) = replaces {
            let changed = tx.execute(
                "UPDATE study_notes SET replaced = 1
                 WHERE id = ?1 AND study_uid = ?2 AND replaced = 0 AND deleted_at IS NULL",
                params![old, study_uid],
            )?;
            if changed != 1 {
                return Err(AppError::NotFound);
            }
        }
        tx.execute(
            "INSERT INTO study_notes (study_uid, author, text, ts, replaces) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![study_uid, author, text, now, replaces],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    /// Marks a current note deleted (it stays in the history).
    pub fn delete_study_note(&self, study_uid: &str, id: i64, by: &str, now: i64) -> Result<(), AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE study_notes SET deleted_by = ?3, deleted_at = ?4
                 WHERE id = ?1 AND study_uid = ?2 AND replaced = 0 AND deleted_at IS NULL",
            )?
            .execute(params![id, study_uid, by, now])?;
        if changed != 1 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    /// The author of a note of a study.
    pub fn study_note_author(&self, study_uid: &str, id: i64) -> Result<Option<String>, AppError> {
        let conn = self.lock();
        let author = conn
            .prepare_cached("SELECT author FROM study_notes WHERE id = ?1 AND study_uid = ?2")?
            .query_row(params![id, study_uid], |r| r.get(0))
            .optional()?;
        Ok(author)
    }

    /// True when the creator should hear about new files now: never told, or told more than
    /// `quiet_secs` ago (one email per batch, not one per file). The time is noted at once.
    pub fn upload_notice_due(&self, id: i64, now: i64, quiet_secs: i64) -> Result<bool, AppError> {
        let conn = self.lock();
        let changed = conn
            .prepare_cached(
                "UPDATE upload_links SET last_notified_at = ?2
                 WHERE id = ?1 AND notify_email IS NOT NULL AND (last_notified_at IS NULL OR last_notified_at < ?3)",
            )?
            .execute(params![id, now, now - quiet_secs])?;
        Ok(changed == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_keep_their_history() {
        let (db, dir) = temp_db();
        let uid = "1.2.3";
        let first = db.add_study_note(uid, "ana", "owner called", None, 100).unwrap();
        let second = db.add_study_note(uid, "ana", "owner called back", Some(first), 200).unwrap();
        assert!(matches!(db.add_study_note(uid, "ana", "again", Some(first), 300), Err(AppError::NotFound)), "an old version");
        assert!(matches!(db.add_study_note("9.9", "ana", "x", Some(second), 300), Err(AppError::NotFound)), "another study");
        let other = db.add_study_note(uid, "ben", "second opinion", None, 300).unwrap();
        assert_eq!(db.note_counts(&[uid.to_string(), "9.9".into()]).unwrap().get(uid), Some(&2));
        db.delete_study_note(uid, other, "admin", 400).unwrap();
        assert!(db.delete_study_note(uid, other, "admin", 401).is_err(), "deleted once");
        let notes = db.study_notes(uid).unwrap();
        assert_eq!(notes.len(), 3, "every version is kept");
        assert!(notes[0].replaced && notes[1].replaces == Some(first) && notes[2].deleted_by.as_deref() == Some("admin"));
        assert_eq!(db.note_counts(&[uid.to_string()]).unwrap().get(uid), Some(&1));
        assert_eq!(db.study_note_author(uid, other).unwrap().as_deref(), Some("ben"));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn temp_db() -> (Db, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("portal-db-test-{}", crate::util::random_token()));
        std::fs::create_dir_all(&dir).unwrap();
        (Db::open(&dir.join("portal.db").to_string_lossy()).unwrap(), dir)
    }

    /// A deletion of anonymized copies that stops half-way leaves the link ended (it cannot be
    /// extended: some studies are gone) and is tried again; the row is not purged meanwhile.
    #[test]
    fn a_half_finished_copy_deletion_keeps_the_link_ended() {
        let (db, dir) = temp_db();
        let long_ago = now_unix() - EXPIRED_PASSWORD_GRACE - 3600;
        let copies = ["a".to_string(), "b".to_string()];
        let share = db
            .create_share(&NewShare {
                token: "t2",
                password_hash: "h",
                expires_at: long_ago,
                created_by: "someone",
                study_id: "a",
                study_uid: "1.2",
                label: "l",
                note: "",
                max_downloads: 1,
                extra_studies: &[],
                password_copy: None,
                notify_email: None,
                owned_copies: &copies,
            })
            .unwrap();
        let now = now_unix();
        assert!(db.claim_copies(share.id, now).unwrap());
        db.release_copies(share.id).unwrap(); // copy "b" could not be deleted
        assert!(db.get_share(share.id).unwrap().unwrap().copies_deleted, "still ended");
        assert!(!db.update_share(share.id, Some(now + 86_400), None, None).unwrap(), "cannot be extended");
        assert_eq!(db.copies_to_delete(now).unwrap().len(), 1, "tried again");
        db.purge_older_than(now).unwrap();
        assert!(db.get_share(share.id).unwrap().is_some(), "not purged while copies are left");
        assert!(db.claim_copies(share.id, now).unwrap(), "claimed again");
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The links of a deleted account do not go to a later account given the same name.
    #[test]
    fn a_new_account_with_an_old_name_inherits_nothing() {
        let (db, dir) = temp_db();
        let perms = PermissionSet::from_slice(&[Permission::Share]);
        let old = db.create_user("jsmith", "hash", &perms, "").unwrap();
        let share = db
            .create_share(&NewShare {
                token: "t",
                password_hash: "h",
                expires_at: now_unix() + 3600,
                created_by: "jsmith",
                study_id: "s",
                study_uid: "1.2",
                label: "l",
                note: "",
                max_downloads: 1,
                extra_studies: &[],
                password_copy: Some("SECRET"),
                notify_email: None,
                owned_copies: &[],
            })
            .unwrap();
        db.delete_user(old.id).unwrap();
        db.create_user("JSmith", "hash", &perms, "").unwrap();
        assert!(db.list_shares(Some("JSmith"), 100).unwrap().is_empty());
        let kept = db.get_share(share.id).unwrap().unwrap();
        assert_eq!(kept.created_by, format!("jsmith (deleted #{})", old.id), "kept, for administrators");
        // The user list counts recovery codes in SQL.
        assert_eq!(db.get_user_by_name("JSmith").unwrap().unwrap().recovery_codes_left, 0);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

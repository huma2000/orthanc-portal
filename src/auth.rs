//! # auth.rs
//!
//! Everything related to *who is calling*:
//!
//! * password hashing with **Argon2** (CPU heavy, so it runs on a blocking thread);
//! * [`TokenStore`]: in-memory map of random tokens -> user id. It is used twice:
//!   - **sessions**: the `portal_session` cookie set after login;
//!   - **Weasis tokens**: short-lived bearer tokens placed in `weasis://` links;
//! * [`LoginThrottle`]: temporary lockout after repeated failed logins;
//! * guest sessions: people outside the building have no account, only a share link; entering
//!   its password sets a separate cookie checked by [`authenticate_share`];
//! * the [`AuthUser`] extractor: add `AuthUser(user): AuthUser` to a handler's
//!   arguments and the request is rejected with 401 unless a valid session exists.
//!
//! The user's *permissions* are re-read from the database on every request, so
//! disabling an account or changing its permissions takes effect immediately.

use crate::config::Bootstrap;
use crate::db::{Db, Share, User};
use crate::error::{AppError, AppResult};
use crate::permissions::{Permission, PermissionSet};
use crate::settings::{CookieSecure, Settings};
use crate::state::AppState;
use crate::util::{is_https, now_unix, random_token};
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::{header, request::Parts, HeaderMap};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Name of the session cookie.
pub const SESSION_COOKIE: &str = "portal_session";
/// Minimum length of a password.
pub const MIN_PASSWORD_LEN: usize = 10;
/// Longest password accepted (refuses absurd inputs before any hashing).
pub const MAX_PASSWORD_LEN: usize = 1024;
/// Most browser sessions one user may have at the same time; the oldest are dropped.
pub const MAX_SESSIONS_PER_USER: usize = 20;
/// Safety cap on Weasis tokens per user (normally a user holds one or two, see `issue_or_reuse`).
pub const MAX_WEASIS_TOKENS_PER_USER: usize = 50;
/// Password hashes / checks that may run at the same time. Argon2 deliberately uses
/// a lot of memory (~19 MB each): without a limit a flood of logins could exhaust it.
const MAX_PARALLEL_HASHING: usize = 4;
static HASH_GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(MAX_PARALLEL_HASHING);

// =========================================================== password hashing

pub fn validate_password(password: &str) -> AppResult<()> {
    let length = password.chars().count();
    if length < MIN_PASSWORD_LEN {
        return Err(AppError::BadRequest(format!("The password must have at least {MIN_PASSWORD_LEN} characters")));
    }
    if length > MAX_PASSWORD_LEN {
        return Err(AppError::BadRequest(format!("The password can have at most {MAX_PASSWORD_LEN} characters")));
    }
    Ok(())
}

/// Cheap shape check of a user name, done BEFORE any hashing, throttling or logging:
/// 1-64 letters, digits and `. _ @ -`. It stops absurdly long or odd names from being
/// stored in memory or in the audit log, and keeps `:` out of names so they can never
/// collide with the `ip:...` keys of the login throttle.
pub fn plausible_username(name: &str) -> bool {
    (1..=64).contains(&name.chars().count())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-'))
}

/// Synchronous Argon2 hashing with a fresh random salt. Output is a PHC string
/// (`$argon2id$v=19$...`) that contains the salt and the parameters.
fn hash_password_blocking(password: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(format!("password hashing failed: {e}")))
}

/// Hashes a password without blocking the async runtime.
pub async fn hash_password(password: String) -> AppResult<String> {
    let slot = HASH_GATE.acquire().await.map_err(|_| AppError::Internal("the hashing gate was closed".into()))?;
    // The permit goes with the job: a blocking task cannot be stopped, so if the request is dropped
    // meanwhile (the client went away), the hash still counts until it really ends.
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        hash_password_blocking(&password)
    })
    .await
    .map_err(|e| AppError::Internal(format!("hashing task failed: {e}")))?
}

/// A throw-away hash, verified when the username does not exist so that "unknown
/// user" and "wrong password" take the same time (no username enumeration).
static DUMMY_HASH: OnceLock<String> = OnceLock::new();

/// Checks a password. `stored_hash = None` means "no such user": a dummy
/// verification is still performed and the result is always `false`.
pub async fn verify_password(stored_hash: Option<String>, password: String) -> bool {
    let Ok(slot) = HASH_GATE.acquire().await else { return false };
    // The permit lives inside the job (see `hash_password`): without that, clients that start a
    // check and hang up at once would each leave a ~19 MB Argon2 job running, with no limit.
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let is_real = stored_hash.is_some();
        let hash = stored_hash.unwrap_or_else(|| {
            DUMMY_HASH.get_or_init(|| hash_password_blocking("dummy-password-for-timing").unwrap_or_default()).clone()
        });
        let verified = match PasswordHash::new(&hash) {
            Ok(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
            Err(_) => false,
        };
        verified && is_real
    })
    .await
    .unwrap_or(false)
}

// ================================================================ token store

/// One issued token.
struct TokenEntry {
    user_id: i64,
    /// Creation order (an ever-increasing counter). Used to find the OLDEST tokens of a
    /// user; the expiry time cannot do that, because it only has one-second resolution.
    seq: u64,
    /// Unix time after which the token is worthless.
    expires_at: i64,
}

/// Thread-safe `token -> user` map with expiry. Kept in memory on purpose:
/// restarting the portal logs everybody out, which is acceptable and simple.
#[derive(Clone, Default)]
pub struct TokenStore {
    inner: Arc<Mutex<HashMap<String, TokenEntry>>>,
    /// Source of the `seq` numbers.
    counter: Arc<AtomicU64>,
}

impl TokenStore {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, TokenEntry>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Creates a new random token for `user_id`, valid for `ttl_secs` seconds.
    /// A user can hold at most `max_per_user` tokens: beyond that the OLDEST ones are
    /// dropped, so repeated logins (or requests) can never grow the memory without limit.
    pub fn issue(&self, user_id: i64, ttl_secs: i64, max_per_user: usize) -> String {
        let token = random_token();
        let seq = self.counter.fetch_add(1, Ordering::Relaxed);
        let mut map = self.map();
        map.insert(token.clone(), TokenEntry { user_id, seq, expires_at: now_unix() + ttl_secs });

        let mut mine: Vec<(u64, String)> =
            map.iter().filter(|(_, e)| e.user_id == user_id).map(|(t, e)| (e.seq, t.clone())).collect();
        if mine.len() > max_per_user {
            mine.sort();
            for (_, oldest) in mine.iter().take(mine.len() - max_per_user) {
                map.remove(oldest);
            }
        }
        token
    }

    /// Like [`TokenStore::issue`], but hands out a token the user already has when
    /// it still has more than half of its lifetime left. Used for Weasis links: every
    /// "Open in Weasis" click would otherwise create one more token, and all of them
    /// grant exactly the same (read-only viewing) access anyway.
    pub fn issue_or_reuse(&self, user_id: i64, ttl_secs: i64, max_per_user: usize) -> String {
        {
            let map = self.map();
            let now = now_unix();
            let reusable = map
                .iter()
                .filter(|(_, e)| e.user_id == user_id && e.expires_at - now > ttl_secs / 2)
                .max_by_key(|(_, e)| e.expires_at);
            if let Some((token, _)) = reusable {
                return token.clone();
            }
        }
        self.issue(user_id, ttl_secs, max_per_user)
    }

    /// Returns the user the token belongs to, or `None` if unknown/expired.
    pub fn lookup(&self, token: &str) -> Option<i64> {
        let mut map = self.map();
        match map.get(token) {
            Some(entry) if entry.expires_at > now_unix() => Some(entry.user_id),
            Some(_) => {
                map.remove(token); // expired: forget it
                None
            }
            None => None,
        }
    }

    /// Invalidates a single token (logout).
    pub fn revoke(&self, token: &str) {
        self.map().remove(token);
    }

    /// Invalidates every token of a user (password change, account disabled/deleted).
    pub fn revoke_user(&self, user_id: i64) {
        self.map().retain(|_, e| e.user_id != user_id);
    }

    /// Invalidates every token of a user except `keep` (the session in use when a user
    /// changes their own password).
    pub fn revoke_user_except(&self, user_id: i64, keep: &str) {
        self.map().retain(|token, e| e.user_id != user_id || token == keep);
    }

    /// Drops expired tokens; called periodically from `main.rs`.
    pub fn purge_expired(&self) {
        let now = now_unix();
        self.map().retain(|_, e| e.expires_at > now);
    }
}

// ============================================================ login throttling

// The number of failures and the lockout duration are settings: see
// `Settings::login_max_failures` / `login_lockout_minutes` (Settings screen).

struct Attempts {
    failures: u32,
    locked_until: i64,
    last_failure: i64,
    /// Attempts started and not finished yet (a password being checked). They count towards the
    /// limit, so a burst of guesses sent at the same moment cannot all be checked before the first
    /// failures are recorded.
    in_flight: u32,
}

impl Attempts {
    fn new(now: i64) -> Self {
        Self { failures: 0, locked_until: 0, last_failure: now, in_flight: 0 }
    }

    /// Failures only count while they are recent: old typos are forgiven.
    fn forget_old_failures(&mut self, now: i64, lockout_secs: i64) {
        if now - self.last_failure > lockout_secs.max(900) {
            self.failures = 0;
        }
    }

    fn fail(&mut self, now: i64, max_failures: u32, lockout_secs: i64) {
        self.forget_old_failures(now, lockout_secs);
        self.failures += 1;
        self.last_failure = now;
        if self.failures >= max_failures {
            self.locked_until = now + lockout_secs;
            self.failures = 0; // a fresh series of attempts starts after the lockout
        }
    }

    /// Nothing worth keeping: no failure, no lock, nothing in progress.
    fn is_empty(&self, now: i64) -> bool {
        self.failures == 0 && self.locked_until <= now && self.in_flight == 0
    }
}

/// Most keys (user names, addresses, links) the throttle remembers at once. A flood of new
/// addresses cannot grow it further: they are refused until old entries expire.
const THROTTLE_MAX_KEYS: usize = 100_000;

/// Slows down password guessing. Keyed by lower-cased user name AND by client address
/// (`ip:<address>`, see [`ip_key`]), so one address cannot try thousands of different
/// names either.
#[derive(Clone, Default)]
pub struct LoginThrottle {
    inner: Arc<Mutex<HashMap<String, Attempts>>>,
}

fn locked_error(locked_until: i64, now: i64) -> AppError {
    let minutes = (locked_until - now + 59) / 60;
    AppError::TooManyRequests(format!("Too many failed attempts. Try again in {minutes} minute(s)."))
}

/// Makes room for a new key in a full map: drops what is no longer needed, then, if it is still
/// full, the tenth of the entries whose last failure is the oldest (never a lock, never a check
/// in progress). Refusing new keys instead would let a flood of addresses stop everybody else from
/// signing in. `false` only when every entry is locked or busy (the new key is then refused).
fn make_room(map: &mut HashMap<String, Attempts>, now: i64) -> bool {
    if map.len() < THROTTLE_MAX_KEYS {
        return true;
    }
    map.retain(|_, a| a.locked_until > now || a.in_flight > 0 || now - a.last_failure <= 900);
    if map.len() >= THROTTLE_MAX_KEYS {
        let mut idle: Vec<(i64, String)> = map
            .iter()
            .filter(|(_, a)| a.locked_until <= now && a.in_flight == 0)
            .map(|(k, a)| (a.last_failure, k.clone()))
            .collect();
        idle.sort_unstable();
        for (_, key) in idle.into_iter().take(THROTTLE_MAX_KEYS / 10) {
            map.remove(&key);
        }
    }
    map.len() < THROTTLE_MAX_KEYS
}

impl LoginThrottle {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Attempts>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Fails with 429 while the username is locked out.
    pub fn check(&self, username: &str) -> AppResult<()> {
        let now = now_unix();
        if let Some(a) = self.map().get(&username.to_lowercase()) {
            if a.locked_until > now {
                return Err(locked_error(a.locked_until, now));
            }
        }
        Ok(())
    }

    /// Starts checking a password for these keys, each with its own limit (`(key, max failures)`).
    /// Refused while one of them is locked, or while its recent failures plus the checks already
    /// running reach its limit. The check and the reservation are one step, so guesses sent all at
    /// once are held to the limit too. The [`Attempt`] ends with `failed()` or `succeeded()`; one
    /// dropped on the way (the client hung up during the check) counts as a failure.
    pub fn begin(&self, keys: &[(&str, u32)], lockout_secs: i64) -> AppResult<Attempt> {
        let now = now_unix();
        let keys: Vec<(String, u32)> = keys.iter().map(|(k, max)| (k.to_lowercase(), *max)).collect();
        let mut map = self.map();
        for (key, max) in &keys {
            let Some(entry) = map.get_mut(key) else { continue };
            if entry.locked_until > now {
                return Err(locked_error(entry.locked_until, now));
            }
            entry.forget_old_failures(now, lockout_secs);
            if entry.failures + entry.in_flight >= (*max).max(1) {
                return Err(AppError::TooManyRequests(
                    "Too many attempts at the same time. Try again in a moment.".into(),
                ));
            }
        }
        for (key, _) in &keys {
            if !map.contains_key(key) && !make_room(&mut map, now) {
                return Err(AppError::TooManyRequests("The portal is busy. Try again in a few minutes.".into()));
            }
        }
        for (key, _) in &keys {
            map.entry(key.clone()).or_insert_with(|| Attempts::new(now)).in_flight += 1;
        }
        drop(map);
        Ok(Attempt { throttle: self.clone(), keys, lockout_secs, finished: false })
    }

    /// Counts a failed login; after `max_failures` in a row the account is locked
    /// for `lockout_secs` seconds (both values come from the settings).
    pub fn record_failure(&self, username: &str, max_failures: u32, lockout_secs: i64) {
        let now = now_unix();
        let key = username.to_lowercase();
        let mut map = self.map();
        if !map.contains_key(&key) && !make_room(&mut map, now) {
            return; // full of other recent keys: a new one is refused by `begin` anyway
        }
        map.entry(key).or_insert_with(|| Attempts::new(now)).fail(now, max_failures, lockout_secs);
    }

    /// Forgets old records so random usernames cannot grow the map forever.
    pub fn purge_old(&self) {
        let now = now_unix();
        let cutoff = now - 3600;
        self.map().retain(|_, a| a.last_failure > cutoff || a.locked_until > now || a.in_flight > 0);
    }
}

/// A password check in progress, reserved by [`LoginThrottle::begin`].
pub struct Attempt {
    throttle: LoginThrottle,
    /// The keys and their limits.
    keys: Vec<(String, u32)>,
    lockout_secs: i64,
    finished: bool,
}

impl Attempt {
    /// The password was wrong: a failure for every key.
    pub fn failed(mut self) {
        self.finish(None);
    }

    /// The password was right: the reservation ends, and the keys of `clear` forget their failures
    /// (the account or the link; not the address, which other people may share).
    pub fn succeeded(mut self, clear: &[&str]) {
        self.finish(Some(clear));
    }

    fn finish(&mut self, success: Option<&[&str]>) {
        if self.finished {
            return;
        }
        self.finished = true;
        let now = now_unix();
        let mut map = self.throttle.map();
        for (key, max) in &self.keys {
            let Some(entry) = map.get_mut(key) else { continue };
            entry.in_flight = entry.in_flight.saturating_sub(1);
            match success {
                None => entry.fail(now, *max, self.lockout_secs),
                Some(clear) if clear.iter().any(|c| c.eq_ignore_ascii_case(key)) => entry.failures = 0,
                Some(_) => {}
            }
            if entry.is_empty(now) {
                map.remove(key);
            }
        }
    }
}

impl Drop for Attempt {
    /// Dropped without an answer (the request was cancelled during the check): a failure, so
    /// hanging up does not give free guesses.
    fn drop(&mut self) {
        self.finish(None);
    }
}

/// Throttle key of a client address. User names cannot contain `:` (see
/// [`plausible_username`]), so these keys never collide with user names. An IPv6 address counts
/// by its /64 network (what one customer usually gets): otherwise each of its 2^64 addresses
/// would be a new key with a fresh count.
pub fn ip_key(ip: &str) -> String {
    match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => format!("ip:{v4}"),
            None => {
                let s = v6.segments();
                format!("ip:{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
        _ => format!("ip:{ip}"),
    }
}

// ===================================================================== cookies

/// Finds one cookie by name in the request's `Cookie` header(s).
pub fn read_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|raw| raw.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

/// Should the cookie carry the `Secure` flag for THIS request? (see [`CookieSecure`])
pub fn cookie_secure(settings: &Settings, headers: &HeaderMap) -> bool {
    match settings.cookie_secure {
        CookieSecure::Always => true,
        CookieSecure::Never => false,
        CookieSecure::Auto => is_https(headers),
    }
}

/// Builds the `Set-Cookie` value for a new session.
///  * `HttpOnly`  -> JavaScript cannot read the cookie (limits XSS damage)
///  * `SameSite=Lax` -> not sent on cross-site POSTs (CSRF protection)
pub fn session_cookie(token: &str, max_age_secs: u64, secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{}",
        if secure { "; Secure" } else { "" }
    )
}

/// `Set-Cookie` value that deletes the session cookie in the browser.
pub fn clear_session_cookie(secure: bool) -> String {
    session_cookie("", 0, secure)
}

// ============================================================ where a request comes from

/// Does the request carry the headers that Cloudflare adds to everything it forwards?
/// A browser or Weasis on the intranet never sends them, and a visitor from the internet
/// cannot remove them: Cloudflare sets them on its way in. The intranet listener uses this
/// to refuse anything that reached it through the tunnel by mistake.
pub fn is_cloudflare_request(headers: &HeaderMap) -> bool {
    headers.contains_key("cf-connecting-ip")
        || headers.contains_key("cf-ray")
        || headers
            .get("cdn-loop")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.to_ascii_lowercase().contains("cloudflare"))
            .unwrap_or(false)
}

/// Best-effort client address for the audit log and the throttles: the real visitor
/// address given by Cloudflare when present, otherwise the TCP peer.
pub fn client_ip(headers: &HeaderMap, peer: std::net::SocketAddr) -> String {
    // The header is believed only from where a tunnel connector runs (this machine, or a private
    // network such as Docker's): anybody reaching the internet listener directly could otherwise
    // send any address, and get a fresh throttle count (and a new throttle entry) with each one.
    if !is_private_peer(peer.ip()) {
        return peer.ip().to_string();
    }
    headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<std::net::IpAddr>().ok())
        .unwrap_or_else(|| peer.ip())
        .to_string()
}

/// Loopback or a private network (RFC 1918, IPv6 unique-local and link-local).
fn is_private_peer(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_private_peer(std::net::IpAddr::V4(v4)),
            None => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
        },
    }
}

// ============================================================ request guards (staff)

/// Loads the user behind a token and checks the account is still enabled.
fn active_user(state: &AppState, user_id: i64) -> AppResult<User> {
    let user = state.db.get_user(user_id)?.ok_or(AppError::Unauthorized)?;
    if !user.active {
        return Err(AppError::Unauthorized);
    }
    Ok(user)
}

/// Extractor for "a logged-in user" (staff, on the intranet). Usage: `AuthUser(user): AuthUser`.
/// It only proves WHO the caller is; handlers still call `user.require(...)`
/// to check WHAT the caller may do.
pub struct AuthUser(pub User);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let token = read_cookie(&parts.headers, SESSION_COOKIE).ok_or(AppError::Unauthorized)?;
        let user_id = state.sessions.lookup(&token).ok_or(AppError::Unauthorized)?;
        Ok(AuthUser(active_user(state, user_id)?))
    }
}

/// Authentication of STAFF for everything the viewers read through the portal:
/// `/dicom-web/*`, `/wado` and `/ohif/*`.
///
/// * **Weasis** is a separate program without our cookie, so it sends
///   `Authorization: Bearer <token>` with the token from its `weasis://` link.
/// * **OHIF** runs inside a browser tab of the portal, so the normal session
///   cookie is sent automatically.
///
/// The user must hold the `visualize` permission.
pub fn authenticate_viewer(state: &AppState, headers: &HeaderMap) -> AppResult<User> {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_string());

    let user_id = if let Some(token) = bearer {
        state.weasis_tokens.lookup(&token).ok_or(AppError::Unauthorized)?
    } else if let Some(cookie) = read_cookie(headers, SESSION_COOKIE) {
        state.sessions.lookup(&cookie).ok_or(AppError::Unauthorized)?
    } else {
        return Err(AppError::Unauthorized);
    };

    let user = active_user(state, user_id)?;
    user.require(Permission::Visualize)?;
    Ok(user)
}

// ============================================================ request guards (guests)

/// Name of the cookie an outside guest receives once the password of a share link was entered
/// correctly. Separate from the staff cookie: the two worlds never mix.
pub const SHARE_COOKIE: &str = "share_session";

/// `Set-Cookie` value for a guest session. Same protections as the staff cookie.
pub fn share_cookie(token: &str, max_age_secs: u64, secure: bool) -> String {
    format!(
        "{SHARE_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{}",
        if secure { "; Secure" } else { "" }
    )
}

/// `Set-Cookie` value that ends a guest session in the browser.
pub fn clear_share_cookie(secure: bool) -> String {
    share_cookie("", 0, secure)
}

/// Name of the cookie of somebody outside who entered the password of an UPLOAD link (a separate
/// cookie and a separate store: an upload session never opens anything of a shared study).
pub const UPLOAD_COOKIE: &str = "upload_session";

/// `Set-Cookie` value of an upload session (`max_age_secs` 0 = end it).
pub fn upload_cookie(token: &str, max_age_secs: u64, secure: bool) -> String {
    format!(
        "{UPLOAD_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{}",
        if secure { "; Secure" } else { "" }
    )
}

/// Authentication of an outside GUEST: the cookie set when the password was entered correctly.
/// Returns the invitation if it is still usable (not revoked, not expired). Every request is
/// checked against the database, so revoking a link or its expiry takes effect at once.
pub fn authenticate_share(state: &AppState, headers: &HeaderMap) -> AppResult<Share> {
    let cookie = read_cookie(headers, SHARE_COOKIE).ok_or(AppError::Unauthorized)?;
    let share_id = state.share_sessions.lookup(&cookie).ok_or(AppError::Unauthorized)?;
    let share = state.db.get_share(share_id)?.ok_or(AppError::Unauthorized)?;
    if share.revoked_at.is_some() || share.copies_deleted {
        return Err(AppError::Gone("This link is no longer available.".into()));
    }
    if !share.is_active(now_unix()) {
        return Err(AppError::Gone("This link has expired.".into()));
    }
    Ok(share)
}

// ============================================================ first start-up

/// Creates the first administrator when the user table is empty.
/// With no `ADMIN_PASSWORD` configured, a random one is generated and printed
/// ONCE in the log - change it after the first login.
pub async fn ensure_initial_admin(db: &Db, boot: &Bootstrap) -> AppResult<()> {
    if db.count_users()? > 0 {
        return Ok(());
    }
    let (password, generated) = match &boot.admin_password {
        Some(p) => (p.clone(), false),
        None => (random_token()[..16].to_string(), true),
    };
    if !plausible_username(&boot.admin_username) {
        return Err(AppError::BadRequest(
            "ADMIN_USERNAME may only contain letters, digits and . _ @ - (max 64 characters)".into(),
        ));
    }
    validate_password(&password)?;
    let hash = hash_password(password.clone()).await?;
    db.create_user(&boot.admin_username, &hash, &PermissionSet::from_slice(&Permission::ALL), "administrator")?;
    if generated {
        tracing::warn!("==========================================================");
        tracing::warn!(" First start: administrator account created");
        tracing::warn!("   username: {}", boot.admin_username);
        tracing::warn!("   password: {password}   (shown only once)");
        tracing::warn!("==========================================================");
    } else {
        tracing::info!("Administrator '{}' created from ADMIN_PASSWORD", boot.admin_username);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guesses sent all at once are held to the limit, and an abandoned check counts as a failure.
    #[test]
    fn attempts_are_reserved_before_the_check() {
        let throttle = LoginThrottle::default();
        let first = throttle.begin(&[("alice", 2)], 60).unwrap();
        let second = throttle.begin(&[("alice", 2)], 60).unwrap();
        assert!(throttle.begin(&[("alice", 2)], 60).is_err(), "two checks running: the limit is reached");
        drop(first); // the client hung up: a failure
        second.failed();
        assert!(throttle.check("alice").is_err(), "two failures: locked");
        // A right password clears the account's failures, not the address's.
        let ok = throttle.begin(&[("ip:10.0.0.1", 5), ("bob", 5)], 60).unwrap();
        throttle.record_failure("bob", 5, 60);
        ok.succeeded(&["bob"]);
        assert!(!throttle.map().contains_key("bob"));
    }

    /// A map filled with recent failures of many addresses still takes a new key (the oldest idle
    /// entries go), and a lock is never dropped to make room.
    #[test]
    fn a_full_throttle_still_lets_people_in() {
        let throttle = LoginThrottle::default();
        throttle.record_failure("locked", 1, 600);
        for i in 0..THROTTLE_MAX_KEYS {
            throttle.record_failure(&format!("ip:10.{}.{}.{}", i >> 16, (i >> 8) & 255, i & 255), 99, 600);
        }
        let attempt = throttle.begin(&[("staff-member", 5)], 600).expect("room is made");
        attempt.succeeded(&["staff-member"]);
        assert!(throttle.check("locked").is_err(), "the lock survived");
        assert!(throttle.map().len() < THROTTLE_MAX_KEYS);
    }

    /// The Cloudflare header is only believed from a private network; IPv6 counts per /64.
    #[test]
    fn client_addresses() {
        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", "203.0.113.7".parse().unwrap());
        assert_eq!(client_ip(&headers, "172.18.0.5:5000".parse().unwrap()), "203.0.113.7");
        assert_eq!(client_ip(&headers, "198.51.100.1:5000".parse().unwrap()), "198.51.100.1", "spoofed");
        headers.insert("cf-connecting-ip", "not an address".parse().unwrap());
        assert_eq!(client_ip(&headers, "127.0.0.1:5000".parse().unwrap()), "127.0.0.1");
        assert_eq!(ip_key("2001:db8:1:2:aaaa::1"), ip_key("2001:db8:1:2:bbbb::9"));
        assert_eq!(ip_key("::ffff:10.0.0.1"), "ip:10.0.0.1");
    }

    /// Changing one's own password keeps the session in use and ends all the others.
    #[test]
    fn revoke_user_except_keeps_only_the_current_session() {
        let store = TokenStore::default();
        let (current, other, someone_else) =
            (store.issue(1, 600, 20), store.issue(1, 600, 20), store.issue(2, 600, 20));
        store.revoke_user_except(1, &current);
        assert_eq!(store.lookup(&current), Some(1));
        assert_eq!(store.lookup(&other), None);
        assert_eq!(store.lookup(&someone_else), Some(2));
    }
}

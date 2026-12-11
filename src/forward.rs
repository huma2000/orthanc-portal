//! # forward.rs
//!
//! **Auto-forward**: studies that arrive in Orthanc and match a rule (Settings > Auto-forward) are
//! sent on automatically: "every CT from the scanner goes to the reporting workstation too", and/or
//! announced by email: "tell the radiologist when a CT from Riverside arrives, or one labelled urgent".
//!
//! How it works: every 15 seconds the portal reads Orthanc's list of changes (`GET /changes`) from
//! where it stopped last time (the position is kept in the database, so a restart misses nothing and
//! repeats nothing). A study is looked at when Orthanc says it is **stable** (no new image for a
//! while, Orthanc's `StableAge`): it is complete by then. Each matching rule starts an ordinary
//! transfer, shown on the Transfers page as sent by "auto: <rule>", and written in the audit log.
//! A rule with addresses to notify emails them, once per study (a study that becomes stable again
//! is not announced twice). The email never names the patient.
//!
//! **Several Orthanc servers**: each server's list of changes is read, with its own position. A
//! rule watches the servers it names (all of them when it names none). A study is sent by the
//! server it arrived on, to one of that server's destinations; a rule whose target is
//! `server:<key>` copies the study to that other Orthanc server instead (`routes/copy.rs`).
//!
//! Switching the feature on starts from the CURRENT end of the list: studies that arrived while it
//! was off are not sent all at once. A study that gets more images later becomes stable again and is
//! sent again, as Orthanc's own routing scripts do (the destination stores each image once).

use crate::error::AppError;
use crate::mailer::{self, RuleNotice};
use crate::orthanc::OrthancClient;
use crate::routes::send::{find_destination, start_send};
use crate::servers::{compound, ResourceRef, ServerInfo};
use crate::settings::{ForwardRule, MAIN_SERVER};
use crate::state::AppState;
use crate::util::{is_valid_orthanc_id, now_unix};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

/// Where the portal stopped reading Orthanc's changes ("" = start from the end next time): the
/// default server's under its original name, the others' under `forward_seq:<key>`.
const SEQ_KEY: &str = "forward_seq";

fn seq_key(server: &str) -> String {
    if server == MAIN_SERVER {
        SEQ_KEY.to_string()
    } else {
        format!("{SEQ_KEY}:{server}")
    }
}
/// Changes read per question to Orthanc, and questions per round at most.
const BATCH: u64 = 200;
const BATCHES_PER_ROUND: usize = 10;

/// What Settings > Auto-forward shows about the last rounds.
#[derive(Default)]
struct Status {
    last_check: Option<i64>,
    last_error: Option<String>,
    forwarded: u64,
    last_forward: Option<Value>,
    notified: u64,
    /// When each server's changes were last read, by key.
    checks: BTreeMap<String, i64>,
}

static STATUS: Mutex<Status> = Mutex::new(Status {
    last_check: None,
    last_error: None,
    forwarded: 0,
    last_forward: None,
    notified: 0,
    checks: BTreeMap::new(),
});

fn status_lock() -> std::sync::MutexGuard<'static, Status> {
    STATUS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The state of the forwarding, for the Settings screen.
pub fn status() -> Value {
    let s = status_lock();
    json!({
        "last_check": s.last_check,
        "last_error": s.last_error,
        "forwarded": s.forwarded,
        "last_forward": s.last_forward,
        "notified": s.notified,
        "checks": s.checks,
    })
}

/// Runs for as long as the program does (started by main.rs).
pub async fn run(state: AppState) {
    let mut tick = tokio::time::interval(Duration::from_secs(15));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let settings = state.settings.get();
        let rules: Vec<ForwardRule> = settings.forward_rules.iter().filter(|r| r.enabled).cloned().collect();
        if !settings.forward_enabled || rules.is_empty() {
            // Off: forget the positions, so switching it on later starts from that moment.
            for server in settings.servers() {
                forget_position(&state, &server.key);
            }
            continue;
        }
        let mut errors = Vec::new();
        for (server, orthanc) in state.orthancs.all_enabled() {
            let watching: Vec<ForwardRule> =
                rules.iter().filter(|r| r.servers.is_empty() || r.servers.contains(&server.key)).cloned().collect();
            if watching.is_empty() {
                // No rule watches it: a rule added later starts from that moment.
                forget_position(&state, &server.key);
                continue;
            }
            match round(&state, &server, &orthanc, &watching).await {
                Ok(()) => {
                    status_lock().checks.insert(server.key.clone(), now_unix());
                }
                Err(e) => errors.push(format!("{}: {e}", server.label)),
            }
        }
        let mut s = status_lock();
        s.last_check = Some(now_unix());
        s.last_error = (!errors.is_empty()).then(|| errors.join(" · "));
    }
}

fn forget_position(state: &AppState, server: &str) {
    let key = seq_key(server);
    if matches!(state.db.get_value(&key), Ok(Some(seq)) if !seq.is_empty()) {
        let _ = state.db.set_value(&key, "");
    }
}

/// One round on one server: reads its new changes and forwards the stable studies that match.
async fn round(
    state: &AppState,
    server: &ServerInfo,
    orthanc: &OrthancClient,
    rules: &[ForwardRule],
) -> Result<(), AppError> {
    let key = seq_key(&server.key);
    let stored = state.db.get_value(&key)?.unwrap_or_default();
    let Ok(mut since) = stored.parse::<u64>() else {
        // First round after switching on: start at the current end of the list.
        let last = orthanc.get_json("/changes?last").await?;
        let seq = last["Last"].as_u64().unwrap_or(0);
        state.db.set_value(&key, &seq.to_string())?;
        return Ok(());
    };
    for _ in 0..BATCHES_PER_ROUND {
        let page = orthanc.get_json(&format!("/changes?since={since}&limit={BATCH}")).await?;
        let changes: &[Value] = page["Changes"].as_array().map(Vec::as_slice).unwrap_or_default();
        for change in changes {
            if change["ChangeType"].as_str() == Some("StableStudy") {
                if let Some(id) = change["ID"].as_str().filter(|id| is_valid_orthanc_id(id)) {
                    forward_study(state, server, orthanc, rules, id).await;
                }
            }
        }
        let last = page["Last"].as_u64().unwrap_or(since);
        if last > since {
            since = last;
            state.db.set_value(&key, &since.to_string())?;
        }
        if page["Done"].as_bool().unwrap_or(true) || changes.is_empty() {
            break;
        }
    }
    Ok(())
}

/// What the rules look at in a study.
#[derive(Debug, Default)]
pub struct StudyFacts {
    pub modalities: Vec<String>,
    pub institution: String,
    pub description: String,
    /// The AE title of the system that sent it to Orthanc (empty when unknown).
    pub calling_aet: String,
    pub labels: Vec<String>,
    // For the emails only.
    pub date: String,
    pub accession: String,
    pub uid: String,
}

async fn facts(orthanc: &OrthancClient, id: &str, need_aet: bool) -> Result<StudyFacts, AppError> {
    // The study with its modalities (a tag Orthanc computes): one small answer, instead of the list
    // of its series with the ID of every image (thousands for a CT) only to read "CT".
    let study = orthanc.get_json(&format!("/studies/{id}?requested-tags=ModalitiesInStudy")).await?;
    let mut modalities: Vec<String> = study["RequestedTags"]["ModalitiesInStudy"]
        .as_str()
        .unwrap_or_default()
        .split('\\')
        .map(|m| m.trim().to_uppercase())
        .filter(|m| !m.is_empty())
        .collect();
    if modalities.is_empty() {
        // Not given (an older Orthanc): read from the series, as before.
        let series = orthanc.get_json(&format!("/studies/{id}/series")).await?;
        modalities = series
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|s| s["MainDicomTags"]["Modality"].as_str())
            .map(|m| m.trim().to_uppercase())
            .filter(|m| !m.is_empty())
            .collect();
    }
    modalities.sort();
    modalities.dedup();
    let mut calling_aet = String::new();
    if need_aet {
        // One image of the study: the first of the first series that has one (one series' list).
        let mut instance = None;
        for series in study["Series"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(Value::as_str)
        {
            if !is_valid_orthanc_id(series) {
                continue;
            }
            let listed = orthanc.get_json(&format!("/series/{series}")).await?;
            instance = listed["Instances"].as_array().and_then(|i| i.first()).and_then(Value::as_str).map(String::from);
            if instance.is_some() {
                break;
            }
        }
        if let Some(instance) = instance.filter(|i| is_valid_orthanc_id(i)) {
            calling_aet = orthanc
                .get_text(&format!("/instances/{instance}/metadata/RemoteAET"))
                .await
                .unwrap_or_default()
                .trim()
                .to_string();
        }
    }
    let tag = |name: &str| study["MainDicomTags"][name].as_str().unwrap_or_default().to_string();
    Ok(StudyFacts {
        modalities,
        institution: tag("InstitutionName"),
        description: tag("StudyDescription"),
        calling_aet,
        labels: study["Labels"]
            .as_array()
            .map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        date: tag("StudyDate"),
        accession: tag("AccessionNumber"),
        uid: tag("StudyInstanceUID"),
    })
}

/// Does `text` match a pattern with `*` (anything) and `?` (one character)? Case does not matter.
fn wildcard(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) =
        (pattern.to_uppercase().chars().collect(), text.trim().to_uppercase().chars().collect());
    // Classic two-pointer match with backtracking on the last `*`.
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// Does the study match the rule? Every condition that is filled in must hold.
pub fn matches(rule: &ForwardRule, study: &StudyFacts) -> bool {
    let wanted: Vec<String> = rule
        .modalities
        .iter()
        .flat_map(|m| if m == "RX" { vec!["CR".to_string(), "DX".to_string()] } else { vec![m.clone()] })
        .collect();
    let contains = |haystack: &str, needle: &str| haystack.to_lowercase().contains(&needle.to_lowercase());
    (wanted.is_empty() || study.modalities.iter().any(|m| wanted.contains(m)))
        && (rule.calling_aet.is_empty() || wildcard(&rule.calling_aet, &study.calling_aet))
        && (rule.institution.is_empty() || contains(&study.institution, &rule.institution))
        && (rule.description.is_empty() || contains(&study.description, &rule.description))
        && (rule.labels.is_empty() || study.labels.iter().any(|l| rule.labels.contains(l)))
}

async fn forward_study(
    state: &AppState,
    server: &ServerInfo,
    orthanc: &OrthancClient,
    rules: &[ForwardRule],
    id: &str,
) {
    // The sender is one more question to Orthanc: only when a rule looks at it or tells it.
    let need_aet = rules.iter().any(|r| !r.calling_aet.is_empty() || !r.notify.is_empty());
    // The study as the portal writes it: `key:id` on the other servers.
    let full_id = compound(&server.key, id);
    let id = full_id.as_str();
    let plain = full_id.rsplit(':').next().unwrap_or_default().to_string();
    let study = match facts(orthanc, &plain, need_aet).await {
        Ok(study) => study,
        Err(AppError::NotFound) => return, // deleted meanwhile
        Err(e) => {
            tracing::warn!("auto-forward: study {id} could not be read: {e}");
            return;
        }
    };
    // An anonymized copy made for a share link is temporary (deleted with the link, on this server
    // only): never sent anywhere, never announced. Known by its label, or (if the label could not
    // be put) by the link that owns it.
    let shared_copy = study.labels.iter().any(|l| l == crate::routes::shares::ANONYMIZED_LABEL)
        || state.db.is_share_copy(id).unwrap_or(false);
    if shared_copy {
        return;
    }
    for rule in rules.iter().filter(|r| matches(r, &study)) {
        if !rule.notify.is_empty() {
            notify(state, rule, id, &study, server);
        }
        if rule.target.is_empty() {
            continue; // a rule that only notifies
        }
        let who = format!("auto: {}", rule.name);
        let outcome = async {
            match rule.target.strip_prefix("server:") {
                // Copied to another Orthanc server.
                Some(key) if key == server.key => {
                    Err(AppError::BadRequest("the study is already on that server".into()))
                }
                Some(key) => {
                    let target = state.orthancs.stored(key)?;
                    let study = ResourceRef { server: server.key.clone(), id: plain.clone() };
                    match crate::routes::copy::try_slot() {
                        Ok(slot) => {
                            let (transfer, _) = crate::routes::copy::start_copy(
                                state,
                                &who,
                                orthanc.clone(),
                                study,
                                key,
                                target,
                                false,
                                slot,
                            )
                            .await?;
                            Ok((transfer, format!("copy #{transfer}")))
                        }
                        // Every copy slot is taken: the study waits for one in the background (the
                        // rounds go on; the position in Orthanc's changes is already past it, so
                        // refusing here would drop it for good).
                        Err(_) => {
                            queue_copy(state, &who, orthanc, study, key, target);
                            Ok((0, "copy waiting for a free slot".into()))
                        }
                    }
                }
                // Sent by its server, to one of its destinations.
                None => {
                    let node = find_destination(state, orthanc, &server.key, &rule.target).await?;
                    start_send(state, &who, None, &node, id).await
                }
            }
        }
        .await;
        match outcome {
            Ok((_, job)) => {
                let mut s = status_lock();
                s.forwarded += 1;
                s.last_forward = Some(json!({ "ts": now_unix(), "rule": rule.name, "study": id, "job": job }));
            }
            Err(e) => {
                tracing::warn!("auto-forward '{}': study {id} could not be sent to {}: {e}", rule.name, rule.target);
                state.db.audit(&who, "auto_forward_failed", &format!("{id} -> {}: {e}", rule.target));
            }
        }
    }
}

/// How long a copy started by a rule may wait for a free copy slot.
const COPY_WAIT: Duration = Duration::from_secs(3600);

/// Starts a rule's copy once a copy slot is free (see [`crate::routes::copy::wait_slot`]).
fn queue_copy(
    state: &AppState,
    who: &str,
    orthanc: &OrthancClient,
    study: ResourceRef,
    key: &str,
    target: OrthancClient,
) {
    let (state, who, orthanc, key) = (state.clone(), who.to_string(), orthanc.clone(), key.to_string());
    tokio::spawn(async move {
        let label = study.compound();
        let outcome = match tokio::time::timeout(COPY_WAIT, crate::routes::copy::wait_slot()).await {
            Ok(Some(slot)) => crate::routes::copy::start_copy(&state, &who, orthanc, study, &key, target, false, slot)
                .await
                .map(|_| ()),
            _ => Err(AppError::TooManyRequests("no copy slot became free within an hour".into())),
        };
        if let Err(e) = outcome {
            tracing::warn!("{who}: study {label} could not be copied to {key}: {e}");
            state.db.audit(&who, "auto_forward_failed", &format!("{label} -> server:{key}: {e}"));
        }
    });
}

/// Emails the rule's addresses about the study, once per study and rule, in the background (the
/// rounds never wait for the mail server). Written in the audit log either way.
fn notify(state: &AppState, rule: &ForwardRule, id: &str, study: &StudyFacts, server: &ServerInfo) {
    let who = format!("auto: {}", rule.name);
    match state.db.first_rule_notice(&rule.name, id, now_unix()) {
        Ok(true) => {}
        Ok(false) => return, // already announced
        Err(e) => {
            tracing::warn!("auto-forward '{}': {e}", rule.name);
            return;
        }
    }
    let settings = state.settings.get();
    let base = settings.public_base_url.trim_end_matches('/');
    // The UID comes from the file that was sent in: only a real one (digits and dots) goes in the
    // link, so a crafted file cannot put another address or text into the email.
    let real_uid =
        !study.uid.is_empty() && study.uid.len() <= 64 && study.uid.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let link = (!base.is_empty() && real_uid).then(|| format!("{base}/?study_uid={}", study.uid));
    let (subject, body) = RuleNotice {
        portal: &settings.portal_name,
        rule: &rule.name,
        modalities: &study.modalities,
        institution: &study.institution,
        description: &study.description,
        date: &study.date,
        accession: &study.accession,
        calling_aet: &study.calling_aet,
        labels: &study.labels,
        link,
        lang: settings.language,
        date_format: settings.date_format,
        // Named only when there are several servers.
        server: if !settings.orthanc_servers.is_empty() { server.label.as_str() } else { "" },
    }
    .email();
    let (state, to, id) = (state.clone(), rule.notify.clone(), id.to_string());
    tokio::spawn(async move {
        let outcome = match mailer::parse_recipients(&to) {
            Ok(mailboxes) => mailer::send(&settings, mailboxes, &subject, &body).await,
            Err(e) => Err(e),
        };
        match outcome {
            Ok(()) => {
                status_lock().notified += 1;
                state.db.audit(&who, "auto_notified", &format!("{id} -> {to}"));
            }
            Err(e) => {
                tracing::warn!("{who}: the email about study {id} could not be sent: {e}");
                state.db.audit(&who, "auto_notify_failed", &format!("{id} -> {to}: {e}"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> ForwardRule {
        ForwardRule {
            name: "CT to reporting".into(),
            enabled: true,
            modalities: vec![],
            calling_aet: String::new(),
            institution: String::new(),
            description: String::new(),
            labels: vec![],
            target: "ris".into(),
            notify: String::new(),
            servers: vec![],
        }
    }

    #[test]
    fn empty_conditions_match_everything() {
        assert!(matches(&rule(), &StudyFacts::default()));
    }

    #[test]
    fn every_condition_filled_in_must_hold() {
        let study = StudyFacts {
            modalities: vec!["CT".into(), "SR".into()],
            institution: "Riverside Vets".into(),
            description: "CT CHEST".into(),
            calling_aet: "SCANNER1".into(),
            labels: vec!["urgent".into()],
            ..Default::default()
        };
        let with = |f: fn(&mut ForwardRule)| {
            let mut r = rule();
            f(&mut r);
            matches(&r, &study)
        };
        assert!(with(|r| r.modalities = vec!["MR".into(), "CT".into()]));
        assert!(!with(|r| r.modalities = vec!["MR".into()]));
        assert!(with(|r| r.calling_aet = "scan*".into()));
        assert!(with(|r| r.calling_aet = "SCANNER?".into()));
        assert!(!with(|r| r.calling_aet = "MRI*".into()));
        assert!(with(|r| r.institution = "riverside".into()));
        assert!(!with(|r| r.institution = "hillside".into()));
        assert!(with(|r| r.description = "chest".into()));
        assert!(!with(|r| {
            r.modalities = vec!["CT".into()];
            r.description = "knee".into();
        }));
        assert!(with(|r| r.labels = vec!["teaching".into(), "urgent".into()]));
        assert!(!with(|r| r.labels = vec!["teaching".into()]));
    }

    #[test]
    fn rx_means_both_xray_codes() {
        let mut r = rule();
        r.modalities = vec!["RX".into()];
        assert!(matches(&r, &StudyFacts { modalities: vec!["DX".into()], ..Default::default() }));
        assert!(!matches(&r, &StudyFacts { modalities: vec!["CT".into()], ..Default::default() }));
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*", ""));
        assert!(wildcard("A*C", "abc") && wildcard("A*C", "AC") && !wildcard("A*C", "ABD"));
        assert!(wildcard("??", "AB") && !wildcard("??", "ABC"));
        assert!(!wildcard("SCANNER", "") && wildcard("SCANNER", " scanner "));
    }
}

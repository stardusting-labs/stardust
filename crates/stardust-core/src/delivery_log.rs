use crate::api::Severity;
use crate::sink::{Alert, Sink, SinkError, WebhookSink};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use uuid::Uuid;

pub const MAX_ATTEMPTS: u32 = 5;
pub const MAX_NON_ALERT_RECORDS: usize = 512;
const FILE_VERSION: u32 = 3;
const MIN_FILE_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_seconds: i64,
    pub cap_seconds: i64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: MAX_ATTEMPTS,
            base_seconds: 60,
            cap_seconds: 30 * 60,
        }
    }
}

impl RetryPolicy {
    pub fn once() -> Self {
        Self {
            max_attempts: 1,
            base_seconds: 0,
            cap_seconds: 0,
        }
    }

    pub fn delay_after(&self, attempted: u32) -> Option<Duration> {
        if attempted == 0 || attempted >= self.max_attempts {
            return None;
        }
        let shift = (attempted - 1).min(30);
        let factor = 1_i64.checked_shl(shift).unwrap_or(i64::MAX);
        let seconds = self
            .base_seconds
            .saturating_mul(factor)
            .clamp(0, self.cap_seconds.max(0));
        Some(Duration::seconds(seconds))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryResult {
    InFlight,
    Delivered,
    RetryScheduled,
    Failed,
    Refused,
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryKind {
    Alert,
    Test,
    State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryReason {
    ConnectionOrTimeout,
    RateLimited,
    Server,
    Rejected,
    Gone,
    Blocked,
    NotReady,
    NeedsConsent,
    QuietHours,
    DoNotDisturb,
    HourlyLimit,
    PerCheckLimit,
    RetryExhausted,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryRecord {
    pub id: String,
    pub destination_id: String,
    #[serde(default)]
    pub destination_generation: String,
    pub kind: DeliveryKind,
    pub attempt: u32,
    pub result: DeliveryResult,
    pub reason: Option<DeliveryReason>,
    pub at: DateTime<Utc>,
    pub next_attempt_at: Option<DateTime<Utc>>,
    pub status: Option<u16>,
    pub severity: Option<Severity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Begin {
    Send { id: String, attempt: u32 },
    Wait { until: Option<DateTime<Utc>> },
    Skip,
}

#[derive(Clone)]
pub struct DeliveryLog {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Debug)]
struct Inner {
    path: Option<PathBuf>,
    records: Vec<DeliveryRecord>,
}

impl DeliveryLog {
    pub fn in_memory() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                path: None,
                records: Vec::new(),
            })),
        }
    }

    pub fn open(path: impl Into<PathBuf>) -> Result<Self, DeliveryLogError> {
        let path = path.into();
        let read_path = path.clone();
        let log = Self {
            inner: Arc::new(Mutex::new(Inner {
                path: Some(path),
                records: Vec::new(),
            })),
        };
        {
            let mut inner = log.lock();
            let _file_lock = lock_file(&inner)?;
            inner.records = read_records(&read_path)?;
            let mut interrupted = false;
            for record in &mut inner.records {
                if record.result == DeliveryResult::InFlight {
                    record.result = DeliveryResult::Failed;
                    record.reason = Some(DeliveryReason::Interrupted);
                    record.next_attempt_at = None;
                    interrupted = true;
                }
            }
            if interrupted {
                log.persist_locked(&inner)?;
            }
        }
        Ok(log)
    }

    pub fn next_to_config(path: &Path) -> PathBuf {
        path.with_file_name("delivery-log.json")
    }

    pub fn begin_alert(
        &self,
        destination_id: &str,
        alert_id: &str,
        severity: Severity,
        now: DateTime<Utc>,
        policy: RetryPolicy,
    ) -> Result<Begin, DeliveryLogError> {
        self.begin_alert_for_generation(destination_id, "", alert_id, severity, now, policy)
    }

    pub fn begin_alert_for_generation(
        &self,
        destination_id: &str,
        destination_generation: &str,
        alert_id: &str,
        severity: Severity,
        now: DateTime<Utc>,
        policy: RetryPolicy,
    ) -> Result<Begin, DeliveryLogError> {
        let id = stable_id_for_generation(
            destination_id,
            destination_generation,
            DeliveryKind::Alert,
            alert_id,
        );
        self.begin(
            id,
            destination_id,
            destination_generation,
            DeliveryKind::Alert,
            now,
            policy,
            Some(severity),
        )
    }

    pub fn begin_test(
        &self,
        destination_id: &str,
        now: DateTime<Utc>,
    ) -> Result<Begin, DeliveryLogError> {
        self.begin_test_for_generation(destination_id, "", now)
    }

    pub fn begin_test_for_generation(
        &self,
        destination_id: &str,
        destination_generation: &str,
        now: DateTime<Utc>,
    ) -> Result<Begin, DeliveryLogError> {
        self.begin(
            Uuid::new_v4().to_string(),
            destination_id,
            destination_generation,
            DeliveryKind::Test,
            now,
            RetryPolicy::once(),
            None,
        )
    }

    pub fn record_skip(
        &self,
        destination_id: &str,
        reason: DeliveryReason,
        now: DateTime<Utc>,
    ) -> Result<(), DeliveryLogError> {
        self.record_skip_for_generation(destination_id, "", reason, now)
    }

    pub fn record_skip_for_generation(
        &self,
        destination_id: &str,
        destination_generation: &str,
        reason: DeliveryReason,
        now: DateTime<Utc>,
    ) -> Result<(), DeliveryLogError> {
        let id = stable_id_for_generation(
            destination_id,
            destination_generation,
            DeliveryKind::State,
            &format!("skip:{reason:?}"),
        );
        let mut inner = self.lock();
        let _file_lock = lock_file(&inner)?;
        reload_locked(&mut inner)?;
        let record = DeliveryRecord {
            id,
            destination_id: destination_id.to_string(),
            destination_generation: destination_generation.to_string(),
            kind: DeliveryKind::State,
            attempt: 0,
            result: DeliveryResult::Skipped,
            reason: Some(reason),
            at: now,
            next_attempt_at: None,
            status: None,
            severity: None,
        };
        upsert(&mut inner.records, record);
        trim(&mut inner.records);
        self.persist_locked(&inner)
    }

    pub fn finish(
        &self,
        id: &str,
        result: Result<(), SinkError>,
        now: DateTime<Utc>,
        policy: RetryPolicy,
    ) -> Result<Option<DeliveryRecord>, DeliveryLogError> {
        let mut inner = self.lock();
        let _file_lock = lock_file(&inner)?;
        reload_locked(&mut inner)?;
        let Some(at) = inner.records.iter().position(|record| record.id == id) else {
            return Ok(None);
        };
        let mut record = inner.records[at].clone();
        match result {
            Ok(()) => {
                record.result = DeliveryResult::Delivered;
                record.reason = None;
                record.next_attempt_at = None;
                record.status = None;
            }
            Err(err) => {
                let (reason, status) = reason_of(&err);
                record.reason = Some(reason);
                record.status = status;
                if err.retry() {
                    if let Some(delay) = policy.delay_after(record.attempt) {
                        record.result = DeliveryResult::RetryScheduled;
                        record.next_attempt_at = Some(now + delay);
                    } else {
                        record.result = DeliveryResult::Failed;
                        record.reason = Some(DeliveryReason::RetryExhausted);
                        record.next_attempt_at = None;
                    }
                } else {
                    record.result = DeliveryResult::Refused;
                    record.next_attempt_at = None;
                }
            }
        }
        record.at = now;
        inner.records[at] = record.clone();
        trim(&mut inner.records);
        self.persist_locked(&inner)?;
        Ok(Some(record))
    }

    pub fn record(&self, id: &str) -> Option<DeliveryRecord> {
        let mut inner = self.lock();
        self.refresh_for_read(&mut inner);
        inner.records.iter().find(|record| record.id == id).cloned()
    }

    pub fn records(&self) -> Vec<DeliveryRecord> {
        let mut inner = self.lock();
        self.refresh_for_read(&mut inner);
        inner.records.clone()
    }

    pub fn last_for(&self, destination_id: &str) -> Option<DeliveryRecord> {
        let mut inner = self.lock();
        self.refresh_for_read(&mut inner);
        inner
            .records
            .iter()
            .filter(|record| record.destination_id == destination_id)
            .max_by_key(|record| record.at)
            .cloned()
    }

    pub fn last_for_generation(
        &self,
        destination_id: &str,
        destination_generation: &str,
    ) -> Option<DeliveryRecord> {
        let mut inner = self.lock();
        self.refresh_for_read(&mut inner);
        inner
            .records
            .iter()
            .filter(|record| {
                record.destination_id == destination_id
                    && record.destination_generation == destination_generation
            })
            .max_by_key(|record| record.at)
            .cloned()
    }

    pub fn last_alert_for_generation(
        &self,
        destination_id: &str,
        destination_generation: &str,
    ) -> Option<DeliveryRecord> {
        let mut inner = self.lock();
        self.refresh_for_read(&mut inner);
        inner
            .records
            .iter()
            .filter(|record| {
                record.destination_id == destination_id
                    && record.destination_generation == destination_generation
                    && record.kind == DeliveryKind::Alert
            })
            .max_by_key(|record| record.at)
            .cloned()
    }

    pub fn clear_gone(&self, destination_id: &str) -> Result<(), DeliveryLogError> {
        let mut inner = self.lock();
        let _file_lock = lock_file(&inner)?;
        reload_locked(&mut inner)?;
        let before = inner.records.len();
        inner.records.retain(|record| {
            record.destination_id != destination_id || record.reason != Some(DeliveryReason::Gone)
        });
        if inner.records.len() == before {
            return Ok(());
        }
        self.persist_locked(&inner)
    }

    pub fn latest_by_destination(&self) -> Vec<(String, DeliveryRecord)> {
        let mut inner = self.lock();
        self.refresh_for_read(&mut inner);
        let mut latest: Vec<(String, DeliveryRecord)> = Vec::new();
        for record in inner.records.iter() {
            match latest
                .iter_mut()
                .find(|(id, _)| id == &record.destination_id)
            {
                Some((_, current)) if current.at <= record.at => *current = record.clone(),
                Some(_) => {}
                None => latest.push((record.destination_id.clone(), record.clone())),
            }
        }
        latest
    }

    #[allow(clippy::too_many_arguments)]
    fn begin(
        &self,
        id: String,
        destination_id: &str,
        destination_generation: &str,
        kind: DeliveryKind,
        now: DateTime<Utc>,
        policy: RetryPolicy,
        severity: Option<Severity>,
    ) -> Result<Begin, DeliveryLogError> {
        let mut inner = self.lock();
        let _file_lock = lock_file(&inner)?;
        reload_locked(&mut inner)?;
        let existing = inner.records.iter().position(|record| record.id == id);
        let Some(at) = existing else {
            let record = DeliveryRecord {
                id: id.clone(),
                destination_id: destination_id.to_string(),
                destination_generation: destination_generation.to_string(),
                kind,
                attempt: 1,
                result: DeliveryResult::InFlight,
                reason: None,
                at: now,
                next_attempt_at: None,
                status: None,
                severity,
            };
            let previous = inner.records.clone();
            inner.records.push(record);
            trim(&mut inner.records);
            if let Err(err) = self.persist_locked(&inner) {
                inner.records = previous;
                return Err(err);
            }
            return Ok(Begin::Send { id, attempt: 1 });
        };
        let previous = inner.records.clone();
        let mut record = inner.records[at].clone();
        if kind == DeliveryKind::Alert {
            let prior = record.severity.unwrap_or(Severity::Low);
            let incoming = severity.unwrap_or(prior);
            if severity_rank(incoming) < severity_rank(prior) {
                return Ok(match record.result {
                    DeliveryResult::InFlight | DeliveryResult::RetryScheduled => Begin::Wait {
                        until: record.next_attempt_at,
                    },
                    _ => Begin::Skip,
                });
            }
            if severity_rank(incoming) > severity_rank(prior) {
                record.attempt = 1;
                record.result = DeliveryResult::InFlight;
                record.reason = None;
                record.at = now;
                record.next_attempt_at = None;
                record.status = None;
                record.severity = Some(incoming);
                inner.records[at] = record.clone();
                trim(&mut inner.records);
                if let Err(err) = self.persist_locked(&inner) {
                    inner.records = previous;
                    return Err(err);
                }
                return Ok(Begin::Send {
                    id,
                    attempt: record.attempt,
                });
            }
        }
        match record.result {
            DeliveryResult::RetryScheduled => {
                if record.next_attempt_at.is_some_and(|next| now < next) {
                    return Ok(Begin::Wait {
                        until: record.next_attempt_at,
                    });
                }
                let Some(_delay) = policy.delay_after(record.attempt) else {
                    record.result = DeliveryResult::Failed;
                    record.reason = Some(DeliveryReason::RetryExhausted);
                    record.next_attempt_at = None;
                    inner.records[at] = record;
                    if let Err(err) = self.persist_locked(&inner) {
                        inner.records = previous;
                        return Err(err);
                    }
                    return Ok(Begin::Skip);
                };
                record.attempt = record.attempt.saturating_add(1);
                record.result = DeliveryResult::InFlight;
                record.reason = None;
                record.at = now;
                record.next_attempt_at = None;
            }
            DeliveryResult::InFlight
            | DeliveryResult::Delivered
            | DeliveryResult::Failed
            | DeliveryResult::Refused
            | DeliveryResult::Skipped => return Ok(Begin::Skip),
        }
        inner.records[at] = record.clone();
        trim(&mut inner.records);
        if let Err(err) = self.persist_locked(&inner) {
            inner.records = previous;
            return Err(err);
        }
        Ok(Begin::Send {
            id,
            attempt: record.attempt,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn refresh_for_read(&self, inner: &mut Inner) {
        let Some(path) = inner.path.clone() else {
            return;
        };
        let Ok(_file_lock) = lock_file(inner) else {
            return;
        };
        if let Ok(records) = read_records(&path) {
            inner.records = records;
        }
    }

    fn persist_locked(&self, inner: &Inner) -> Result<(), DeliveryLogError> {
        let Some(path) = &inner.path else {
            return Ok(());
        };
        let bytes = serde_json::to_vec_pretty(&DeliveryFile {
            version: FILE_VERSION,
            records: inner.records.clone(),
        })
        .map_err(DeliveryLogError::Encode)?;
        atomic_write(path, &bytes).map_err(DeliveryLogError::Write)
    }
}

fn read_records(path: &Path) -> Result<Vec<DeliveryRecord>, DeliveryLogError> {
    match fs::read(path) {
        Ok(bytes) => {
            let file: DeliveryFile =
                serde_json::from_slice(&bytes).map_err(DeliveryLogError::Parse)?;
            if !(MIN_FILE_VERSION..=FILE_VERSION).contains(&file.version) {
                return Err(DeliveryLogError::Version(file.version));
            }
            Ok(file.records)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(DeliveryLogError::Read(err)),
    }
}

fn reload_locked(inner: &mut Inner) -> Result<(), DeliveryLogError> {
    let Some(path) = inner.path.clone() else {
        return Ok(());
    };
    inner.records = read_records(&path)?;
    Ok(())
}

fn lock_file(inner: &Inner) -> Result<Option<File>, DeliveryLogError> {
    let Some(path) = &inner.path else {
        return Ok(None);
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(DeliveryLogError::Lock)?;
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path(path))
        .map_err(DeliveryLogError::Lock)?;
    file.lock().map_err(DeliveryLogError::Lock)?;
    Ok(Some(file))
}

fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    path.with_file_name(name)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliveryFile {
    version: u32,
    records: Vec<DeliveryRecord>,
}

#[derive(Debug, thiserror::Error)]
pub enum DeliveryLogError {
    #[error("could not read the delivery log: {0}")]
    Read(std::io::Error),
    #[error("could not lock the delivery log: {0}")]
    Lock(std::io::Error),
    #[error("could not parse the delivery log: {0}")]
    Parse(serde_json::Error),
    #[error("delivery log version {0} is not supported")]
    Version(u32),
    #[error("could not encode the delivery log: {0}")]
    Encode(serde_json::Error),
    #[error("could not write the delivery log: {0}")]
    Write(std::io::Error),
}

fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Low => 0,
        Severity::Medium => 1,
        Severity::High => 2,
    }
}

#[cfg(test)]
fn stable_id(destination_id: &str, kind: DeliveryKind, key: &str) -> String {
    stable_id_for_generation(destination_id, "", kind, key)
}

fn stable_id_for_generation(
    destination_id: &str,
    destination_generation: &str,
    kind: DeliveryKind,
    key: &str,
) -> String {
    let identity = if destination_generation.is_empty() {
        format!("stardust-delivery\n{destination_id}\n{kind:?}\n{key}")
    } else {
        format!("stardust-delivery\n{destination_id}\n{destination_generation}\n{kind:?}\n{key}")
    };
    let digest = Sha256::digest(identity);
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_custom_bytes(bytes)
        .into_uuid()
        .to_string()
}

pub struct JournalSink<'a> {
    inner: WebhookSink<'a>,
    log: DeliveryLog,
    destination_generation: String,
    now: DateTime<Utc>,
    policy: RetryPolicy,
    called: Cell<bool>,
    attempted: Cell<bool>,
}

impl<'a> JournalSink<'a> {
    pub fn new(inner: WebhookSink<'a>, log: &DeliveryLog, now: DateTime<Utc>) -> Self {
        Self::with_generation(inner, "", log, now)
    }

    pub fn with_generation(
        inner: WebhookSink<'a>,
        destination_generation: &str,
        log: &DeliveryLog,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            inner,
            log: log.clone(),
            destination_generation: destination_generation.to_string(),
            now,
            policy: RetryPolicy::default(),
            called: Cell::new(false),
            attempted: Cell::new(false),
        }
    }

    pub fn id(&self) -> &str {
        self.inner.id()
    }

    pub fn host(&self) -> &str {
        self.inner.host()
    }

    pub fn was_called(&self) -> bool {
        self.called.get()
    }

    pub fn attempted(&self) -> bool {
        self.attempted.get()
    }
}

impl Sink for JournalSink<'_> {
    fn deliver(&self, alert: &Alert) -> Result<(), SinkError> {
        self.called.set(true);
        let begin = self
            .log
            .begin_alert_for_generation(
                self.inner.id(),
                &self.destination_generation,
                &alert.id,
                alert.severity,
                self.now,
                self.policy,
            )
            .map_err(|err| {
                eprintln!(
                    "stardust: integration {}: could not record delivery: {err}",
                    self.inner.id()
                );
                SinkError::Deferred
            })?;
        match begin {
            Begin::Send { id, .. } => {
                self.attempted.set(true);
                let result = self.inner.deliver(alert);
                let logged = match &result {
                    Ok(()) => Ok(()),
                    Err(err) => Err(err.clone()),
                };
                if let Err(err) = self.log.finish(&id, logged, Utc::now(), self.policy) {
                    eprintln!(
                        "stardust: integration {}: could not save delivery result: {err}",
                        self.inner.id()
                    );
                }
                result
            }
            Begin::Wait { .. } => Err(SinkError::Deferred),
            Begin::Skip => Ok(()),
        }
    }
}

fn reason_of(err: &SinkError) -> (DeliveryReason, Option<u16>) {
    match err {
        SinkError::Unreachable => (DeliveryReason::ConnectionOrTimeout, None),
        SinkError::Busy(429) => (DeliveryReason::RateLimited, Some(429)),
        SinkError::Busy(408 | 425) => (DeliveryReason::ConnectionOrTimeout, None),
        SinkError::Busy(status) => (DeliveryReason::Server, Some(*status)),
        SinkError::Rejected(status @ (404 | 410)) => (DeliveryReason::Gone, Some(*status)),
        SinkError::Rejected(status) => (DeliveryReason::Rejected, Some(*status)),
        SinkError::Blocked => (DeliveryReason::Blocked, None),
        SinkError::Missing => (DeliveryReason::NotReady, None),
        SinkError::NeedsConsent => (DeliveryReason::NeedsConsent, None),
        SinkError::Refused => (DeliveryReason::Rejected, None),
        SinkError::Deferred => (DeliveryReason::RetryExhausted, None),
    }
}

fn upsert(records: &mut Vec<DeliveryRecord>, record: DeliveryRecord) {
    match records.iter().position(|saved| saved.id == record.id) {
        Some(at) => records[at] = record,
        None => records.push(record),
    }
}

fn trim(records: &mut Vec<DeliveryRecord>) {
    let mut excess = records
        .iter()
        .filter(|record| record.kind != DeliveryKind::Alert)
        .count()
        .saturating_sub(MAX_NON_ALERT_RECORDS);
    if excess == 0 {
        return;
    }
    records.retain(|record| {
        if excess == 0 || record.kind == DeliveryKind::Alert {
            true
        } else {
            excess -= 1;
            false
        }
    });
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut temporary = None;
    for attempt in 0..100_u32 {
        let candidate = path.with_extension(format!("tmp-{}-{attempt}", std::process::id()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    let Some((temporary_path, mut file)) = temporary else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not create a temporary delivery log",
        ));
    };
    let written = file.write_all(bytes).and_then(|()| file.write_all(b"\n"));
    if let Err(err) = written {
        let _ = fs::remove_file(&temporary_path);
        return Err(err);
    }
    drop(file);
    if let Err(err) = fs::rename(&temporary_path, path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        stable_id, Begin, DeliveryKind, DeliveryLog, DeliveryReason, DeliveryResult, RetryPolicy,
        MAX_NON_ALERT_RECORDS,
    };
    use crate::api::Severity;
    use crate::sink::SinkError;
    use chrono::{TimeZone, Utc};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "stardust-delivery-log-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self) -> PathBuf {
            self.0.join("delivery-log.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn retry_policy_covers_connection_and_http_failures_with_a_bound() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.delay_after(1).unwrap().num_seconds(), 60);
        assert_eq!(policy.delay_after(2).unwrap().num_seconds(), 120);
        assert_eq!(policy.delay_after(4).unwrap().num_seconds(), 480);
        assert_eq!(policy.delay_after(5), None);
        assert_eq!(RetryPolicy::once().delay_after(1), None);
        for err in [
            SinkError::Unreachable,
            SinkError::Busy(408),
            SinkError::Busy(425),
            SinkError::Busy(429),
            SinkError::Busy(500),
            SinkError::Busy(503),
        ] {
            assert!(err.retry(), "{err:?}");
        }
        for err in [
            SinkError::Rejected(400),
            SinkError::Rejected(404),
            SinkError::Rejected(410),
            SinkError::Blocked,
        ] {
            assert!(!err.retry(), "{err:?}");
        }
    }

    #[test]
    fn the_log_names_a_destination_and_an_attempt_but_no_alert_payload() {
        let log = DeliveryLog::in_memory();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let first = log
            .begin_alert(
                "ops",
                "private-alert-id",
                Severity::High,
                now,
                Default::default(),
            )
            .unwrap();
        let second = log.begin_alert(
            "ops",
            "private-alert-id",
            Severity::High,
            now,
            Default::default(),
        );
        assert!(matches!(second.unwrap(), Begin::Skip));
        let Begin::Send { id, attempt } = first else {
            panic!("first attempt should send");
        };
        assert_eq!(attempt, 1);
        assert!(!id.contains("private-alert-id"));
        let saved = log.record(&id).unwrap();
        assert_eq!(saved.destination_id, "ops");
        assert_eq!(saved.kind, DeliveryKind::Alert);
        assert_eq!(saved.result, DeliveryResult::InFlight);
        let json = serde_json::to_string(&log.records()).unwrap();
        assert!(!json.contains("private-alert-id"));
        assert!(!json.contains("hooks.example"));
    }

    fn first_id(begin: &Begin) -> String {
        match begin {
            Begin::Send { id, .. } => id.clone(),
            other => panic!("expected send, got {other:?}"),
        }
    }

    #[test]
    fn two_open_logs_keep_each_others_records() {
        let dir = TempDir::new();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let app = DeliveryLog::open(dir.file()).unwrap();
        let cli = DeliveryLog::open(dir.file()).unwrap();
        let alert = first_id(
            &app.begin_alert("ops", "alert-a", Severity::High, now, RetryPolicy::once())
                .unwrap(),
        );
        app.finish(&alert, Ok(()), now, RetryPolicy::once())
            .unwrap();

        let test = first_id(&cli.begin_test("ops", now).unwrap());
        cli.finish(&test, Ok(()), now, RetryPolicy::once()).unwrap();

        let reopened = DeliveryLog::open(dir.file()).unwrap();
        assert!(reopened.record(&alert).is_some(), "the CLI lost the alert");
        assert!(reopened.record(&test).is_some(), "the app lost the test");
    }

    #[test]
    fn a_lower_severity_does_not_replace_a_higher_one_after_a_reopen() {
        let dir = TempDir::new();
        let policy = RetryPolicy::default();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let id = {
            let log = DeliveryLog::open(dir.file()).unwrap();
            let high = log
                .begin_alert("ops", "alert-a", Severity::High, now, policy)
                .unwrap();
            let Begin::Send { id, .. } = high else {
                panic!("a new alert should send");
            };
            log.finish(&id, Ok(()), now, policy).unwrap();
            id
        };
        let log = DeliveryLog::open(dir.file()).unwrap();
        assert!(matches!(
            log.begin_alert(
                "ops",
                "alert-a",
                Severity::Low,
                now + chrono::Duration::seconds(1),
                policy,
            )
            .unwrap(),
            Begin::Skip
        ));
        assert_eq!(log.record(&id).unwrap().severity, Some(Severity::High));
        assert!(matches!(
            log.begin_alert(
                "ops",
                "alert-a",
                Severity::High,
                now + chrono::Duration::seconds(2),
                policy,
            )
            .unwrap(),
            Begin::Skip
        ));
    }

    #[test]
    fn a_higher_severity_is_a_new_delivery_after_the_lower_one() {
        let log = DeliveryLog::in_memory();
        let policy = RetryPolicy::default();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let first = first_id(
            &log.begin_alert("ops", "alert-a", Severity::Low, now, policy)
                .unwrap(),
        );
        log.finish(&first, Ok(()), now, policy).unwrap();
        let Begin::Send { id, attempt } = log
            .begin_alert(
                "ops",
                "alert-a",
                Severity::High,
                now + chrono::Duration::seconds(1),
                policy,
            )
            .unwrap()
        else {
            panic!("a higher severity should send again");
        };
        assert_eq!(id, first);
        assert_eq!(attempt, 1);
        assert_eq!(log.record(&id).unwrap().severity, Some(Severity::High));
    }

    #[test]
    fn a_retry_wait_and_its_attempt_count_survive_a_reopen() {
        let dir = TempDir::new();
        let policy = RetryPolicy::default();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let id = {
            let log = DeliveryLog::open(dir.file()).unwrap();
            let Begin::Send { id, .. } = log
                .begin_alert("ops", "alert-a", Severity::Medium, now, policy)
                .unwrap()
            else {
                panic!("first attempt should send");
            };
            log.finish(&id, Err(SinkError::Busy(503)), now, policy)
                .unwrap();
            id
        };
        let log = DeliveryLog::open(dir.file()).unwrap();
        assert!(matches!(
            log.begin_alert(
                "ops",
                "alert-a",
                Severity::Medium,
                now + chrono::Duration::seconds(30),
                policy
            )
            .unwrap(),
            Begin::Wait { .. }
        ));
        let Begin::Send { attempt, .. } = log
            .begin_alert(
                "ops",
                "alert-a",
                Severity::Medium,
                now + chrono::Duration::seconds(60),
                policy,
            )
            .unwrap()
        else {
            panic!("the retry should be due");
        };
        assert_eq!(attempt, 2);
        let record = log.record(&id).unwrap();
        assert_eq!(record.result, DeliveryResult::InFlight);
        assert_eq!(record.attempt, 2);
    }

    #[test]
    fn new_test_results_do_not_forget_an_alert_that_was_already_delivered() {
        let log = DeliveryLog::in_memory();
        let policy = RetryPolicy::once();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let alert = first_id(
            &log.begin_alert("ops", "old-alert", Severity::Medium, now, policy)
                .unwrap(),
        );
        log.finish(&alert, Ok(()), now, policy).unwrap();
        for second in 0..(MAX_NON_ALERT_RECORDS as i64 + 10) {
            let Begin::Send { id, .. } = log
                .begin_test("ops", now + chrono::Duration::seconds(second + 1))
                .unwrap()
            else {
                panic!("each test is new");
            };
            log.finish(&id, Ok(()), now, policy).unwrap();
        }
        assert!(log.record(&alert).is_some());
        assert_eq!(
            log.records()
                .iter()
                .filter(|record| record.kind != DeliveryKind::Alert)
                .count(),
            MAX_NON_ALERT_RECORDS
        );
    }

    #[test]
    fn alert_receipts_survive_the_non_alert_record_limit() {
        let log = DeliveryLog::in_memory();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let mut first = None;
        for second in 0..(MAX_NON_ALERT_RECORDS as i64 + 1) {
            let id = first_id(
                &log.begin_alert(
                    "ops",
                    &format!("alert-{second}"),
                    Severity::Medium,
                    now + chrono::Duration::seconds(second),
                    RetryPolicy::default(),
                )
                .unwrap(),
            );
            if second == 0 {
                first = Some(id.clone());
            }
            log.finish(&id, Ok(()), now, RetryPolicy::default())
                .unwrap();
        }
        let first = first.unwrap();
        assert!(log.record(&first).is_some());
        assert_eq!(log.records().len(), MAX_NON_ALERT_RECORDS + 1);
        assert!(matches!(
            log.begin_alert(
                "ops",
                "alert-0",
                Severity::Medium,
                now + chrono::Duration::seconds(60),
                RetryPolicy::default(),
            )
            .unwrap(),
            Begin::Skip
        ));
    }

    #[test]
    fn retries_stop_after_the_bounded_number_of_attempts() {
        let log = DeliveryLog::in_memory();
        let policy = RetryPolicy::default();
        let mut now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let mut sends = 0;
        for _ in 0..10 {
            match log
                .begin_alert("ops", "alert-a", Severity::Low, now, policy)
                .unwrap()
            {
                Begin::Send { id, .. } => {
                    sends += 1;
                    let record = log
                        .finish(&id, Err(SinkError::Unreachable), now, policy)
                        .unwrap()
                        .unwrap();
                    if record.result == DeliveryResult::RetryScheduled {
                        now = record.next_attempt_at.unwrap();
                    } else {
                        assert_eq!(record.result, DeliveryResult::Failed);
                        assert_eq!(record.reason, Some(DeliveryReason::RetryExhausted));
                        break;
                    }
                }
                Begin::Wait { until } => now = until.unwrap(),
                Begin::Skip => break,
            }
        }
        assert_eq!(sends, policy.max_attempts);
        assert!(matches!(
            log.begin_alert("ops", "alert-a", Severity::Low, now, policy)
                .unwrap(),
            Begin::Skip
        ));
    }

    #[test]
    fn an_interrupted_attempt_is_never_sent_again() {
        let dir = TempDir::new();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let policy = RetryPolicy::default();
        {
            let log = DeliveryLog::open(dir.file()).unwrap();
            assert!(matches!(
                log.begin_alert("ops", "alert-a", Severity::High, now, policy)
                    .unwrap(),
                Begin::Send { .. }
            ));
        }
        let log = DeliveryLog::open(dir.file()).unwrap();
        assert!(matches!(
            log.begin_alert("ops", "alert-a", Severity::High, now, policy)
                .unwrap(),
            Begin::Skip
        ));
        let record = log.last_for("ops").unwrap();
        assert_eq!(record.result, DeliveryResult::Failed);
        assert_eq!(record.reason, Some(DeliveryReason::Interrupted));
        assert_eq!(record.attempt, 1);
    }

    #[test]
    fn stable_test_ids_are_unique_while_alert_ids_are_stable() {
        let log = DeliveryLog::in_memory();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let a = first_id(&log.begin_test("ops", now).unwrap());
        let b = first_id(&log.begin_test("ops", now).unwrap());
        assert_ne!(a, b);
        let first = stable_id("ops", DeliveryKind::Alert, "alert-a\nhigh");
        let again = stable_id("ops", DeliveryKind::Alert, "alert-a\nhigh");
        assert_eq!(first, again);
        assert_ne!(first, a);
    }

    #[test]
    fn a_new_destination_generation_does_not_inherit_receipts() {
        let log = DeliveryLog::in_memory();
        let policy = RetryPolicy::default();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let first = first_id(
            &log.begin_alert_for_generation(
                "ops",
                "old-destination",
                "alert-a",
                Severity::High,
                now,
                policy,
            )
            .unwrap(),
        );
        log.finish(&first, Ok(()), now, policy).unwrap();
        assert!(matches!(
            log.begin_alert_for_generation(
                "ops",
                "old-destination",
                "alert-a",
                Severity::High,
                now,
                policy,
            )
            .unwrap(),
            Begin::Skip
        ));

        let second = first_id(
            &log.begin_alert_for_generation(
                "ops",
                "new-destination",
                "alert-a",
                Severity::High,
                now + chrono::Duration::seconds(1),
                policy,
            )
            .unwrap(),
        );
        assert_ne!(first, second);
        log.finish(&second, Ok(()), now, policy).unwrap();
        assert_eq!(log.records().len(), 2);
    }

    #[test]
    fn enabling_a_destination_clears_its_saved_gone_state() {
        let log = DeliveryLog::in_memory();
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        log.record_skip_for_generation("ops", "old-destination", DeliveryReason::Gone, now)
            .unwrap();
        log.record_skip_for_generation("ops", "new-destination", DeliveryReason::NotReady, now)
            .unwrap();
        assert_eq!(
            log.last_for_generation("ops", "old-destination")
                .unwrap()
                .reason,
            Some(DeliveryReason::Gone)
        );

        log.clear_gone("ops").unwrap();
        assert!(log.last_for_generation("ops", "old-destination").is_none());
        assert_eq!(
            log.last_for_generation("ops", "new-destination")
                .unwrap()
                .reason,
            Some(DeliveryReason::NotReady)
        );
    }

    #[test]
    fn an_unreadable_log_is_left_in_place_for_recovery() {
        let dir = TempDir::new();
        let path = dir.file();
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(DeliveryLog::open(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{ not json");
    }
}

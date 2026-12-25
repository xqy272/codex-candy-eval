//! Only narrow CPR's execution policy. No sleeps, upstream calls or body access.
use super::*;
use gateway_plugin_sdk::SendState;
use gateway_plugin_sdk::call::policy::{RetryDecision, RetryDecisionRequest};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Default, Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Limits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_seconds: Option<u32>,
    pub retries: Option<u32>,
    pub rotations: Option<u32>,
    pub queue_seconds: Option<u32>,
    pub retry_after_seconds: Option<u32>,
    pub no_queue_switch: bool,
    pub share_guardian_limit: bool,
    pub sites: Vec<Site>,
}
#[derive(Default, Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Site {
    pub name: String,
    pub accounts: Vec<String>,
    pub interval_seconds: u32,
    pub per_minute: u32,
    pub no_failover: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    pub cooldown_seconds: u32,
    pub failure_threshold: u32,
}
impl Limits {
    pub fn empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn validate(&self, accounts: &HashSet<String>) -> Result<(), &'static str> {
        if self.recovery_seconds.is_some_and(|n| n > 120) {
            return Err("恢复时限为 0–120 秒");
        }
        if self.retries.is_some_and(|n| n > 31)
            || self.rotations.is_some_and(|n| n > 31)
            || self.queue_seconds.is_some_and(|n| !(1..=120).contains(&n))
        {
            return Err("重试、换号上限为 0–31，排队时间为 1–120 秒");
        }
        let mut seen = HashSet::new();
        let mut names = HashSet::new();
        for s in &self.sites {
            if s.name.trim().is_empty()
                || s.name.trim() != s.name
                || s.name.chars().count() > 40
                || s.name.chars().any(char::is_control)
                || s.name.contains("sk-")
                || s.name.contains("sk_")
                || !names.insert(&s.name)
                || s.accounts.is_empty()
                || !s
                    .accounts
                    .iter()
                    .all(|a| accounts.contains(a) && seen.insert(a))
            {
                return Err("站名必须唯一，每站至少选择一个公益账号，账号不能重复分配");
            }
            if s.interval_seconds > 3600
                || s.per_minute > 600
                || s.cooldown_seconds > 86400
                || s.failure_threshold > 100
                || (s.failure_threshold > 0 && s.cooldown_seconds == 0)
            {
                return Err("站点限制超出范围，设置失败阈值时须指定冷却时间");
            }
        }
        Ok(())
    }
    pub fn site(&self, id: &str) -> Option<&Site> {
        self.sites
            .iter()
            .find(|s| s.accounts.iter().any(|a| a == id))
    }
}

impl Config {
    pub fn apply(&self, settings: &mut Value, selected: Option<usize>) -> Result<(), PluginFault> {
        let runtime = settings
            .get_mut("runtime")
            .and_then(Value::as_object_mut)
            .ok_or_else(denied)?;
        let mappings = runtime
            .get_mut("model_mappings")
            .and_then(Value::as_object_mut)
            .ok_or_else(denied)?;
        for (i, route) in self.routes().enumerate() {
            if selected.is_some_and(|index| index != i) {
                continue;
            }
            if mappings.contains_key(route.upstream)
                || mappings
                    .get(route.alias)
                    .is_some_and(|m| m != route.upstream)
            {
                return Err(denied());
            }
            mappings.insert(route.alias.into(), Value::String(route.upstream.into()));
        }
        if selected.is_none() {
            return Ok(());
        }
        let limits = &self.limits;
        for (field, value) in [
            ("max_account_rotations", limits.rotations),
            ("account_queue_timeout_seconds", limits.queue_seconds),
            ("max_retry_after_seconds", limits.retry_after_seconds),
        ] {
            if let Some(cap) = value {
                let current = runtime.get_mut(field).ok_or_else(denied)?;
                let n = current.as_u64().ok_or_else(denied)?;
                *current = Value::from(n.min(u64::from(cap)));
            }
        }
        if limits.no_queue_switch {
            runtime.insert("switch_account_on_queue_failure".into(), false.into());
        }
        if limits.share_guardian_limit {
            runtime.insert("openai_guardian_reserved_concurrency".into(), 0.into());
        }
        Ok(())
    }
}

// The window is charged only when CPR has selected an actual account. Retain
// reservations even on cancellation because delivery may be ambiguous.
#[derive(Default)]
struct Window {
    starts: VecDeque<Instant>,
    last: Option<Instant>,
    until: Option<Instant>,
    failures: VecDeque<Instant>,
    status: Option<u16>,
    reason: Option<&'static str>,
    failed_at: Option<Instant>,
}
impl Window {
    fn wait(&mut self, s: &Site, now: Instant) -> Duration {
        while self
            .starts
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
        {
            self.starts.pop_front();
        }
        let rpm = if s.per_minute != 0 && self.starts.len() >= s.per_minute as usize {
            Some(self.starts[self.starts.len() - s.per_minute as usize] + Duration::from_secs(60))
        } else {
            None
        };
        let spacing = self
            .last
            .map(|t| t + Duration::from_secs(s.interval_seconds.into()));
        [self.until, spacing, rpm]
            .into_iter()
            .flatten()
            .max()
            .map(|t| t.saturating_duration_since(now))
            .unwrap_or_default()
    }
}

// 仅保留 CPR 已归类的错误，不保存上游原文或推断账号余额
fn failure_reason(kind: &str) -> Option<&'static str> {
    [
        "quota_exhausted",
        "rate_limited",
        "unauthorized",
        "permission_denied",
        "invalid_request",
        "unsupported",
        "message_too_big",
        "upstream_capacity_unavailable",
        "timeout",
        "transport",
        "protocol",
        "cancelled",
        "continuation_recovery_required",
        "unavailable",
    ]
    .into_iter()
    .find(|&known| known == kind)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    Paused,
    Wait(u64),
}

#[derive(Default)]
pub struct Stations(Mutex<HashMap<String, Window>>);
impl Stations {
    pub fn blocked_for(&self, cfg: &Config, index: usize) -> Option<Block> {
        let accounts = cfg.routes().nth(index)?.accounts;
        if accounts.is_empty() || accounts.iter().any(|a| cfg.limits.site(a).is_none()) {
            return None;
        }
        let mut windows = self.0.lock().ok()?;
        let now = Instant::now();
        let mut wait = Duration::MAX;
        for s in cfg
            .limits
            .sites
            .iter()
            .filter(|s| !s.paused && s.accounts.iter().any(|a| accounts.contains(a)))
        {
            wait = wait.min(windows.get_mut(&s.name)?.wait(s, now));
            if wait.is_zero() {
                return None;
            }
        }
        if wait == Duration::MAX {
            return Some(Block::Paused);
        }
        Some(Block::Wait(wait.as_nanos().div_ceil(1_000_000_000) as u64))
    }
    pub fn permit(&self, s: &Site, charge: bool, now: Instant) -> bool {
        if s.paused {
            return false;
        }
        let Ok(mut windows) = self.0.lock() else {
            return false;
        };
        if charge && windows.len() >= 256 && !windows.contains_key(&s.name) {
            windows.retain(|_, w| {
                w.last
                    .is_some_and(|t| now.duration_since(t) < Duration::from_secs(3600))
                    || w.until.is_some_and(|t| t > now)
            });
            if windows.len() >= 256 {
                return false;
            }
        }
        if !charge && !windows.contains_key(&s.name) {
            return true;
        }
        let w = windows.entry(s.name.clone()).or_default();
        if !w.wait(s, now).is_zero() {
            return false;
        }
        if charge {
            w.last = Some(now);
            if w.starts.len() == 600 {
                w.starts.pop_front();
            }
            w.starts.push_back(now);
        }
        true
    }
    pub fn feedback(&self, s: &Site, status: Option<u16>, kind: &str, now: Instant) {
        let Ok(mut windows) = self.0.lock() else {
            return;
        };
        let Some(w) = windows.get_mut(&s.name) else {
            return;
        };
        w.status = status;
        w.failed_at = Some(now);
        w.reason = failure_reason(kind);
        let server_error = matches!(status, Some(500..=599)) && s.failure_threshold > 0;
        if server_error {
            while w
                .failures
                .front()
                .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
            {
                w.failures.pop_front();
            }
            w.failures.push_back(now);
        }
        if s.cooldown_seconds > 0
            && (status == Some(429)
                || (server_error && w.failures.len() >= s.failure_threshold as usize))
        {
            let end = now + Duration::from_secs(s.cooldown_seconds.into());
            w.until = Some(w.until.map_or(end, |old| old.max(end)));
            w.failures.clear();
        }
    }
    pub fn view(&self, limits: &Limits) -> Vec<Value> {
        let Ok(mut windows) = self.0.lock() else {
            return vec![];
        };
        let now = Instant::now();
        limits
            .sites
            .iter()
            .filter_map(|s| {
                let w = windows.get_mut(&s.name)?;
                let wait = w.wait(s, now).as_nanos().div_ceil(1_000_000_000) as u64;
                Some(serde_json::json!({
                    "name": s.name, "wait": wait, "count": w.starts.len(), "status": w.status, "reason": w.reason, "errorAge": w.failed_at.map(|at|now.saturating_duration_since(at).as_secs()),
                    "cooling": w.until.is_some_and(|end| end > now)
                }))
            })
            .collect()
    }
}

#[derive(Default)]
pub struct Attempts(Mutex<HashMap<String, Attempt>>);
struct Attempt {
    account: String,
    index: u32,
    reported: bool,
    failed_at: Option<Instant>,
}
impl Attempts {
    pub fn clear(&self, id: &str) {
        if let Ok(mut attempts) = self.0.lock() {
            attempts.remove(id);
        }
    }
    pub fn account(&self, id: &str) -> Option<String> {
        Some(self.0.lock().ok()?.get(id)?.account.clone())
    }
    // Ignore duplicate decisions and late callbacks from previous attempts.
    fn report_once(&self, id: &str, index: u32) -> Option<String> {
        let mut attempts = self.0.lock().ok()?;
        let attempt = attempts.get_mut(id)?;
        if attempt.index != index || attempt.reported {
            return None;
        }
        attempt.reported = true;
        Some(attempt.account.clone())
    }
    // The host owns waits. Check elapsed time again after queueing and before dispatch.
    pub(super) fn within_window(
        &self,
        id: &str,
        seconds: Option<u32>,
        failure: Option<u32>,
        now: Instant,
    ) -> bool {
        let Some(cap) = seconds else { return true };
        let Ok(mut attempts) = self.0.lock() else {
            return false;
        };
        let Some(attempt) = attempts.get_mut(id) else {
            return failure.is_none();
        };
        if let Some(index) = failure {
            if index != attempt.index {
                return false;
            }
            attempt.failed_at.get_or_insert(now);
        }
        attempt.failed_at.is_none_or(|start| {
            now.saturating_duration_since(start) < Duration::from_secs(cap.into())
        })
    }
    pub fn mark(&self, id: &str, account: &str, index: u32) -> Result<(), PluginFault> {
        let mut attempts = self.0.lock().map_err(|_| denied())?;
        let failed_at = attempts.get(id).and_then(|a| a.failed_at);
        attempts.insert(
            id.into(),
            Attempt {
                account: account.into(),
                index,
                reported: false,
                failed_at,
            },
        );
        Ok(())
    }
}
impl Router {
    pub fn permitted(&self, id: &str, account: &str, charge: bool) -> bool {
        if !self.active.attempts.within_window(
            id,
            self.config.limits.recovery_seconds,
            None,
            Instant::now(),
        ) {
            return false;
        }
        let Some(site) = self.config.limits.site(account) else {
            return true;
        };
        if site.no_failover
            && self
                .active
                .attempts
                .account(id)
                .is_some_and(|a| a != account)
        {
            return false;
        }
        self.active.stations.permit(site, charge, Instant::now())
    }
    pub fn record_status(&self, id: &str, index: u32, status: Option<u16>, kind: &str) {
        if let Some(a) = self.active.attempts.report_once(id, index)
            && let Some(site) = self.config.limits.site(&a)
        {
            self.active
                .stations
                .feedback(site, status, kind, Instant::now());
        }
    }
    pub fn retry(&self, r: &RetryDecisionRequest) -> RetryDecision {
        let Some(Pool::Charity(index)) = self.active.lookup(&r.request_id) else {
            return RetryDecision::Delegate;
        };
        if r.upstream_status.is_some()
            || matches!(
                r.error_kind.as_str(),
                "transport"
                    | "timeout"
                    | "protocol"
                    | "cancelled"
                    | "continuation_recovery_required"
            )
        {
            self.record_status(
                &r.request_id,
                r.attempt_index,
                r.upstream_status,
                &r.error_kind,
            );
        }
        let window = self.config.limits.recovery_seconds;
        if !self.active.attempts.within_window(
            &r.request_id,
            window,
            Some(r.attempt_index),
            Instant::now(),
        ) || matches!(
            r.error_kind.as_str(),
            "quota_exhausted"
                | "account_pool_quota_exhausted"
                | "unauthorized"
                | "permission_denied"
                | "invalid_request"
                | "unsupported"
                | "message_too_big"
                | "cancelled"
                | "request_policy_denied"
                | "session_policy_restricted"
        ) || matches!(r.upstream_status, Some(400..=404 | 413 | 422))
            || r.remaining_deadline_ms == 0
            || r.remaining_routing_attempts == 0
            || r.send_state == SendState::Ambiguous
            || (r.send_state == SendState::Sent && !matches!(r.upstream_status, Some(400..=599)))
            || self
                .active
                .stations
                .blocked_for(&self.config, index)
                .is_some()
            || self
                .config
                .limits
                .retries
                .is_some_and(|n| r.attempt_index > n)
        {
            RetryDecision::Stop
        } else {
            RetryDecision::Delegate
        }
    }
}

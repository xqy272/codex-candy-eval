//! Durable, bounded transitions from host projections. A missing reading is never a reset.
use crate::{
    accounts, archive,
    history::{DAY, HOUR, SHORT, WEEK},
    invalid, pricing, profile, trends,
};
use gateway_plugin_sdk::{
    PluginFault,
    call::{data::QuotaFactsQuery, services::usage::*},
    client::HostClient,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const KEY: &str = "pool-monitor-v1";
const MAX_BYTES: usize = 235_000;
pub const LIMIT: usize = 100;

#[derive(Default, Serialize, Deserialize)]
pub struct Monitor {
    pub at: i64,
    constrained: BTreeSet<String>,
    since: i64,
    missing: usize,
    trimmed: bool,
    members: BTreeMap<String, Member>,
    events: VecDeque<Event>,
    // Observed increases only. Retain a small tail for accounts no longer in the directory.
    usage: VecDeque<(i64, String, String, f64)>,
}
#[derive(Default, Serialize, Deserialize)]
struct Member {
    present: bool,
    enabled: bool,
    plans: VecDeque<(i64, String)>,
    short: Option<Reading>,
    week: Option<Reading>,
}
#[derive(Serialize, Deserialize)]
struct Reading {
    at: i64,
    reset: i64,
    used: f64,
    limited: bool,
}
#[derive(Serialize, Deserialize)]
struct Event {
    id: String,
    at: i64,
    kind: String,
    plan: String,
    window: String,
    previous: Option<i64>,
    reset: Option<i64>,
    used: Option<f64>,
    restored: Option<f64>,
}
impl Event {
    fn new(id: &str, at: i64, kind: &str, plan: &str) -> Self {
        Self {
            id: id.to_owned(),
            at,
            kind: kind.to_owned(),
            plan: plan.to_owned(),
            window: String::new(),
            previous: None,
            reset: None,
            used: None,
            restored: None,
        }
    }
}
pub fn source(p: &Value) -> Option<String> {
    if pricing::paid(p) || pricing::free(p) {
        Some(p["plan"].as_str()?.trim().to_lowercase())
    } else if p["auth"] == "api_key" {
        Some("api_key".into())
    } else {
        None
    }
}
fn reading(row: &Value, key: &str, end: i64) -> Option<Reading> {
    let q = &row["quota"];
    let at = q["observed"].as_i64()?;
    let mut list = q["windows"].as_array()?.iter().filter(|w| w["key"] == key);
    let w = list.next()?;
    let reset = w["reset_at_ms"].as_i64()?;
    let used = w["used_percent"].as_f64()?;
    let seconds = if key == WEEK { 604800 } else { 18000 };
    (list.next().is_none()
        && w["window_seconds"] == seconds
        && (1..=end).contains(&at)
        && reset > at
        && (0.0..=100.).contains(&used))
    .then(|| Reading {
        at,
        reset,
        used,
        limited: w["limit_reached"] == true || used >= 100.,
    })
}

impl Monitor {
    pub fn was_paid(&self, id: &str, t: i64, fallback: bool) -> bool {
        match self.plan(id, t) {
            Some(plan) => !matches!(plan, "free" | "removed" | "api_key"),
            None => fallback,
        }
    }
    pub fn since(&self) -> i64 {
        self.since
    }
    pub fn plan(&self, id: &str, t: i64) -> Option<&str> {
        self.members
            .get(id)?
            .plans
            .iter()
            .rev()
            .find(|(at, _)| *at <= t)
            .map(|(_, p)| p.as_str())
    }
    fn observe(&mut self, rows: &[Value], end: i64) -> Result<(), PluginFault> {
        let ids: BTreeSet<_> = rows.iter().filter_map(|r| r["id"].as_str()).collect();
        if rows.len() > LIMIT || ids.len() != rows.len() {
            return Err(invalid());
        }
        if end <= self.at {
            return Ok(());
        }
        self.missing = 0;
        let mut capacity = BTreeMap::<String, (usize, usize, bool)>::new();
        for (id, m) in &mut self.members {
            if m.present && !ids.contains(id.as_str()) {
                m.present = false;
                m.plans.push_back((end, "removed".into()));
                self.events.push_back(Event::new(id, end, "removed", ""));
            }
        }
        for r in rows {
            let id = r["id"].as_str().ok_or_else(invalid)?;
            let m = self.members.entry(id.into()).or_default();
            let enabled = r["enabled"].as_bool().ok_or_else(invalid)?;
            let name = source(&r["profile"]);
            let plan = name.as_deref().filter(|p| p.len() <= 48).unwrap_or("");
            if !m.present && self.at != 0 {
                self.events.push_back(Event::new(id, end, "added", plan));
            } else if m.present && m.enabled != enabled {
                self.events.push_back(Event::new(
                    id,
                    end,
                    if enabled { "enabled" } else { "disabled" },
                    plan,
                ));
            }
            m.present = true;
            m.enabled = enabled;
            if plan.is_empty() {
                self.missing += 1;
                continue;
            }
            if m.plans.back().is_none_or(|(_, v)| v != plan) {
                if m.plans.back().is_some_and(|(_, v)| v != "removed") {
                    self.events.push_back(Event::new(id, end, "plan", plan));
                }
                m.plans.push_back((end, plan.to_owned()));
                if m.plans.len() > 24 {
                    m.plans.pop_front();
                    self.trimmed = true;
                }
                m.short = None;
                m.week = None;
            }
            if !pricing::paid(&r["profile"]) {
                continue;
            }
            let mut incomplete = false;
            for (key, field, target) in
                [(WEEK, "week", &mut m.week), (SHORT, "short", &mut m.short)]
            {
                let Some(mut new) = reading(r, key, end) else {
                    incomplete |= key == WEEK || !matches!(plan, "pro_100" | "pro_200" | "pro_500");
                    continue;
                };
                let mut exhausted = new.limited;
                if let Some(old) = target.as_ref() {
                    if new.at <= old.at {
                        continue;
                    }
                    if old.reset > new.at && old.reset.abs_diff(new.reset) <= 60_000 {
                        new.reset = old.reset;
                        if key == WEEK && new.used > old.used && new.at - old.at <= 4 * HOUR {
                            // Keep one delta per account, hour and plan. Re-reading a snapshot is idempotent.
                            let n = new.used - old.used;
                            if let Some(bucket) =
                                self.usage.iter_mut().rev().find(|(at, k, p, _)| {
                                    *at / HOUR == new.at / HOUR && k == id && p == plan
                                })
                            {
                                bucket.0 = new.at;
                                bucket.3 += n;
                            } else {
                                self.usage.push_back((new.at, id.into(), plan.into(), n));
                            }
                        }
                        if new.used < old.used {
                            new.used = old.used;
                            new.limited |= old.limited;
                        }
                        exhausted &= !old.limited;
                    } else if old.used > 0. || old.limited {
                        let early = old.reset > new.at;
                        let kind = if early && new.used < old.used {
                            "early"
                        } else if early {
                            "shift"
                        } else {
                            "reset"
                        };
                        let mut ev = Event::new(id, new.at, kind, plan);
                        ev.window = field.into();
                        ev.previous = Some(old.reset);
                        ev.reset = Some(new.reset);
                        ev.used = Some(old.used);
                        ev.restored = (old.used > new.used).then_some(old.used - new.used);
                        self.events.push_back(ev);
                    }
                }
                if exhausted {
                    let mut ev = Event::new(id, new.at, "limited", plan);
                    ev.window = field.into();
                    ev.reset = Some(new.reset);
                    ev.used = Some(new.used);
                    self.events.push_back(ev);
                }
                *target = Some(new);
            }
            self.missing += usize::from(incomplete);
            if enabled {
                let (total, limited, available) = capacity.entry(plan.to_owned()).or_default();
                *total += 1;
                if [WEEK, SHORT]
                    .iter()
                    .any(|key| reading(r, key, end).is_some_and(|q| q.reset > end && q.limited))
                {
                    *limited += 1;
                } else {
                    let usable = |key, max_age| {
                        reading(r, key, end)
                            .is_some_and(|q| !q.limited && q.reset > end && end - q.at <= max_age)
                    };
                    *available |= r["quota"]["limited"] != true
                        && usable(WEEK, DAY)
                        && (matches!(plan, "pro_100" | "pro_200" | "pro_500")
                            || usable(SHORT, HOUR / 2));
                }
            }
        }
        // Zero remaining accounts or missing readings cannot establish a recovery.
        for (plan, (total, limited, available)) in capacity {
            if total == limited && self.constrained.insert(plan.clone()) {
                self.events
                    .push_back(Event::new("", end, "constrained", &plan));
            } else if available && self.constrained.remove(&plan) {
                self.events
                    .push_back(Event::new("", end, "available", &plan));
            }
        }
        if self.since == 0 {
            self.since = end;
        }
        self.at = end;
        self.usage.retain(|(t, _, _, _)| *t > end - 7 * DAY);
        self.events.retain(|e| e.at > end - 180 * DAY);
        while self.members.len() > 200 {
            let id = self
                .members
                .iter()
                .filter(|(_, m)| !m.present)
                .min_by_key(|(_, m)| m.plans.back().map(|p| p.0))
                .ok_or_else(invalid)?
                .0
                .clone();
            self.members.remove(&id);
            self.trimmed = true;
        }
        while self.events.len() > 500 {
            self.events.pop_front();
            self.trimmed = true
        }
        while self.usage.len() > 1000 {
            self.usage.pop_front();
            self.trimmed = true
        }
        while serde_json::to_vec(&self).map_err(|_| invalid())?.len() > MAX_BYTES {
            self.trimmed = true;
            if self.usage.len() > 50 {
                self.usage.drain(..50);
            } else if self.events.len() > 20 {
                self.events.drain(..20);
            } else {
                return Err(invalid());
            }
        }
        Ok(())
    }
    pub fn removed(&self, end: i64) -> Vec<&(i64, String, String, f64)> {
        self.usage
            .iter()
            .filter(|(at, id, _, _)| {
                *at > end - 7 * DAY && *at < end && self.members.get(id).is_some_and(|m| !m.present)
            })
            .collect()
    }
}

pub async fn read(host: &HostClient) -> Result<(Option<u64>, Monitor), PluginFault> {
    let (v, data) = archive::get(host, KEY.into()).await?;
    Ok((
        v,
        if v.is_none() {
            Monitor::default()
        } else {
            serde_json::from_value(data).map_err(|_| invalid())?
        },
    ))
}
pub async fn capture(host: &HostClient, rows: &[Value], end: i64) -> Result<Value, PluginFault> {
    let (version, mut m) = read(host).await?;
    if end > m.at {
        m.observe(rows, end)?;
        archive::put(host, KEY.into(), version, json!(&m)).await?;
    }
    let risks: BTreeSet<_> = m
        .events
        .iter()
        .filter(|e| e.kind == "constrained" && e.at >= end - 7 * DAY && e.at <= end)
        .map(|e| &e.plan)
        .collect();
    Ok(json!({"removed":m.removed(end),"trimmed":m.trimmed,"at":m.at,"risks":risks}))
}

// Cold maintenance reads only already available host facts. No quota refresh or usage scan.
pub async fn poll(host: &HostClient) -> Result<(), PluginFault> {
    let accounts = accounts::account_facts(host, Some("openai".into())).await?;
    if accounts.len() > LIMIT {
        return Ok(());
    }
    let mut rows = vec![];
    for a in accounts {
        let id = &a.account_id;
        let p = profile(host, id).await;
        let quota = if p.as_ref().is_some_and(pricing::paid) {
            host.quota_details(QuotaFactsQuery {
                account_id: id.clone(),
            })
            .await
            .ok()
            .filter(|q| q.account_id == *id && q.schema_version == 1)
            .map(|q| json!({"observed":q.observed_at_ms,"windows":q.windows,"limited":q.limit_reached}))
        } else {
            None
        };
        rows.push(json!({"id":id,"enabled":a.enabled,"profile":p,"quota":quota,"name":accounts::account_label(&a)}));
    }
    let end = accounts::now_ms();
    capture(host, &rows, end).await?;
    archive::capture(host, &rows).await
}

#[derive(Default)]
struct Summary {
    traffic: trends::Traffic,
    delivered: u64,
    known: u64,
    usd: f64,
    prewarm: u64,
    failed: u64,
    uncached: u128,
    output: u128,
    metered: u64,
}
impl Summary {
    fn add(&mut self, r: &UsageRecordFact) {
        let d = &r.data;
        if r.request_kind.as_deref() == Some("prewarm") {
            self.prewarm += 1;
            return;
        }
        if r.request_counted {
            self.traffic.record(d);
            self.failed += u64::from(d.outcome == UsageOutcome::Failed);
        }
        if r.usage_counted {
            self.delivered += 1;
            if let UsageCost::Known {
                amount, currency, ..
            } = &d.cost
                && currency.eq_ignore_ascii_case("USD")
                && let Ok(n) = amount.parse::<f64>()
                && n.is_finite()
            {
                self.known += 1;
                self.usd += n;
            }
            if let (Some(i), Some(c), Some(o)) = (
                d.tokens.input_tokens,
                d.tokens.cached_input_tokens,
                d.tokens.output_tokens,
            ) && i.0 >= c.0
            {
                self.uncached += u128::from(i.0 - c.0);
                self.output += u128::from(o.0);
                self.metered += 1;
            }
        }
    }
    fn finish(self, id: String) -> Value {
        json!({"id":id,"traffic":self.traffic.finish(),"delivered":self.delivered,"known":self.known,"usd":self.usd,
            "prewarm":self.prewarm,"failed":self.failed,"uncached":self.uncached,"output":self.output,"metered":self.metered})
    }
}
pub async fn report(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Scope {
        end: i64,
        days: i64,
    }
    let Scope { end, days } = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let now = accounts::now_ms();
    if !(now - HOUR..=now).contains(&end) || !matches!(days, 1 | 7 | 14) {
        return Err(invalid());
    }
    let (_, m) = read(host).await?;
    let accounts = accounts::account_facts(host, Some("openai".into())).await?;
    let ids: BTreeSet<_> = accounts.iter().map(|a| a.account_id.as_str()).collect();
    let mut sources = BTreeMap::<String, Summary>::new();
    let mut quality = BTreeMap::<String, Summary>::new();
    let mut inferred = 0;
    let start = end - days * DAY;
    let partial = trends::scan(host, start, end, None, None, |r| {
        let id = r.data.account_ref.as_deref().unwrap_or("");
        let source = m.plan(id, r.data.started_at_ms).unwrap_or_else(|| {
            if let Some(s) = m.members.get(id).and_then(|a| a.plans.front())
                && ids.contains(id)
                && !matches!(s.1.as_str(), "removed" | "free")
            {
                inferred += 1;
                return &s.1;
            }
            "unknown"
        });
        sources.entry(source.into()).or_default().add(&r);
        if !id.is_empty() && ids.contains(id) {
            quality.entry(id.into()).or_default().add(&r);
        }
    })
    .await?;
    let summarize = |rows: BTreeMap<String, Summary>| {
        rows.into_iter()
            .map(|(id, s)| s.finish(id))
            .collect::<Vec<_>>()
    };
    let bytes = serde_json::to_vec(&m).map_err(|_| invalid())?.len();
    let mut events: Vec<_> = m
        .events
        .iter()
        .filter(|e| (start..end).contains(&e.at))
        .collect();
    events.sort_by_key(|e| std::cmp::Reverse(e.at));
    Ok(
        json!({"end":end,"days":days,"at":m.at,"since":m.since,"missing":m.missing,"trimmed":m.trimmed,
        "bytes":bytes,"limit":MAX_BYTES,"events":events,"partial":partial,"inferred":inferred,
        "quality":summarize(quality),"sources":summarize(sources)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(at: i64, used: f64, reset: i64) -> Value {
        json!({"id":"a","enabled":true,"profile":{"auth":"oauth","plan":"plus"},"quota":{"observed":at,"windows":[{"key":WEEK,"window_seconds":604800,"used_percent":used,"reset_at_ms":reset}]}})
    }
    #[test]
    fn repeated_snapshots_and_rollbacks_do_not_inflate_retired_load() {
        let mut m = Monitor::default();
        for (at, used) in [(1, 65.), (2, 75.), (3, 70.), (4, 100.), (5, 100.)] {
            m.observe(&[row(at, used, DAY)], at).unwrap();
        }
        m.observe(&[row(3, 0., DAY)], 3).unwrap();
        assert_eq!(m.events.iter().filter(|e| e.kind == "limited").count(), 1);
        m.observe(&[], 6).unwrap();
        assert_eq!(m.removed(7).iter().map(|r| r.3).sum::<f64>(), 35.);
        assert!(m.was_paid("a", 4, false));
        assert!(!m.was_paid("a", 7, true));
        m.observe(&[], 7 * DAY + 10).unwrap();
        assert!(m.removed(7 * DAY + 10).is_empty());
    }
    #[test]
    fn downgrade_reactivation_and_restart_retain_paid_segments() {
        let mut m = Monitor::default();
        m.observe(&[row(1, 83., DAY)], 1).unwrap();
        m.observe(&[row(2, 0., 2 * DAY)], 2).unwrap();
        assert_eq!(m.events[0].kind, "early");
        assert_eq!(m.events[0].restored, Some(83.));
        assert!(m.usage.is_empty());
        let mut free = row(3, 0., 3 * DAY);
        free["profile"]["plan"] = json!("free");
        m.observe(&[free], 3).unwrap();
        let mut m: Monitor = serde_json::from_value(json!(m)).unwrap();
        m.observe(&[row(4, 0., 4 * DAY)], 4).unwrap();
        assert!(m.was_paid("a", 2, false));
        assert!(!m.was_paid("a", 3, true));
        assert!(m.was_paid("a", 4, false));
        assert_eq!(m.events.len(), 3);
    }
    #[test]
    fn partial_windows_do_not_end_a_plan_wide_constraint() {
        let mut m = Monitor::default();
        m.observe(&[row(1, 100., DAY)], 1).unwrap();
        m.observe(&[row(2, 0., 2 * DAY)], 2).unwrap();
        assert!(m.constrained.contains("plus"));
        let mut r = row(3, 1., 2 * DAY);
        r["quota"]["windows"].as_array_mut().unwrap().push(
            json!({"key":SHORT,"reset_at_ms":4*HOUR,"used_percent":5,"window_seconds":18000}),
        );
        m.observe(&[r], 3).unwrap();
        assert!(!m.constrained.contains("plus"));
        assert_eq!(m.events.back().unwrap().kind, "available");
    }
    #[test]
    fn missing_and_duplicate_windows_do_not_generate_resets() {
        let mut m = Monitor::default();
        m.observe(&[row(1, 60., DAY)], 1).unwrap();
        let mut r = row(2, 0., 2 * DAY);
        let dup = r["quota"]["windows"][0].clone();
        r["quota"]["windows"].as_array_mut().unwrap().push(dup);
        m.observe(&[r], 2).unwrap();
        assert!(m.events.is_empty());
        assert!(m.observe(&[row(3, 0., DAY), row(3, 0., DAY)], 3).is_err());
    }
}

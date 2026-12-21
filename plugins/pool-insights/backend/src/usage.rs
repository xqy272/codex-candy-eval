//! Aggregate narrow facts in memory. No prompts, pricing, cache keys or request IDs leave this call.
use crate::history::{DAY, HOUR};
use gateway_plugin_sdk::{PluginFault, call::services::usage::*, client::HostClient};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    requests: u64,
    counted: u64,
    comparable: u64,
    unknown: u64,
    invalid: u64,
    failed: u64,
    recovered: u64,
    known_input: u128,
    input: u128,
    cached: u128,
}

impl Counts {
    fn add(&mut self, r: &UsageRecordFact) {
        self.requests += u64::from(r.request_counted);
        self.recovered += u64::from(r.recovered);
        self.failed += u64::from(matches!(
            r.data.outcome,
            UsageOutcome::Failed | UsageOutcome::Cancelled | UsageOutcome::Incomplete
        ));
        if !r.usage_counted {
            return;
        }
        self.counted += 1;
        let t = &r.data.tokens;
        self.known_input += u128::from(t.input_tokens.unwrap_or_default().0);
        match (t.input_tokens, t.cached_input_tokens) {
            (Some(i), Some(c)) if c <= i => {
                self.comparable += 1;
                self.input += u128::from(i.0);
                self.cached += u128::from(c.0);
            }
            (Some(_), Some(_)) => self.invalid += 1,
            _ => self.unknown += 1,
        }
    }
}

#[derive(Default, Serialize)]
struct Activity {
    last: i64,
    succeeded: u64,
    hours: [u64; 24],
    // Sparse exceptions keyed by the existing rolling hour. Most requests
    // succeed, so the common case needs no extra buckets.
    issues: BTreeMap<usize, [u32; 2]>,
}

impl Activity {
    fn record(&mut self, d: &UsageRecordData, end: i64) {
        let at = d.started_at_ms;
        if !(end - DAY..end).contains(&at) {
            return;
        }
        let success = d.outcome == UsageOutcome::Succeeded;
        self.last = self.last.max(at);
        self.succeeded += u64::from(success);
        let i = ((at - (end - DAY)) / HOUR) as usize;
        self.hours[i] += 1;
        if !success {
            let [failed, pending] = self.issues.entry(i).or_default();
            if d.outcome == UsageOutcome::Running {
                *pending += 1
            } else {
                *failed += 1
            }
        }
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    minimum: u64,
    offset: u64,
    ids: Option<HashSet<String>>,
}

type Group = (String, String, String, String, u8);
struct Hit {
    at: i64,
    group: usize,
    input: u64,
    cached: u64,
    recovered: bool,
}
#[derive(Default)]
struct Scan {
    ids: HashSet<String>,
    duplicates: u64,
    total: Counts,
    activity: BTreeMap<String, Activity>,
    groups: BTreeMap<Group, (usize, Counts)>,
    hours: BTreeMap<i64, Counts>,
    page: Page,
    hits: Vec<Hit>,
}

impl Scan {
    fn add(&mut self, r: UsageRecordFact, allowed: &HashSet<String>, end: i64) {
        if !self.ids.insert(r.id.clone()) {
            self.duplicates += 1;
            return;
        }
        let d = &r.data;
        let model = d.model.as_deref().unwrap_or("未知");
        let account = d
            .account_ref
            .as_ref()
            .filter(|v| allowed.contains(*v))
            .cloned()
            .unwrap_or_default();
        if r.request_counted && !account.is_empty() {
            self.activity
                .entry(account.clone())
                .or_default()
                .record(d, end);
        }
        let size = match d.tokens.input_tokens.map(|v| v.0) {
            None => 0,
            Some(0..=9999) => 1,
            Some(10000..=99999) => 2,
            _ => 3,
        };
        let group = (
            d.client_key_ref.clone(),
            model.into(),
            d.client_transport.clone(),
            account.clone(),
            size,
        );
        let index = self.groups.len();
        let (index, counts) = self
            .groups
            .entry(group)
            .or_insert_with(|| (index, Counts::default()));
        counts.add(&r);
        self.hours
            .entry((d.started_at_ms - (end - DAY)).div_euclid(HOUR))
            .or_default()
            .add(&r);
        self.total.add(&r);
        if r.usage_counted
            && let (Some(i), Some(c)) = (d.tokens.input_tokens, d.tokens.cached_input_tokens)
            && i.0 >= self.page.minimum.max(10000)
            && self
                .page
                .ids
                .as_ref()
                .is_none_or(|ids| ids.contains(&account))
            && u128::from(c.0) * 2 < u128::from(i.0)
        {
            self.hits.push(Hit {
                at: d.started_at_ms,
                group: *index,
                input: i.0,
                cached: c.0,
                recovered: r.recovered,
            });
        }
    }
    fn newest(&mut self) -> Vec<Value> {
        // CPR 3.65 streams (started_at, id) ascending. Keep the source order for ties
        // before reversing, so the last matching request is first across page boundaries.
        if !self.hits.is_sorted_by_key(|h| h.at) {
            self.hits.sort_by_key(|h| h.at);
        }
        let mut groups: Vec<_> = self.groups.iter().collect();
        groups.sort_unstable_by_key(|(_, (index, _))| *index);
        self.hits
            .iter()
            .rev()
            .skip(self.page.offset as usize)
            .take(100)
            .map(|h| {
                let (key, model, transport, account, _) = groups[h.group].0;
                json!({"time":h.at,"key":key,"model":model,"transport":transport,"account":account,
           "input":h.input,"cached":h.cached,"recovered":h.recovered})
            })
            .collect()
    }
}

async fn statistics(
    host: &HostClient,
    filter: UsageReadFilter,
) -> Result<Option<u64>, PluginFault> {
    let mut reader = host
        .query_usage_statistics(QueryUsageStatistics {
            filter,
            group_by: UsageGrouping::KeyModel,
            batch_size: Some(32),
        })
        .await?;
    let result = reader.next_batch().await;
    reader.close().await?;
    Ok(result?.and_then(|batch| {
        batch.items.into_iter().find_map(|item| match item {
            UsageReadItem::Statistics(s) if s.group.is_none() => {
                Some(s.metrics.native_request_count.0)
            }
            _ => None,
        })
    }))
}

// A completed request exactly at the observation is already in that reading.
// A reset starts a new period, including completions at the boundary.
fn cutoff(at: i64, end: i64, reset: Option<i64>, duration: i64) -> i64 {
    match reset {
        Some(r) if r > at && r <= end => r + (end - r) / duration * duration,
        _ => at + 1,
    }
}

#[derive(Default, Serialize)]
struct Pending {
    work: BTreeMap<String, u128>,
    unknown: bool,
}

impl Pending {
    fn record(&mut self, r: &UsageRecordFact, end: i64, all_keys: bool) {
        let d = &r.data;
        if !all_keys
            || !r.usage_counted
            || !d
                .completed_at_ms
                .is_some_and(|v| v >= d.started_at_ms && v <= end)
        {
            self.unknown = true;
            return;
        }
        let Some(work) = crate::economics::workload(d).filter(|v| *v > 0) else {
            self.unknown = true;
            return;
        };
        let model = d
            .model
            .as_deref()
            .filter(|m| m.len() <= 160)
            .unwrap_or_default();
        let group = format!("{} · {}", model, crate::economics::service_tier(d));
        if self.work.len() >= 32 && !self.work.contains_key(&group) {
            self.unknown = true;
            return;
        }
        *self.work.entry(group).or_default() += work;
    }
}

pub async fn since_observation(
    host: &HostClient,
    id: &str,
    at: i64,
    end: i64,
    details: &Value,
    all_keys: bool,
) -> Option<Value> {
    let start = |key: &str, duration| {
        let reset = details["windows"]
            .as_array()?
            .iter()
            .find(|w| w["key"] == key)?["reset_at_ms"]
            .as_i64();
        Some(cutoff(at, end, reset, duration))
    };
    let mut windows = [
        (
            "week",
            start(crate::history::WEEK, 7 * DAY),
            Pending::default(),
        ),
        (
            "short",
            start(crate::history::SHORT, 5 * HOUR),
            Pending::default(),
        ),
    ];
    let mut seen = HashSet::new();
    let filter = UsageReadFilter {
        routing_group_ref: None,
        records: UsageRecordFilter {
            start_ms: at - HOUR,
            end_ms: end,
            provider: Some("openai".into()),
            model: None,
            account_ref: Some(id.to_owned()),
            client_key_ref: None,
        },
    };
    let mut reader = host
        .scan_usage_records(ScanUsageRecords {
            filter,
            batch_size: Some(128),
        })
        .await
        .ok()?;
    let mut complete = false;
    'scan: for _ in 0..32 {
        match reader.next_batch().await {
            Ok(None) => {
                complete = true;
                break;
            }
            Ok(Some(batch)) => {
                for item in batch.items {
                    let UsageReadItem::Record(r) = item else {
                        break 'scan;
                    };
                    let d = &r.data;
                    if d.account_ref.as_deref() != Some(id)
                        || d.provider.as_deref() != Some("openai")
                    {
                        break 'scan;
                    }
                    if !seen.insert(r.id.clone()) {
                        continue;
                    }
                    for (_, from, pending) in &mut windows {
                        if from.is_some_and(|t| {
                            d.completed_at_ms.is_none_or(|v| v >= t) || d.started_at_ms >= t
                        }) {
                            pending.record(&r, end, all_keys);
                        }
                    }
                }
            }
            Err(_) => break,
        }
    }
    reader.close().await.ok()?;
    complete.then(|| {
        Value::Object(
            windows
                .into_iter()
                .filter_map(|(k, from, v)| from.map(|_| (k.to_owned(), json!(v))))
                .collect(),
        )
    })
}

#[test]
fn projection_excludes_observed_completions_and_restarts_at_last_reset() {
    assert_eq!(cutoff(10, 14, Some(15), 5), 11);
    assert_eq!(cutoff(10, 15, Some(15), 5), 15);
    assert_eq!(cutoff(10, 27, Some(15), 5), 25);
}

pub async fn analyze(
    host: &HostClient,
    key: Option<String>,
    allowed: HashSet<String>,
    end: i64,
    page: Option<Page>,
) -> Result<Value, PluginFault> {
    if let Some(p) = &page
        && (!matches!(p.minimum, 10000 | 100000)
            || p.offset >= 200000
            || p.ids
                .as_ref()
                .is_some_and(|ids| ids.contains("") || !ids.is_subset(&allowed)))
    {
        return Err(crate::invalid());
    }
    let filter = UsageReadFilter {
        routing_group_ref: None,
        records: UsageRecordFilter {
            start_ms: end - DAY,
            end_ms: end,
            provider: Some("openai".into()),
            model: None,
            account_ref: None,
            client_key_ref: key.clone(),
        },
    };
    let details = page.is_some();
    let native = if details {
        None
    } else {
        statistics(host, filter.clone()).await.ok().flatten()
    };
    let mut reader = host
        .scan_usage_records(ScanUsageRecords {
            filter,
            batch_size: Some(512),
        })
        .await?;
    let mut scan = Scan {
        page: page.unwrap_or_default(),
        ..Default::default()
    };
    let mut partial = false;
    'scan: loop {
        match reader.next_batch().await {
            Ok(Some(batch)) => {
                for item in batch.items {
                    if let UsageReadItem::Record(r) = item {
                        if key.as_ref().is_some_and(|k| k != &r.data.client_key_ref)
                            || !(end - DAY..end).contains(&r.data.started_at_ms)
                            || r.data.provider.as_deref() != Some("openai")
                        {
                            partial = true;
                            continue;
                        }
                        scan.add(*r, &allowed, end);
                        if scan.groups.len() >= 1500 || scan.ids.len() >= 200_000 {
                            partial = true;
                            break 'scan;
                        }
                    }
                }
            }
            Ok(None) => break,
            Err(_) => {
                partial = true;
                break;
            }
        }
    }
    reader.close().await?;
    let anomalies = scan.newest();
    if details {
        return Ok(
            json!({"anomalies":anomalies,"anomalyCount":scan.hits.len(),"partial":partial,"end":end}),
        );
    }
    let groups:Vec<_>=scan.groups.into_iter().map(|((key,model,transport,account,size),(_,counts))|json!({
        "key":key,"model":model,"transport":transport,"account":account,"size":size,"counts":counts
    })).collect();
    Ok(
        json!({"end":end,"partial":partial,"nativeRequests":native,"total":scan.total,"unique":scan.ids.len(),
        "duplicates":scan.duplicates,"groups":groups,"activity":scan.activity,"hours":scan.hours,"anomalies":anomalies,"anomalyCount":scan.hits.len()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rolling_hours_exclude_the_cutoff_and_pending_is_not_failed() {
        let mut a = Activity::default();
        let end = DAY + 12345;
        for (ago, outcome) in [
            (12 * HOUR + 1, UsageOutcome::Succeeded),
            (12 * HOUR, UsageOutcome::Failed),
            (12 * HOUR - HOUR / 4, UsageOutcome::Cancelled),
            (1, UsageOutcome::Running),
            (2, UsageOutcome::Succeeded),
            (3, UsageOutcome::Incomplete),
            (0, UsageOutcome::Succeeded),
        ] {
            let mut d = crate::pricing::tests::request(end - ago);
            d.outcome = outcome;
            a.record(&d, end);
        }
        assert_eq!(a.hours.iter().sum::<u64>(), 6);
        assert_eq!(a.succeeded, 2);
        assert_eq!(a.hours[11], 1);
        assert_eq!(a.hours[12], 2);
        assert_eq!(a.hours[23], 3);
        assert_eq!(a.issues, BTreeMap::from([(12, [2, 0]), (23, [1, 1])]));
        assert_eq!(a.last, end - 1);
    }
    #[test]
    fn eligibility_and_weighted_inputs() {
        let mut scan = Scan::default();
        for (id, i, c, valid) in [
            ("1", 100000, Some(95000), true),
            ("2", 300000, Some(120000), true),
            ("2", 300000, Some(120000), true),
            ("3", 50000, None, true),
            ("4", 100000, Some(0), false),
            ("5", 10, Some(11), true),
        ] {
            let row = UsageRecordFact {
                id: id.into(),
                usage_counted: valid,
                request_counted: valid,
                recovered: !valid,
                user_agent: None,
                reasoning_effort: None,
                subagent_kind: None,
                request_kind: None,
                routing_scope: None,
                routing_group_refs: vec![],
                data: UsageRecordData {
                    client_key_ref: "k".into(),
                    provider: Some("openai".into()),
                    account_ref: Some(if id == "5" { "outside" } else { "visible" }.into()),
                    requested_model: None,
                    model: None,
                    protocol: String::new(),
                    operation: String::new(),
                    endpoint: String::new(),
                    client_transport: "ws".into(),
                    service_tier: None,
                    started_at_ms: 1,
                    completed_at_ms: None,
                    outcome: UsageOutcome::Succeeded,
                    cost: UsageCost::Unavailable,
                    tokens: UsageTokens {
                        input_tokens: Some(UsageCount(i)),
                        cached_input_tokens: c.map(UsageCount),
                        ..Default::default()
                    },
                },
            };
            if id == "1" {
                let mut pending = Pending::default();
                pending.record(&row, DAY, true);
                assert!(pending.unknown);
                let mut completed = row.clone();
                completed.data.completed_at_ms = Some(30);
                completed.data.model = Some("demo".into());
                completed.data.tokens.output_tokens = Some(UsageCount(50));
                let mut scoped = Pending::default();
                scoped.record(&completed, DAY, false);
                assert!(scoped.unknown && scoped.work.is_empty());
                let mut full = Pending::default();
                full.record(&completed, DAY, true);
                assert!(!full.unknown);
                assert_eq!(full.work["demo · Standard"], 5050);
            }
            if id == "2" {
                let mut paged = Scan {
                    page: Page {
                        minimum: 100000,
                        offset: 100,
                        ids: Some(HashSet::from(["visible".into()])),
                    },
                    ..Default::default()
                };
                let allowed = HashSet::from(["visible".into(), "other".into()]);
                for i in 0..103 {
                    let mut sample = row.clone();
                    sample.id = i.to_string();
                    sample.data.started_at_ms = 1 + (i * 17) % 103;
                    if i == 0 {
                        sample.data.account_ref = Some("other".into());
                    }
                    if i == 1 {
                        sample.data.tokens.input_tokens = Some(UsageCount(20000));
                        sample.data.tokens.cached_input_tokens = Some(UsageCount(0));
                    }
                    paged.add(sample, &allowed, DAY);
                }
                assert_eq!(paged.hits.len(), 101);
                let oldest = paged.newest();
                paged.page.offset = 0;
                let newest = paged.newest();
                assert_eq!(newest.len(), 100);
                assert_eq!(newest[0]["time"], 103);
                assert!(
                    newest
                        .windows(2)
                        .all(|w| w[0]["time"].as_i64() > w[1]["time"].as_i64())
                );
                assert!(newest.last().unwrap()["time"].as_i64() > oldest[0]["time"].as_i64());
                assert_eq!(oldest[0]["time"], 2);
                paged.page.offset = 100;
                assert_eq!(paged.newest().len(), 1);
            }
            scan.add(row, &HashSet::from(["visible".to_owned()]), DAY);
        }
        assert_eq!(scan.activity.len(), 1);
        let a = &scan.activity["visible"];
        assert_eq!((a.last, a.succeeded, a.hours[0]), (1, 3, 3));
        let t = scan.total;
        assert_eq!(
            (
                t.counted,
                t.comparable,
                t.unknown,
                t.invalid,
                t.recovered,
                scan.duplicates
            ),
            (4, 2, 1, 1, 1, 1)
        );
        assert_eq!(
            (
                t.input,
                t.cached,
                t.input - t.cached,
                t.cached * 10000 / t.input
            ),
            (400000, 215000, 185000, 5375)
        );
        assert_eq!(scan.hits.len(), 1);
    }
}

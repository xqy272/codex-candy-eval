//! Hourly aggregates. No prompts, raw records or request IDs cross the bridge.
use crate::{
    economics::{self, Completion, Coverage},
    history::{self, DAY, HOUR},
    invalid, pricing,
};
use gateway_plugin_sdk::{PluginFault, call::services::usage::*, client::HostClient};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub async fn scan(
    host: &HostClient,
    start: i64,
    end: i64,
    key: Option<String>,
    account: Option<String>,
    mut visit: impl FnMut(UsageRecordFact),
) -> Result<bool, PluginFault> {
    let mut reader = host
        .scan_usage_records(ScanUsageRecords {
            filter: UsageReadFilter {
                routing_group_ref: None,
                records: UsageRecordFilter {
                    start_ms: start,
                    end_ms: end,
                    client_key_ref: key.clone(),
                    account_ref: account.clone(),
                    provider: Some("openai".into()),
                    model: None,
                },
            },
            batch_size: Some(512),
        })
        .await?;
    let mut seen = HashSet::new();
    let mut partial = true;
    'pages: for _ in 0..1024 {
        match reader.next_batch().await {
            Ok(None) => {
                partial = false;
                break;
            }
            Err(_) => break,
            Ok(Some(batch)) => {
                for item in batch.items {
                    let UsageReadItem::Record(row) = item else {
                        break 'pages;
                    };
                    let d = &row.data;
                    if !(start..end).contains(&d.started_at_ms)
                        || d.provider.as_deref() != Some("openai")
                        || key.as_ref().is_some_and(|k| k != &d.client_key_ref)
                        || account
                            .as_ref()
                            .is_some_and(|id| Some(id) != d.account_ref.as_ref())
                    {
                        break 'pages;
                    }
                    if seen.insert(row.id.clone()) {
                        visit(*row)
                    }
                    if seen.len() >= 200_000 {
                        break 'pages;
                    }
                }
            }
        }
    }
    reader.close().await?;
    Ok(partial)
}

#[derive(Default)]
pub(crate) struct Traffic {
    requests: usize,
    success: usize,
    delays: Vec<i64>,
    tokens: u128,
    elapsed: u128,
    input: u128,
    cached: u128,
    measured: usize,
}
impl Traffic {
    pub(crate) fn record(&mut self, d: &UsageRecordData) {
        self.requests += 1;
        if d.outcome != UsageOutcome::Succeeded {
            return;
        }
        self.success += 1;
        let t = &d.tokens;
        if let (Some(i), Some(c)) = (t.input_tokens, t.cached_input_tokens)
            && c <= i
        {
            self.input += u128::from(i.0);
            self.cached += u128::from(c.0);
        }
        if let Some(ms) = d
            .completed_at_ms
            .and_then(|end| end.checked_sub(d.started_at_ms))
            .filter(|v| *v > 0)
        {
            self.delays.push(ms);
            if let Some(n) = t.output_tokens {
                self.tokens += u128::from(n.0);
                self.elapsed += ms as u128;
                self.measured += 1;
            }
        }
    }
    pub(crate) fn finish(mut self) -> Value {
        self.delays.sort_unstable();
        let percentile = |p: usize| {
            self.delays
                .get((self.delays.len() * p).div_ceil(100).saturating_sub(1))
                .copied()
        };
        json!({"requests":self.requests,"success":self.success,"p50":percentile(50),"p95":percentile(95),
            "measured":self.measured,"timed":self.delays.len(),
            "speed":(self.elapsed>0).then(||1000.*self.tokens as f64/self.elapsed as f64),
            "cache":(self.input>0).then(||100.*self.cached as f64/self.input as f64)})
    }
}

#[derive(Default, Clone, Copy)]
struct ValueSample {
    points: f64,
    reference: f64,
    base: f64,
}
impl ValueSample {
    fn add(&mut self, v: Self) {
        self.points += v.points;
        self.reference += v.reference;
        self.base += v.base
    }
    fn estimate(self, base: bool) -> f64 {
        100. * if base { self.base } else { self.reference } / self.points
    }
}
fn median(samples: &[ValueSample], base: bool) -> Option<f64> {
    let mut eligible: Vec<_> = samples.iter().filter(|s| s.points >= 5.).collect();
    eligible.sort_by(|a, b| a.estimate(base).total_cmp(&b.estimate(base)));
    let threshold = eligible.iter().map(|v| v.points).sum::<f64>() / 2.;
    let mut weight = 0.;
    for v in eligible {
        weight += v.points;
        if weight >= threshold {
            return Some(v.estimate(base));
        }
    }
    None
}
#[derive(Default)]
struct Plan {
    hourly: BTreeMap<i64, ValueSample>,
    recent: BTreeMap<(String, i64), ValueSample>,
    ids: BTreeSet<String>,
}
impl Plan {
    fn finish(self) -> Value {
        let eligible: Vec<_> = self
            .recent
            .values()
            .copied()
            .filter(|s| s.points >= 5.)
            .collect();
        let accounts = self
            .recent
            .iter()
            .filter(|(_, s)| s.points >= 5.)
            .map(|((id, _), _)| id)
            .collect::<BTreeSet<_>>()
            .len();
        let hours:Vec<_>=self.hourly.into_iter().map(|(i,s)|{
            json!({"index":i,"points":s.points,"reference":(s.points>=5.).then(||s.estimate(false)),"base":(s.points>=5.).then(||s.estimate(true))})
        }).collect();
        json!({"hours":hours,"accounts":accounts,"cycles":eligible.len(),"participating":self.ids.len(),
            "reference":median(&eligible,false),"base":median(&eligible,true)})
    }
}

pub async fn report(
    host: &HostClient,
    ids: Vec<String>,
    key: Option<String>,
    end: i64,
    days: u8,
    window: &str,
    model: Option<String>,
) -> Result<Value, PluginFault> {
    let quota = window != "traffic";
    if !(1..=30).contains(&days)
        || !matches!(window, "week" | "short" | "traffic")
        || quota && key.is_some()
    {
        return Err(invalid());
    }
    let start = end - i64::from(days) * DAY;
    let profiles = economics::profiles(host, &ids).await?;
    let mut plans = BTreeMap::new();
    for id in &ids {
        let p = profiles.get(id).unwrap_or(&Value::Null);
        if quota && !pricing::paid(p) {
            continue;
        }
        let name = if p["auth"] == "api_key" {
            "API Key".to_owned()
        } else {
            p["plan"]
                .as_str()
                .unwrap_or("未知套餐")
                .trim()
                .to_lowercase()
        };
        plans.insert(id.clone(), name);
    }
    let mut traffic = BTreeMap::<String, BTreeMap<i64, Traffic>>::new();
    let mut totals = BTreeMap::<String, Traffic>::new();
    let mut models = BTreeSet::new();
    let mut completions = BTreeMap::<String, Vec<Completion>>::new();
    let (version, mut ledger) = if quota {
        pricing::read(host).await?
    } else {
        (None, pricing::Ledger::default())
    };
    if quota {
        ledger.preview(host).await
    }
    // Keep the optional preview inside the rolling billing window. Do not
    // backfill older history with a price that was only saved recently.
    let estimated_before = ledger.extend_preview(start.max(end - 7 * DAY));
    let partial = scan(host, start, end, key, None, |r| {
        let d = &r.data;
        let Some(id) = d.account_ref.as_ref() else {
            return;
        };
        let Some(plan) = plans.get(id) else { return };
        if let Some(m) = &d.model
            && models.len() < 500
        {
            models.insert(m.clone());
        }
        if !quota && r.request_counted {
            if model.is_some() && model != d.model {
                return;
            }
            let index = (d.started_at_ms - start) / HOUR;
            traffic
                .entry(plan.clone())
                .or_default()
                .entry(index)
                .or_default()
                .record(d);
            totals.entry(plan.clone()).or_default().record(d);
        }
        if quota
            && r.usage_counted
            && let Some(at) = d
                .completed_at_ms
                .filter(|t| *t >= d.started_at_ms && *t < end)
        {
            completions.entry(id.clone()).or_default().push(Completion {
                at,
                model: d.model.clone().unwrap_or_default(),
                quote: ledger.quote(d),
                tokens: [0; 3],
                tier: "",
                workload: None,
            });
        }
    })
    .await?;
    let mut lines = BTreeMap::<String, Value>::new();
    let mut skipped = 0;
    let mut coverage = Coverage::default();
    if !quota {
        for (plan, hours) in traffic {
            let values: Vec<_> = hours
                .into_iter()
                .map(|(i, v)| {
                    let mut row = v.finish();
                    row["index"] = json!(i);
                    row
                })
                .collect();
            lines.insert(
                plan.clone(),
                json!({"hours":values,"total":totals.remove(&plan).unwrap_or_default().finish()}),
            );
        }
    } else if !partial {
        let mut groups = BTreeMap::<String, Plan>::new();
        let bucket = if window == "week" {
            history::WEEK
        } else {
            history::SHORT
        };
        for (id, facts) in completions {
            let h = history::range(host, &id, bucket, start, end, false).await;
            if h.read_incomplete {
                skipped += 1;
                continue;
            }
            let name = &plans[&id];
            let group = groups.entry(name.clone()).or_default();
            economics::matched_blocks(
                name,
                h.spans,
                facts,
                start,
                &mut coverage,
                |span, matched| {
                    // Attribute only complete blocks to a model. Never split a mixed quota jump.
                    if model
                        .as_ref()
                        .is_some_and(|m| matched.iter().any(|v| &v.model != m))
                    {
                        return;
                    }
                    let mut value = ValueSample {
                        points: span.delta,
                        ..Default::default()
                    };
                    for q in matched.iter().filter_map(|f| f.quote.as_ref()) {
                        value.reference += q.reference;
                        value.base += q.base;
                    }
                    group.ids.insert(id.clone());
                    group
                        .hourly
                        .entry((span.end - start) / HOUR)
                        .or_default()
                        .add(value);
                    if span.start >= end - 12 * HOUR {
                        group
                            .recent
                            .entry((id.clone(), span.reset))
                            .or_default()
                            .add(value);
                    }
                },
            );
        }
        for (name, group) in groups {
            lines.insert(name, group.finish());
        }
    }
    Ok(
        json!({"start":start,"end":end,"lines":lines,"models":models,"partial":partial,"version":version,
        "estimatedBefore":estimated_before,"skipped":skipped,"coverage":coverage,"missing":ids.len()-profiles.len()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weighted_median_cycle_floor_and_hour_floor() {
        let a = ValueSample {
            points: 6.,
            reference: 6.,
            base: 3.,
        };
        let b = ValueSample {
            points: 30.,
            reference: 60.,
            base: 9.,
        };
        let tiny = ValueSample {
            points: 1.,
            reference: 11.,
            base: 2.,
        };
        assert_eq!(median(&[a, b, tiny], false), Some(200.));
        assert_eq!(median(&[a, b, tiny], true), Some(30.));
        assert_eq!(median(&[tiny], true), None);
        let mut g = Plan::default();
        g.hourly.insert(2, tiny);
        g.recent.insert(("a".into(), 1234), a);
        let v = g.finish();
        assert_eq!(v["accounts"], 1);
        assert!(v["hours"][0]["reference"].is_null());
    }
    #[test]
    fn speed_is_ratio_of_totals_and_latency_is_nearest_rank() {
        let t = Traffic {
            requests: 4,
            success: 3,
            delays: vec![5000, 1000, 2000],
            tokens: 150,
            elapsed: 6000,
            measured: 2,
            ..Default::default()
        }
        .finish();
        assert_eq!(t["speed"], 25.);
        assert_eq!(t["p50"], 2000);
        assert_eq!(t["p95"], 5000);
        assert!(t["cache"].is_null());
        assert!(Traffic::default().finish()["speed"].is_null());
    }
}

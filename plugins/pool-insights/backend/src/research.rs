//! Model capacity is measured in quota points. The two price books are independent overlays.
use crate::{
    economics::{self, Coverage},
    history::{self, DAY, HOUR, Span},
    invalid, pricing, trends,
};
use gateway_plugin_sdk::{PluginFault, call::services::usage::UsageRecordData, client::HostClient};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_GROUPS: usize = 256;
const MAX_ROWS: usize = 3000;
const WEEK: i64 = 7 * DAY;

#[derive(Serialize, Ord, PartialOrd, PartialEq, Eq)]
struct Group {
    plan: String,
    model: String,
    tier: String,
}

fn tier(value: &str) -> String {
    let normalized = value.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "" | "default" => "standard".into(),
        "priority" => "fast".into(),
        _ => normalized,
    }
}

fn tokens(d: &UsageRecordData) -> Option<[u64; 4]> {
    let t = &d.tokens;
    if t.image_input_tokens.is_some_and(|v| v.0 != 0)
        || t.image_output_tokens.is_some_and(|v| v.0 != 0)
    {
        return None;
    }
    let read = t.cached_input_tokens?.0;
    let write = t.cache_write_input_tokens.unwrap_or_default().0;
    let fresh = t.input_tokens?.0.checked_sub(read)?.checked_sub(write)?;
    Some([fresh, read, write, t.output_tokens?.0])
}

struct Fact {
    at: i64,
    group: Option<usize>,
    tokens: Option<[u64; 4]>,
    current: Option<f64>,
    historical: Option<f64>,
}

#[derive(Default, Serialize)]
struct Stats {
    points: f64,
    records: usize,
    blocks: usize,
    tokens: [u128; 4],
    current: f64,
    historical: f64,
    priced: usize,
    archived: usize,
}

impl Stats {
    fn add(&mut self, delta: f64, facts: &[Fact]) {
        self.points += delta;
        self.records += facts.len();
        self.blocks += 1;
        for fact in facts {
            if let Some(tokens) = fact.tokens {
                for (sum, value) in self.tokens.iter_mut().zip(tokens) {
                    *sum += u128::from(value);
                }
            }
            if let Some(v) = fact.current {
                self.current += v;
                self.priced += 1;
            }
            if let Some(v) = fact.historical {
                self.historical += v;
                self.archived += 1;
            }
        }
    }
}

#[derive(Default)]
struct Cycle {
    group: Option<usize>,
    rejected: bool,
    stats: Stats,
}

#[derive(Default)]
struct Series {
    // Local account ordinals allow a matched-account comparison without exposing identifiers.
    rows: BTreeMap<(usize, usize, i64), Stats>,
    cycles: Vec<(usize, Stats)>,
    mixed: usize,
    invalid: usize,
    overflow: bool,
}

impl Series {
    fn account(
        &mut self,
        account: usize,
        plan: &str,
        spans: Vec<Span>,
        facts: Vec<Fact>,
        range: (i64, i64, i64),
        coverage: &mut Coverage,
    ) {
        let (start, end, length) = range;
        let mut cycles = BTreeMap::<i64, Cycle>::new();
        economics::visit_blocks(
            plan,
            spans,
            facts,
            start,
            coverage,
            |f| f.at,
            |span, matched| {
                if self.overflow {
                    return;
                }
                let cycle = cycles.entry(span.reset).or_default();
                let Some(group) = matched.first().and_then(|r| r.group) else {
                    cycle.rejected = true;
                    self.invalid += matched.len();
                    return;
                };
                if matched.iter().any(|r| r.group != Some(group)) {
                    cycle.rejected = true;
                    self.mixed += matched.len();
                    return;
                }
                if matched.iter().any(|r| r.tokens.is_none()) {
                    cycle.rejected = true;
                    self.invalid += matched.len();
                    return;
                }
                let week = (span.end - start) / WEEK;
                self.rows
                    .entry((group, account, week))
                    .or_default()
                    .add(span.delta, matched);
                if self.rows.len() > MAX_ROWS {
                    self.overflow = true;
                    return;
                }
                if cycle.group.replace(group).is_some_and(|g| g != group) {
                    cycle.rejected = true;
                }
                cycle.stats.add(span.delta, matched);
            },
        );
        for (reset, cycle) in cycles {
            if let Some(group) = cycle.group
                && !cycle.rejected
                && reset <= end
                && reset >= start + length
                && cycle.stats.points >= 5.
            {
                if self.cycles.len() >= MAX_ROWS {
                    self.overflow = true;
                    break;
                }
                self.cycles.push((group, cycle.stats));
            }
        }
    }
}

pub async fn report(
    host: &HostClient,
    ids: Vec<String>,
    end: i64,
    days: u8,
    window: &str,
) -> Result<Value, PluginFault> {
    if !matches!(days, 7 | 14 | 28) || ids.is_empty() || ids.len() > 1000 {
        return Err(invalid());
    }
    let (bucket, length) = match window {
        "week" => (history::WEEK, WEEK),
        "short" => (history::SHORT, 5 * HOUR),
        _ => return Err(invalid()),
    };
    let start = end - i64::from(days) * DAY;
    let profiles = economics::profiles(host, &ids).await?;
    let plans: BTreeMap<_, _> = profiles
        .iter()
        .filter(|(_, p)| pricing::paid(p))
        .map(|(id, p)| {
            (
                id.as_str(),
                p["plan"].as_str().unwrap_or_default().trim().to_lowercase(),
            )
        })
        .collect();
    let (version, history) = pricing::read(host).await?;
    let mut current = history.clone();
    if version.is_some() {
        current.current_preview(start)?;
    } else {
        current.preview(host).await;
    }
    let mut groups = BTreeMap::<Group, usize>::new();
    let mut counts = Vec::<usize>::new();
    let mut facts = BTreeMap::<String, Vec<Fact>>::new();
    let mut total = 0usize;
    let mut series = Series::default();
    let partial = !plans.is_empty()
        && trends::scan(host, start, end, None, None, |r| {
            if !r.usage_counted || series.overflow {
                return;
            }
            let d = &r.data;
            let Some(id) = d.account_ref.as_deref() else {
                return;
            };
            let Some(plan) = plans.get(id) else { return };
            total += 1;
            let model = d.model.as_deref().unwrap_or_default().trim();
            let tier = tier(d.service_tier.as_deref().unwrap_or_default());
            if model.len() > 160 || tier.len() > 64 || plan.len() > 128 {
                series.overflow = true;
                return;
            }
            let group = if model.is_empty() {
                None
            } else {
                let index = *groups
                    .entry(Group {
                        plan: plan.clone(),
                        model: model.to_owned(),
                        tier,
                    })
                    .or_insert_with(|| {
                        counts.push(0);
                        counts.len() - 1
                    });
                if counts.len() > MAX_GROUPS {
                    series.overflow = true;
                    return;
                }
                counts[index] += 1;
                Some(index)
            };
            let Some(at) = d
                .completed_at_ms
                .filter(|&t| t >= d.started_at_ms && t < end)
            else {
                return;
            };
            facts.entry(id.to_owned()).or_default().push(Fact {
                at,
                group,
                tokens: tokens(d),
                current: current.quote(d).map(|q| q.reference),
                historical: history.quote(d).map(|q| q.reference),
            });
        })
        .await?;
    let mut coverage = Coverage::default();
    let mut skipped = 0;
    if !partial && !series.overflow {
        let mut inputs = facts.into_iter().enumerate();
        let mut tasks = tokio::task::JoinSet::new();
        loop {
            while tasks.len() < 4
                && let Some((account, (id, records))) = inputs.next()
            {
                let host = host.clone();
                tasks.spawn(async move {
                    let h = history::range(&host, &id, bucket, start, end, false).await;
                    (account, id, records, h)
                });
            }
            let Some(result) = tasks.join_next().await else {
                break;
            };
            let (account, id, records, h) = result.map_err(|_| invalid())?;
            if h.read_incomplete {
                skipped += 1;
                continue;
            }
            series.account(
                account,
                &plans[id.as_str()],
                h.spans,
                records,
                (start, end, length),
                &mut coverage,
            );
            if series.overflow {
                break;
            }
        }
    }
    if partial || series.overflow {
        return Ok(json!({"partial":true,"end":end,"days":days,"window":window,"rows":[]}));
    }
    let labels:Vec<_>=groups.into_iter().map(|(key,index)|json!({"index":index,"plan":key.plan,"tier":key.tier,"model":key.model,"count":counts[index]})).collect();
    let rows: Vec<_> = series
        .rows
        .into_iter()
        .map(|((group, account, week), stats)| (group, account, week, stats))
        .collect();
    Ok(
        json!({"start":start,"end":end,"days":days,"window":window,"version":version,"partial":false,
        "groups":labels,"rows":rows,"cycles":series.cycles,"total":total,"mixed":series.mixed,"invalid":series.invalid,
        "missing":ids.len()-profiles.len(),"skipped":skipped,"coverage":coverage}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fact(at: i64, group: usize) -> Fact {
        Fact {
            at,
            group: Some(group),
            tokens: Some([20, 75, 5, 30]),
            current: None,
            historical: None,
        }
    }
    fn span(start: i64, end: i64, delta: f64) -> Span {
        Span {
            start,
            end,
            delta,
            plan: "plus".into(),
            reset: WEEK,
        }
    }
    #[test]
    fn tokens_do_not_depend_on_model_prices() {
        let mut d = pricing::tests::request(0);
        assert_eq!(tokens(&d), Some([100000, 200000, 0, 10000]));
        d.tokens.cached_input_tokens = None;
        assert_eq!(tokens(&d), None);
        assert_eq!(tier(" Priority "), "fast");
        let mut series = Series::default();
        series.account(
            0,
            "plus",
            vec![span(1, 2, 5.)],
            vec![fact(2, 0)],
            (0, WEEK, WEEK),
            &mut Coverage::default(),
        );
        assert_eq!(series.cycles[0].1.tokens, [20, 75, 5, 30]);
        assert_eq!(series.cycles[0].1.priced, 0);
    }
    #[test]
    fn mixed_model_or_tier_is_never_assigned() {
        let mut series = Series::default();
        series.account(
            0,
            "plus",
            vec![span(1, 10, 4.), span(10, 700000, 6.)],
            vec![fact(3, 0), fact(9, 1), fact(15, 0)],
            (0, WEEK, WEEK),
            &mut Coverage::default(),
        );
        assert_eq!(series.mixed, 2);
        assert_eq!(series.rows[&(0, 0, 0)].points, 6.);
        assert!(series.cycles.is_empty());
    }
}

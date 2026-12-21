//! Resolve recorded and observed purchases without writing inferred payments.
use crate::{accounts, archive, history::DAY, invalid, lifespan, pricing::Ledger};
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Historical {
    pub rows: BTreeMap<String, Value>,
    pub count: usize,
    pub inferred: usize,
    pub cost: f64,
    pub gaps: Vec<Value>,
    pub cost_gap: bool,
    pub revenue_gap: bool,
    pub usage_gap: bool,
    pub visible_only: bool,
    pub linked: BTreeSet<String>,
    pub credit_gaps: Vec<(i64, i64)>,
}

fn resolve(ledger: &mut Ledger, id: &str, row: &Value, live: bool, offset: i64, now: i64) {
    let offset = row["closure"]["offset"]
        .as_i64()
        .or_else(|| row["offset"].as_i64().filter(|_| !live))
        .unwrap_or(offset);
    let last = row["closure"]["last"].as_i64();
    let rate = ledger
        .former_price(id)
        .and_then(|v| {
            Some((
                v["price"].as_f64()?,
                u16::try_from(v["days"].as_u64()?).ok()?,
            ))
        })
        .or_else(|| {
            if live {
                ledger.defaults(id)
            } else {
                Some((
                    row["defaults"][0].as_f64()?,
                    u16::try_from(row["defaults"][1].as_u64()?).ok()?,
                ))
            }
        });
    if let (Some((price, days)), Some(first)) = (rate, row["first"].as_i64())
        && price > 0.
        && row["truncated"] != true
        && let Some(p) = lifespan::estimate(first, offset, last, price, days, now)
    {
        ledger.inferred.insert(id.into());
        ledger.add_purchase(id.into(), p);
    } else {
        ledger
            .unknown
            .insert(id.into(), last.map(|d| (d + 1) * DAY - offset * 60_000));
    }
}

pub async fn load(
    host: &HostClient,
    ledger: &mut Ledger,
    members: &[String],
    full: bool,
    profiles: &BTreeMap<String, Value>,
    offset: i64,
) -> Result<Historical, PluginFault> {
    if !(-720..=840).contains(&offset) {
        return Err(invalid());
    }
    ledger.load_prices(host).await?;
    let now = accounts::now_ms();
    let mut all: BTreeSet<_> = members.iter().cloned().collect();
    if full {
        all.extend(archive::index(host).await?.1);
        all.extend(ledger.historical_ids());
    }
    let directory = if full {
        archive::directory(host).await?.1
    } else {
        BTreeMap::new()
    };
    let mut history = Historical::default();
    let mut cold = Vec::new();
    for chunk in all.into_iter().collect::<Vec<_>>().chunks(8) {
        let mut jobs = tokio::task::JoinSet::new();
        for id in chunk {
            let host = host.clone();
            let id = id.clone();
            let live = members.binary_search(&id).is_ok();
            jobs.spawn(async move {
                let (_, purchase, closure) = lifespan::stored(&host, &id).await?;
                let mut row = if live && purchase.is_some() {
                    Value::Null
                } else {
                    archive::get(&host, format!("d-{id}")).await?.1
                };
                if let Some(c) = closure {
                    row["closure"] = json!(c);
                }
                Ok::<_, PluginFault>((id, live, purchase, row))
            });
        }
        while let Some(job) = jobs.join_next().await {
            let (id, live, purchase, row) = job.map_err(|_| invalid())??;
            if let Some(p) = purchase {
                if full && let Some(parent) = &p.replaces {
                    history.linked.insert(parent.clone());
                }
                ledger.add_purchase(id.clone(), p.allocation(now)?);
            } else if live && row.is_null() && ledger.defaults(&id).is_some() {
                cold.push(id.clone());
            } else {
                resolve(ledger, &id, &row, live, offset, now);
            }
            if !live {
                let label = directory.get(&id).unwrap_or(&Value::Null);
                let free = profiles.get(&id).is_some_and(crate::pricing::free)
                    || label["freeSince"].is_number();
                if free {
                    let cutoff = crate::archive::paid_until(label, &row, now);
                    if let Some(stop) = cutoff {
                        ledger.clip_service(&id, stop);
                    } else if ledger.service(&id).is_none_or(|(_, until)| until > now) {
                        // No paid evidence for an open, legacy Free record.
                        ledger.clip_service(&id, 0);
                    }
                }
                // Avoid keeping every historical quota series during the usage scan.
                history.rows.insert(
                    id,
                    json!({"start":row["start"],"end":row["end"],"firstRecord":row["firstRecord"],"lastUsage":row["lastUsage"],"partial":row["partial"],
                    "truncated":row["truncated"],"usage":row["usage"],"usageHours":row["usageHours"]}),
                );
            }
        }
    }
    // First visit only. Reuse the same bounded scan and daily cache as delivery.
    if !cold.is_empty() {
        let rows = lifespan::read(host, cold.clone(), offset, true)
            .await
            .unwrap_or_default();
        for id in cold {
            ledger.unknown.insert(id, None);
        }
        for row in rows {
            if let Some(id) = row["id"].as_str()
                && row["partial"] == false
            {
                ledger.unknown.remove(id);
                resolve(ledger, id, &row, true, offset, now);
            }
        }
    }
    Ok(history)
}

impl Historical {
    pub fn accepts(&self, ledger: &Ledger, id: &str, at: i64) -> bool {
        if let Some((start, stop)) = ledger.service(id) {
            return (start..stop).contains(&at);
        }
        ledger
            .unknown
            .get(id)
            .is_some_and(|last| last.is_none_or(|end| at < end))
            && ledger.member_cost(id, at, at + 1).1 > 0
    }
    // One account's missing records cannot affect days outside its paid period.
    pub fn credit_gap_during(&self, ledger: &Ledger, start: i64, end: i64) -> bool {
        self.credit_gaps.iter().any(|&(a, b)| {
            let (from, to) = (a.max(start), b.min(end));
            from < to && ledger.shared(from, to)
        })
    }
    pub fn settle(
        &mut self,
        ledger: &Ledger,
        start: i64,
        end: i64,
        counts: &BTreeMap<String, u64>,
    ) {
        for (id, row) in &self.rows {
            let (amount, duration) = ledger.member_cost(id, start, end);
            let seen = counts.get(id).copied().unwrap_or_default();
            let (a, b) = ledger
                .service(id)
                .map_or((start, end), |(a, b)| (a.max(start), b.min(end)));
            let overlap = duration > 0
                || ledger
                    .unknown
                    .get(id)
                    .is_some_and(|last| last.is_some_and(|t| t > start && t <= end));
            if !overlap && amount == 0. && seen == 0 {
                continue;
            }
            self.count += 1;
            self.inferred += usize::from(ledger.inferred.contains(id));
            self.cost += amount;
            let missing = ledger.unknown.contains_key(id) && (overlap || seen > 0);
            let coverage = coverage(row, a, b, seen);
            self.visible_only |= overlap && coverage == Coverage::Visible;
            let usage = overlap && coverage == Coverage::Missing;
            let shared = if usage {
                // A complete archive bounds missing records even if CPR no longer
                // returns them. Never substitute last success for last billed usage.
                let (from, to) =
                    if covers(row, a, b) && row["usage"].as_u64().is_some_and(|n| seen < n) {
                        (
                            row["firstRecord"].as_i64().unwrap_or(a).max(a),
                            row["lastUsage"]
                                .as_i64()
                                .map(|t| t.saturating_add(1))
                                .unwrap_or(b)
                                .min(b),
                        )
                    } else {
                        (a, b)
                    };
                if from < to && ledger.shared(from, to) {
                    self.credit_gaps.push((from, to));
                    true
                } else {
                    false
                }
            } else {
                false
            };
            self.cost_gap |= missing;
            self.usage_gap |= usage;
            self.revenue_gap |= shared;
            if missing || shared {
                self.gaps.push(json!({"suffix":id.chars().skip(id.chars().count().saturating_sub(6)).collect::<String>(),
                    "cost":amount,"missing":missing,"shared":shared,"linked":self.linked.contains(id),
                    "from":a,"to":b}));
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Coverage {
    Verified,
    Visible,
    Missing,
}

fn covers(row: &Value, a: i64, b: i64) -> bool {
    a < b
        && row["partial"] == false
        && row["truncated"] != true
        && row["start"].as_i64().is_some_and(|start| start <= a)
        && row["end"].as_i64().is_some_and(|end| end >= b)
}

fn coverage(row: &Value, a: i64, b: i64, seen: u64) -> Coverage {
    use Coverage::*;
    let Some(count) = row["usage"].as_u64() else {
        return Missing;
    };
    if !covers(row, a, b) || seen > count {
        return Missing;
    }
    let start = row["start"].as_i64().unwrap_or(a);
    let end = row["end"].as_i64().unwrap_or(b);
    let first = row["firstRecord"].as_i64().unwrap_or(start);
    let last = row["lastUsage"].as_i64().unwrap_or(end - 1);
    if first >= a && last < b {
        return if count == seen { Verified } else { Missing };
    }
    if first >= b || last < a || count == 0 {
        return if seen == 0 { Verified } else { Missing };
    }

    // Only fully contained buckets set a lower bound. Edge hours and records
    // from pre-upgrade days can be on either side of the reporting cutoff.
    let mut lower = 0u64;
    let mut upper = count;
    if let Some(hours) = row["usageHours"].as_object() {
        for (key, n) in hours {
            let (Ok(h), Some(n)) = (key.parse::<i64>(), n.as_u64()) else {
                return Missing;
            };
            let at = h.saturating_mul(crate::history::HOUR);
            let until = at.saturating_add(crate::history::HOUR);
            if at >= b || until <= a {
                upper = upper.saturating_sub(n)
            } else if at.max(first) >= a && until.min(last.saturating_add(1)) <= b {
                lower = lower.saturating_add(n)
            }
        }
    }
    if seen < lower || seen > upper {
        Missing
    } else if lower == upper {
        Verified
    } else if seen == 0 {
        Missing
    } else {
        Visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closure_only_uses_observed_start_and_includes_last_day() {
        let mut ledger = Ledger::default();
        let row = json!({"first":17*DAY,"closure":{"offset":480,"last":20},"defaults":[32.,24]});
        resolve(&mut ledger, "old", &row, false, 0, 21 * DAY);
        let at = 21 * DAY + 265 * 60_000;
        assert_eq!(ledger.purchases(at - 7 * DAY, at), 32.);
        assert_eq!(ledger.purchases(at - 5 * 3_600_000, at), 0.);
        assert!((ledger.purchases(at - DAY, at) - 0.6435185185).abs() < 1e-8);
        assert_eq!(ledger.member_cost("old", 21 * DAY, 22 * DAY), (0., 0));
        assert!(ledger.inferred.contains("old"));
        let mut missing = Ledger::default();
        resolve(
            &mut missing,
            "old",
            &json!({"closure":{"offset":480,"last":20},"defaults":[32.,24]}),
            false,
            0,
            21 * DAY,
        );
        assert!(missing.unknown.contains_key("old"));
    }

    #[test]
    fn history_uses_only_the_paid_intersection_and_keeps_refunds() {
        let mut ledger = Ledger::default();
        let mut p = lifespan::estimate(DAY, 0, Some(4), 32., 24, 10 * DAY).unwrap();
        p.events.push((8 * DAY, -5.));
        ledger.add_purchase("old".into(), p);
        let h = Historical::default();
        assert!(h.accepts(&ledger, "old", 5 * DAY - 1));
        assert!(!h.accepts(&ledger, "old", 5 * DAY));
        assert!(!h.accepts(&ledger, "old", DAY - 1));
        assert!(!h.accepts(&ledger, "free", 2 * DAY));
        ledger.clip_service("old", 3 * DAY);
        assert!(!h.accepts(&ledger, "old", 3 * DAY));
        assert_eq!(ledger.member_cost("old", 7 * DAY, 9 * DAY), (-5., 0));
    }
    #[test]
    fn narrow_usage_does_not_need_to_equal_lifetime_count() {
        let row = json!({"start":DAY,"end":5*DAY,"partial":false,"usage":1414,"firstRecord":DAY+1,"lastUsage":5*DAY-1});
        use Coverage::*;
        assert_eq!(coverage(&row, 4 * DAY, 5 * DAY, 300), Visible);
        assert_eq!(coverage(&row, DAY, 5 * DAY, 300), Missing);
        assert_eq!(coverage(&row, 4 * DAY, 5 * DAY, 0), Missing);
        assert_eq!(coverage(&row, 4 * DAY, 6 * DAY, 300), Missing);
        assert_eq!(coverage(&row, DAY, 5 * DAY, 1414), Verified);
    }

    #[test]
    fn compare_only_hours_inside_the_paid_window() {
        use Coverage::*;
        let row = json!({"start":DAY,"end":5*DAY,"partial":false,"usage":1414,
            "usageHours":{"24":1114,"96":300}});
        assert_eq!(coverage(&row, 4 * DAY, 5 * DAY, 300), Verified);
        assert_eq!(coverage(&row, 4 * DAY, 5 * DAY, 299), Missing);
        assert_eq!(coverage(&row, 4 * DAY, 5 * DAY, 301), Missing);
        assert_eq!(coverage(&row, 4 * DAY + 1, 5 * DAY, 230), Visible);
        assert_eq!(coverage(&row, 2 * DAY, 4 * DAY, 0), Verified);
    }
}

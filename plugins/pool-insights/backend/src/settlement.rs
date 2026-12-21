//! Resolve recorded and observed purchases without writing inferred payments.
use crate::{accounts, archive, history::DAY, invalid, lifespan, pricing::Ledger};
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Historical {
    pub rows: BTreeMap<String, Value>,
    pub count: usize,
    pub cost: f64,
    pub gaps: Vec<Value>,
    pub cost_gap: bool,
    pub revenue_gap: bool,
    pub usage_gap: bool,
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
                ledger.add_purchase(id.clone(), p.allocation(now)?);
            } else if live && row.is_null() && ledger.defaults(&id).is_some() {
                cold.push(id.clone());
            } else {
                resolve(ledger, &id, &row, live, offset, now);
            }
            if !live {
                // Avoid keeping every historical quota series during the usage scan.
                history.rows.insert(
                    id,
                    json!({"start":row["start"],"end":row["end"],"partial":row["partial"],
                    "truncated":row["truncated"],"usage":row["usage"]}),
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
    // Only compare a period count with an archive when its whole usage fits.
    // A historical total alone cannot establish the share of an individual key.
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
            self.cost += amount;
            let missing = ledger.unknown.contains_key(id) && (overlap || seen > 0);
            let verified = row["partial"] == false
                && row["truncated"] != true
                && row["start"].as_i64().is_some_and(|t| t <= a)
                && row["end"].as_i64().is_some_and(|t| t >= b)
                && row["usage"].as_u64() == Some(seen);
            let usage = overlap && !verified;
            let shared = usage && ledger.shared(a, b);
            self.cost_gap |= missing;
            self.usage_gap |= usage;
            self.revenue_gap |= shared;
            if missing || shared {
                self.gaps.push(json!({"suffix":id.chars().skip(id.chars().count().saturating_sub(6)).collect::<String>(),
                    "cost":amount,"missing":missing,"shared":shared,"from":a,"to":b}));
            }
        }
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
}

//! Single-account purchase and observed delivery. Independent of period billing.
use crate::{
    accounts,
    history::{self, DAY},
    invalid, pricing, trends,
};
use gateway_plugin_sdk::{
    PluginFault,
    call::{
        host::{self, StateGetRequest, StateGetResult, StatePutRequest, StatePutResult},
        services::usage::{UsageCost, UsageOutcome, UsageRecordData},
    },
    client::{HostClient, SessionError},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Purchase {
    // Calendar-day numbers, inclusive. Preserve the reporting offset on later reads.
    start: i64,
    last: Option<i64>,
    offset: i64,
    days: i64,
    price: f64,
    grace: i64,
    cards: u16,
    card_cost: f64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    id: String,
    offset: i64,
    version: Option<u64>,
    purchase: Option<Purchase>,
}
fn day(t: i64, offset: i64) -> i64 {
    (t + offset * 60_000).div_euclid(DAY)
}
fn midnight(d: i64, offset: i64) -> i64 {
    d * DAY - offset * 60_000
}
impl Purchase {
    fn valid(&self, now: i64) -> bool {
        if !(-720..=840).contains(&self.offset) {
            return false;
        }
        let today = day(now, self.offset);
        (1..=today).contains(&self.start)
            && self.last.is_none_or(|d| (self.start..=today).contains(&d))
            && (1..=3660).contains(&self.days)
            && (0..=366).contains(&self.grace)
            && (0.0..=1_000_000.).contains(&self.price)
            && (0.0..=1_000_000.).contains(&self.card_cost)
            && (self.cards > 0 || self.card_cost == 0.)
    }
}

#[derive(Default)]
struct Service {
    first: Option<i64>,
    last: Option<i64>,
    active: BTreeSet<i64>,
    success: usize,
    requests: usize,
    input: u128,
    output: u128,
    tokens: usize,
    usd: f64,
    known: usize,
    usage: usize,
}
impl Service {
    fn add(&mut self, d: &UsageRecordData, request: bool, usage: bool, offset: i64) {
        if request {
            self.requests += 1;
            if d.outcome == UsageOutcome::Succeeded {
                self.success += 1;
                let at = d.started_at_ms;
                self.active.insert(day(at, offset));
                self.first = Some(self.first.map_or(at, |t| t.min(at)));
                self.last = Some(self.last.map_or(at, |t| t.max(at)));
            }
        }
        if usage {
            self.usage += 1;
            if let (Some(i), Some(o)) = (d.tokens.input_tokens, d.tokens.output_tokens) {
                self.input += u128::from(i.0);
                self.output += u128::from(o.0);
                self.tokens += 1;
            }
            if let UsageCost::Known {
                currency, amount, ..
            } = &d.cost
                && currency == "USD"
                && let Ok(n) = amount.parse::<f64>()
                && n.is_finite()
                && n >= 0.
            {
                self.usd += n;
                self.known += 1;
            }
        }
    }
}
pub async fn handle(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let id = req.id;
    if !(-720..=840).contains(&req.offset) || id.is_empty() || id.len() > 160 {
        return Err(invalid());
    }
    let p = crate::profile(host, &id).await.ok_or_else(invalid)?;
    if p["auth"] != "oauth" {
        return Err(invalid());
    }
    let now = accounts::now_ms();
    let namespace = "lifespan".to_owned();
    if let Some(purchase) = req.purchase {
        if !purchase.valid(now) {
            return Err(invalid());
        }
        let put = StatePutRequest {
            namespace,
            key: id,
            expected_version: req.version,
            value: json!(purchase),
        };
        let reply = host
            .call(host::STATE_PUT, json!(put), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let result: StatePutResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
        // Reads of potentially large histories must never cause a purchase write to be replayed.
        return Ok(json!({"saved":result.version}));
    }
    let get = StateGetRequest {
        namespace,
        key: id.clone(),
    };
    let reply = host
        .call(host::STATE_GET, json!(get), vec![])
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
    let (version, purchase): (Option<u64>, Option<Purchase>) = match result.record {
        Some(r) => (
            Some(r.version),
            Some(serde_json::from_value(r.value).map_err(|_| invalid())?),
        ),
        None => (None, None),
    };
    let offset = purchase.as_ref().map_or(req.offset, |p| p.offset);
    let today = day(now, offset);
    let last = purchase.as_ref().and_then(|p| p.last).unwrap_or(today);
    let first = purchase.as_ref().map_or(today - 44, |p| p.start);
    let start = midnight(first.max(last - 365), offset);
    let end = now.min(midnight(last + 1, offset));
    let mut service = Service::default();
    let partial = trends::scan(host, start, end, None, Some(id.clone()), |r| {
        service.add(&r.data, r.request_counted, r.usage_counted, offset);
    })
    .await?;
    let h = history::range(host, &id, history::WEEK, start, end, true).await;
    let mut periods = BTreeMap::<(i64, String), f64>::new();
    for span in h.spans {
        *periods.entry((span.reset, span.plan)).or_default() += span.delta;
    }
    let cycles: Vec<_> = periods
        .into_iter()
        .map(|((reset, plan), points)| json!({"reset":reset,"plan":plan,"points":points}))
        .collect();
    let defaults = pricing::read(host).await?.1.defaults(&id);
    Ok(
        json!({"id":id,"version":version,"purchase":purchase,"defaults":defaults,"today":today,"offset":offset,
        "start":start,"end":end,"truncated":last-first>=366,"partial":partial,"quotaPartial":h.read_incomplete,
        "first":service.first,"last":service.last,"active":service.active.len(),"requests":service.requests,
        "success":service.success,"input":service.input,"output":service.output,"tokens":service.tokens,
        "usd":service.usd,"known":service.known,"usage":service.usage,"cycles":cycles,"finished":h.finished,
        "gaps":h.gaps,"early":h.early,"rollbacks":h.rollbacks}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_dates_and_early_closure() {
        let now = 100 * DAY + 18 * 3_600_000;
        assert_eq!(day(now, 480), 101);
        assert_eq!(day(midnight(101, 480) - 1, 480), 100);
        let mut p = Purchase {
            start: 92,
            last: Some(97),
            offset: 480,
            days: 30,
            price: 60.,
            grace: 7,
            cards: 0,
            card_cost: 0.,
        };
        assert!(p.valid(now));
        p.card_cost = 1.;
        assert!(!p.valid(now));
        p.cards = 2;
        assert!(p.valid(now));
        p.last = Some(91);
        assert!(!p.valid(now));
        p.last = Some(102);
        assert!(!p.valid(now));
    }
}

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

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum ChargeKind {
    Renewal,
    Card,
    Refund,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Charge {
    day: i64,
    kind: ChargeKind,
    amount: f64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Purchase {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) replaces: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    batch: String,
    // Calendar-day numbers, inclusive. Preserve the reporting offset on later reads.
    pub(super) start: i64,
    pub(super) last: Option<i64>,
    pub(super) offset: i64,
    days: Option<i64>,
    price: f64,
    #[serde(default)]
    grace: i64,
    #[serde(default)]
    cards: u16,
    #[serde(default)]
    card_cost: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    charges: Vec<Charge>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    id: String,
    #[serde(default)]
    archived: bool,
    offset: i64,
    version: Option<u64>,
    purchase: Option<Purchase>,
}
pub(super) fn day(t: i64, offset: i64) -> i64 {
    (t + offset * 60_000).div_euclid(DAY)
}
fn midnight(d: i64, offset: i64) -> i64 {
    d * DAY - offset * 60_000
}
impl Purchase {
    pub(super) fn valid(&self, now: i64) -> bool {
        if !(-720..=840).contains(&self.offset) {
            return false;
        }
        let today = day(now, self.offset);
        (1..=today).contains(&self.start)
            && self.last.is_none_or(|d| (self.start..=today).contains(&d))
            && self.days.is_none_or(|days| (1..=3660).contains(&days))
            && (0..=366).contains(&self.grace)
            && (self.days.is_some() || self.grace == 0)
            && (0.0..=1_000_000.).contains(&self.price)
            && (0.0..=1_000_000.).contains(&self.card_cost)
            && (self.cards > 0 || self.card_cost == 0.)
            && self.source.len() <= 96
            && self.batch.len() <= 96
            && self.reason.as_deref().is_none_or(|v| {
                self.last.is_some() && matches!(v, "expired" | "banned" | "removed" | "other")
            })
            && self
                .replaces
                .as_ref()
                .is_none_or(|v| !v.is_empty() && v.len() <= 160)
            && self.charges.len() <= 48
            && self
                .charges
                .iter()
                .filter(|c| c.kind == ChargeKind::Refund)
                .all(|refund| {
                    self.charges.iter().filter(|c| c.day <= refund.day).fold(
                        self.price + self.card_cost,
                        |sum, c| {
                            sum + if c.kind == ChargeKind::Refund {
                                -c.amount
                            } else {
                                c.amount
                            }
                        },
                    ) >= -0.000001
                })
            && self.charges.iter().all(|charge| {
                (self.start..=today).contains(&charge.day)
                    && (charge.kind == ChargeKind::Refund
                        || charge.day <= self.last.unwrap_or(today))
                    && charge.amount > 0.
                    && charge.amount <= 1_000_000.
            })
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
    priced: usize,
    reference: f64,
}
impl Service {
    fn add(
        &mut self,
        d: &UsageRecordData,
        request: bool,
        usage: bool,
        offset: i64,
        ledger: &pricing::Ledger,
    ) {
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
            if let Some(q) = ledger.quote(d) {
                self.priced += 1;
                self.reference += q.reference;
            }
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    ids: Vec<String>,
    offset: i64,
}
struct Period {
    version: Option<u64>,
    purchase: Option<Purchase>,
    offset: i64,
    start: i64,
    end: i64,
    service: Service,
}
pub(super) async fn registration(
    host: &HostClient,
    id: &str,
) -> Result<(Option<u64>, Option<Purchase>), PluginFault> {
    let namespace = "lifespan".to_owned();
    let get = StateGetRequest {
        namespace,
        key: id.to_owned(),
    };
    let reply = host
        .call(host::STATE_GET, json!(get), vec![])
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
    Ok(match result.record {
        Some(r) => (
            Some(r.version),
            Some(serde_json::from_value(r.value).map_err(|_| invalid())?),
        ),
        None => (None, None),
    })
}

#[derive(Clone, Default)]
pub struct Allocation {
    pub start: i64,
    pub end: i64,
    // Paid terms, followed by discrete fees, losses and refunds at local midnight.
    pub terms: Vec<(i64, i64, f64)>,
    pub events: Vec<(i64, f64)>,
    pub loss: f64,
}
impl Allocation {
    pub fn amount(&self, start: i64, end: i64, events: bool) -> f64 {
        let mut amount = 0.;
        for &(a, b, daily) in &self.terms {
            amount += daily * (b.min(end).min(self.end) - a.max(start)).max(0) as f64 / DAY as f64;
        }
        if events {
            for &(t, value) in &self.events {
                if (start..end).contains(&t) {
                    amount += value;
                }
            }
        }
        amount
    }
}
impl Purchase {
    pub(super) fn allocation(&self, now: i64) -> Result<Allocation, PluginFault> {
        if !self.valid(now) {
            return Err(invalid());
        }
        let at = |d| midnight(d, self.offset);
        let end = at(self.last.unwrap_or_else(|| day(now, self.offset)) + 1);
        let mut a = Allocation {
            start: at(self.start),
            end,
            ..Default::default()
        };
        let mut purchases = vec![(self.start, self.price)];
        if self.card_cost > 0. {
            a.events.push((a.start, self.card_cost));
        }
        for c in &self.charges {
            match c.kind {
                ChargeKind::Renewal => purchases.push((c.day, c.amount)),
                ChargeKind::Refund => a.events.push((at(c.day), -c.amount)),
                ChargeKind::Card => a.events.push((at(c.day), c.amount)),
            }
        }
        purchases.sort_by_key(|p| p.0);
        let mut next = self.start;
        for (d, value) in purchases {
            let days = self.days.unwrap_or(30);
            let first = next.max(d);
            next = first + days;
            let daily = value / days as f64;
            a.terms.push((at(first), at(next), daily));
            if self.last.is_some() && at(next) > end {
                a.loss += daily * (at(next) - end.max(at(first))) as f64 / DAY as f64;
            }
        }
        if a.loss > 0. {
            a.events.push((end - DAY, a.loss));
        }
        Ok(a)
    }
}

// The history scan is capped at 366 days, but cost allocation spans the entire registration.
pub async fn allocation(
    host: &HostClient,
    id: &str,
    now: i64,
) -> Result<Option<Allocation>, PluginFault> {
    let (_, purchase) = registration(host, id).await?;
    purchase.map(|p| p.allocation(now)).transpose()
}

async fn period(host: &HostClient, id: &str, offset: i64, now: i64) -> Result<Period, PluginFault> {
    let (version, purchase) = registration(host, id).await?;
    let offset = purchase.as_ref().map_or(offset, |p| p.offset);
    let today = day(now, offset);
    let last = purchase.as_ref().and_then(|p| p.last).unwrap_or(today);
    let first = purchase.as_ref().map_or(today - 44, |p| p.start);
    let start = midnight(first.max(last - 365), offset);
    let end = now.min(midnight(last + 1, offset));
    Ok(Period {
        version,
        purchase,
        offset,
        start,
        end,
        service: Service::default(),
    })
}
async fn read(host: &HostClient, ids: Vec<String>, offset: i64) -> Result<Vec<Value>, PluginFault> {
    let now = accounts::now_ms();
    let mut periods = BTreeMap::new();
    for id in ids {
        let p = period(host, &id, offset, now).await?;
        periods.insert(id, p);
    }
    let start = periods
        .values()
        .map(|p| p.start)
        .min()
        .ok_or_else(invalid)?;
    let end = periods.values().map(|p| p.end).max().ok_or_else(invalid)?;
    let (version, mut ledger) = pricing::read(host).await?;
    if version.is_some() {
        ledger.current_preview(start)?;
    } else {
        ledger.preview(host).await;
    }
    // A single-account read keeps the host filter. Batched reads share the scan,
    // but each account retains its own purchase dates, offset and quota history.
    let filter = if periods.len() == 1 {
        periods.keys().next().cloned()
    } else {
        None
    };
    let partial = trends::scan(host, start, end, None, filter, |r| {
        let d = &r.data;
        if let Some(p) = d.account_ref.as_ref().and_then(|id| periods.get_mut(id))
            && (p.start..p.end).contains(&d.started_at_ms)
        {
            p.service
                .add(d, r.request_counted, r.usage_counted, p.offset, &ledger);
        }
    })
    .await?;
    if partial && periods.len() > 1 {
        return Err(invalid());
    }
    let mut rows = Vec::new();
    let mut tasks = tokio::task::JoinSet::new();
    let mut inputs = periods.into_iter();
    loop {
        while tasks.len() < 4
            && let Some((id, p)) = inputs.next()
        {
            let host = host.clone();
            tasks.spawn(async move {
                let h = history::range(&host, &id, history::WEEK, p.start, p.end, true).await;
                (id, p, h)
            });
        }
        let Some(result) = tasks.join_next().await else {
            break;
        };
        let (
            id,
            Period {
                version,
                purchase,
                offset,
                start,
                end,
                service,
            },
            h,
        ) = result.map_err(|_| invalid())?;
        let today = day(now, offset);
        let last = purchase.as_ref().and_then(|p| p.last).unwrap_or(today);
        let first = purchase.as_ref().map_or(today - 44, |p| p.start);
        let mut periods = BTreeMap::<(i64, String), f64>::new();
        for span in h.spans {
            *periods.entry((span.reset, span.plan)).or_default() += span.delta;
        }
        let cycles: Vec<_> = periods
            .into_iter()
            .map(|((reset, plan), points)| json!({"reset":reset,"plan":plan,"points":points}))
            .collect();
        let defaults = ledger.defaults(&id);
        let mut row = json!({"id":id,"version":version,"purchase":purchase,"defaults":defaults,"today":today,"offset":offset,
        "start":start,"end":end,"truncated":last-first>=366,"partial":partial,"quotaPartial":h.read_incomplete,
        "first":service.first,"last":service.last,"active":service.active.len(),"requests":service.requests,
        "success":service.success,"input":service.input,"output":service.output,"tokens":service.tokens,
        "priced":service.priced,"reference":service.reference,"usd":service.usd,"known":service.known,"usage":service.usage,"cycles":cycles,"finished":h.finished,
        "gaps":h.gaps,"early":h.early,"rollbacks":h.rollbacks,"resets":h.resets.iter().rev().take(64).collect::<Vec<_>>()});
        if purchase.is_some()
            && !partial
            && !h.read_incomplete
            && last - first < 366
            && crate::archive::snapshot(host, &id, &row).await.is_err()
        {
            row["archiveError"] = json!(true);
        }
        rows.push(row);
    }
    Ok(rows)
}
pub async fn handle(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    if let Ok(batch) = serde_json::from_slice::<Batch>(payload) {
        if !(2..=16).contains(&batch.ids.len())
            || !(-720..=840).contains(&batch.offset)
            || batch.ids.iter().any(|id| id.is_empty() || id.len() > 160)
        {
            return Err(invalid());
        }
        let profiles = crate::economics::profiles(host, &batch.ids).await?;
        if profiles.len() != batch.ids.len() || !profiles.values().all(pricing::paid) {
            return Err(invalid());
        }
        return Ok(json!({"rows":read(host, batch.ids, batch.offset).await?}));
    }
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let id = req.id;
    if !(-720..=840).contains(&req.offset) || id.is_empty() || id.len() > 160 {
        return Err(invalid());
    }
    if req.archived {
        let known = crate::archive::ids(host).await?;
        if !(known.contains(&id)
            || crate::archive::manual(&id) && req.purchase.is_some() && req.version.is_none())
        {
            return Err(invalid());
        }
    } else {
        let p = crate::profile(host, &id).await.ok_or_else(invalid)?;
        if p["auth"] != "oauth" {
            return Err(invalid());
        }
    }

    if let Some(purchase) = req.purchase {
        if !purchase.valid(accounts::now_ms()) {
            return Err(invalid());
        }
        if serde_json::to_vec(&purchase).map_err(|_| invalid())?.len() > 4096 {
            return Err(invalid());
        }
        crate::archive::check_link(host, &id, &purchase).await?;
        crate::archive::remember(host, BTreeSet::from([id.clone()])).await?;
        let put = StatePutRequest {
            namespace: "lifespan".into(),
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
    if req.archived {
        return crate::archive::entry(host, &id, req.offset, accounts::now_ms()).await;
    }
    read(host, vec![id], req.offset)
        .await?
        .pop()
        .ok_or_else(invalid)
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
            reason: None,
            replaces: None,
            source: String::new(),
            batch: String::new(),
            start: 92,
            last: Some(97),
            offset: 480,
            days: Some(30),
            price: 60.,
            grace: 7,
            cards: 0,
            card_cost: 0.,
            charges: Vec::new(),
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

    #[test]
    fn price_only_registration_and_dated_charges() {
        let mut p: Purchase =
            serde_json::from_value(json!({"start":92,"offset":0,"price":30})).unwrap();
        let now = 100 * DAY;
        assert!(p.valid(now) && p.days.is_none());
        p.charges.push(Charge {
            day: 100,
            kind: ChargeKind::Renewal,
            amount: 15.,
        });
        assert!(p.valid(now));
        p.last = Some(99);
        assert!(!p.valid(now));
        p.charges[0].day = 99;
        assert!(p.valid(now));
        p.charges[0].amount = -1.;
        assert!(!p.valid(now));
    }

    #[test]
    fn legacy_purchase_round_trips_without_new_fields() {
        let old = json!({"start":90,"last":null,"offset":480,"days":30,"grace":7,
            "price":60.,"cards":1,"cardCost":5.});
        let purchase: Purchase = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(json!(purchase), old);
    }
    #[test]
    fn allocation_uses_inclusive_local_dates_without_scan_limit() {
        let now = 499 * DAY + 18 * history::HOUR;
        let mut p: Purchase = serde_json::from_value(json!({
            "start":1,"offset":480,"price":450,"cards":1,"cardCost":10,
            "charges":[{"day":4,"kind":"renewal","amount":35},{"day":5,"kind":"card","amount":5}]
        }))
        .unwrap();
        let active = p.allocation(now).unwrap();
        assert_eq!(active.start, midnight(1, 480));
        assert_eq!(active.end, midnight(501, 480));
        assert_eq!(active.amount(0, active.end, true), 500.);
        p.last = Some(100);
        let closed = p.allocation(now).unwrap();
        assert_eq!(closed.end, midnight(101, 480));
        assert_eq!(closed.amount(0, closed.end, true), 500.);
        assert_eq!(closed.amount(4 * DAY, 5 * DAY, false), 15.);
    }
    #[test]
    fn grace_is_free_loss_and_late_refunds_are_dated() {
        let mut p: Purchase =
            serde_json::from_value(json!({"start":1,"offset":0,"price":60,"days":30,"grace":7}))
                .unwrap();
        let now = 40 * DAY;
        let a = p.allocation(now).unwrap();
        assert_eq!(a.amount(DAY, 11 * DAY, true), 20.);
        assert_eq!(a.amount(31 * DAY, 38 * DAY, true), 0.);
        p.last = Some(10);
        p.charges.push(Charge {
            kind: ChargeKind::Refund,
            day: 14,
            amount: 25.,
        });
        let a = p.allocation(now).unwrap();
        assert_eq!(a.loss, 40.);
        assert_eq!(a.amount(10 * DAY, 11 * DAY, true), 42.);
        assert_eq!(a.amount(14 * DAY, 15 * DAY, true), -25.);
        assert_eq!(a.amount(0, now, true), 35.);
        p.charges[0].amount = 61.;
        assert!(!p.valid(now));
    }
    #[test]
    fn default_term_and_daily_rollups_are_additive() {
        let p: Purchase = serde_json::from_value(json!({"start":1,"offset":0,"price":60})).unwrap();
        let a = p.allocation(50 * DAY).unwrap();
        assert_eq!(a.amount(DAY, 2 * DAY, true), 2.);
        assert!((a.amount(DAY, DAY + 5 * history::HOUR, true) - 10. / 24.).abs() < 1e-9);
        assert_eq!(a.amount(DAY, 8 * DAY, true), 14.);
        assert_eq!(a.amount(31 * DAY, 50 * DAY, true), 0.);
        assert_eq!(
            (1..51)
                .map(|d| a.amount(d * DAY, (d + 1) * DAY, true))
                .sum::<f64>(),
            60.
        );
    }
    #[test]
    fn prepaid_renewal_never_reprices_previous_days() {
        let p: Purchase =
            serde_json::from_value(json!({"start":1,"offset":0,"price":60,"days":30,"last":35,
          "charges":[{"kind":"renewal","day":24,"amount":90},{"kind":"card","day":9,"amount":5}]}))
            .unwrap();
        let a = p.allocation(40 * DAY).unwrap();
        assert_eq!(a.amount(DAY, 31 * DAY, true), 65.);
        assert_eq!(a.amount(31 * DAY, 32 * DAY, true), 3.);
        assert_eq!(a.loss, 75.);
        assert_eq!(a.amount(0, 40 * DAY, true), 155.);
    }
}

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
    origin: Option<Origin>,
    #[serde(default)]
    allow_expired: bool,
    expire_free: Option<i64>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    recover: bool,
    #[serde(default)]
    summary: bool,
    offset: i64,
    version: Option<u64>,
    purchase: Option<Purchase>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Origin {
    id: String,
    version: Option<u64>,
    last: i64,
    reason: String,
    offset: i64,
}
// A confirmed end can be recorded without inventing a purchase date or payment.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Closure {
    pub last: i64,
    pub reason: String,
    pub offset: i64,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Purchase(Purchase),
    End { closure: Closure },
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
                self.last.is_some()
                    && matches!(v, "expired" | "early" | "banned" | "removed" | "other")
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

#[derive(Default, Serialize, Deserialize, Clone)]
struct Service {
    first_record: Option<i64>,
    last_usage: Option<i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    hours: BTreeMap<i64, usize>,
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
        if request || usage {
            self.first_record = Some(
                self.first_record
                    .map_or(d.started_at_ms, |t| t.min(d.started_at_ms)),
            );
        }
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
            *self
                .hours
                .entry(d.started_at_ms.div_euclid(history::HOUR))
                .or_default() += 1;
            self.trim_hours();
            self.last_usage = Some(
                self.last_usage
                    .map_or(d.started_at_ms, |t| t.max(d.started_at_ms)),
            );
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
    #[serde(default)]
    summary: bool,
    offset: i64,
}
struct Period {
    version: Option<u64>,
    purchase: Option<Purchase>,
    closure: Option<Closure>,
    offset: i64,
    start: i64,
    end: i64,
    days: BTreeMap<i64, Service>,
    resume: i64,
    cache_version: Option<u64>,
}
pub(super) async fn registration(
    host: &HostClient,
    id: &str,
) -> Result<(Option<u64>, Option<Purchase>), PluginFault> {
    let (version, purchase, _) = stored(host, id).await?;
    Ok((version, purchase))
}
pub(super) async fn stored(
    host: &HostClient,
    id: &str,
) -> Result<(Option<u64>, Option<Purchase>, Option<Closure>), PluginFault> {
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
        Some(r) => match serde_json::from_value(r.value).map_err(|_| invalid())? {
            Stored::Purchase(p) => (Some(r.version), Some(p), None),
            Stored::End { closure } => (Some(r.version), None, Some(closure)),
        },
        None => (None, None, None),
    })
}

#[derive(Clone, Default, Serialize)]
pub struct Allocation {
    pub start: i64,
    pub end: i64,
    // Paid terms, followed by discrete fees, losses and refunds at local midnight.
    pub terms: Vec<(i64, i64, f64)>,
    pub events: Vec<(i64, f64)>,
    pub loss: f64,
    #[serde(skip)]
    pub replacement_price: Option<f64>,
    #[serde(skip)]
    pub closed: bool,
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
            replacement_price: self.replaces.as_ref().map(|_| self.price),
            closed: self.last.is_some(),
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
pub(super) fn estimate(
    first: i64,
    offset: i64,
    last: Option<i64>,
    price: f64,
    days: u16,
    now: i64,
) -> Option<Allocation> {
    let p = Purchase {
        start: day(first, offset),
        last,
        offset,
        days: Some(days.into()),
        price,
        grace: 0,
        cards: 0,
        card_cost: 0.,
        charges: Vec::new(),
        reason: None,
        replaces: None,
        source: String::new(),
        batch: String::new(),
    };
    p.allocation(now).ok()
}

async fn period(host: &HostClient, id: &str, offset: i64, now: i64) -> Result<Period, PluginFault> {
    let (version, purchase, closure) = stored(host, id).await?;
    let offset = purchase
        .as_ref()
        .map(|p| p.offset)
        .or_else(|| closure.as_ref().map(|c| c.offset))
        .unwrap_or(offset);
    let today = day(now, offset);
    let last = purchase
        .as_ref()
        .and_then(|p| p.last)
        .or_else(|| closure.as_ref().map(|c| c.last))
        .unwrap_or(today);
    let first = purchase.as_ref().map_or(last - 44, |p| p.start);
    let start = midnight(first.max(last - 365), offset);
    let end = now.min(midnight(last + 1, offset));
    Ok(Period {
        version,
        purchase,
        closure,
        offset,
        start,
        end,
        days: BTreeMap::new(),
        resume: start,
        cache_version: None,
    })
}
// Cache per local day, not per request. Re-read today and yesterday so late
// completions replace a bucket instead of being counted twice.
#[derive(Serialize, Deserialize)]
struct Daily {
    offset: i64,
    start: i64,
    end: i64,
    pricing: Option<u64>,
    days: BTreeMap<i64, Service>,
}
impl Service {
    fn trim_hours(&mut self) {
        // Eight days cover all rolling financial windows including both edge hours.
        while self.hours.len() > 192 {
            self.hours.pop_first();
        }
    }
    fn combine(days: &BTreeMap<i64, Service>) -> Self {
        let mut sum = Service::default();
        for d in days.values() {
            sum.first_record = sum.first_record.or(d.first_record);
            sum.first = sum.first.or(d.first);
            sum.last = d.last.or(sum.last);
            sum.active.extend(&d.active);
            sum.success += d.success;
            sum.requests += d.requests;
            sum.input += d.input;
            sum.output += d.output;
            sum.tokens += d.tokens;
            sum.usd += d.usd;
            sum.known += d.known;
            sum.usage += d.usage;
            for (&hour, &n) in &d.hours {
                *sum.hours.entry(hour).or_default() += n;
            }
            sum.trim_hours();
            if d.usage > 0 {
                sum.last_usage = d.last_usage;
            }
            sum.priced += d.priced;
            sum.reference += d.reference;
        }
        sum
    }
}
impl Period {
    fn resume_from(&mut self, old: Daily, pricing: Option<u64>, now: i64) {
        if old.offset != self.offset || old.end > now {
            return;
        }
        if self.purchase.is_none() && self.closure.is_none() && old.start < self.start {
            self.start = old
                .start
                .max(midnight(day(now, self.offset) - 365, self.offset));
        }
        self.resume = self.start;
        if old.pricing != pricing || old.start > self.start || old.end <= self.start {
            return;
        }
        let complete =
            old.end >= self.end && self.end <= midnight(day(now, self.offset) - 1, self.offset);
        if complete {
            self.resume = self.end;
        } else {
            self.resume = midnight(day(old.end, self.offset) - 1, self.offset)
                .max(self.start)
                .min(self.end);
        }
        self.days = old
            .days
            .into_iter()
            .filter(|(d, _)| {
                let t = midnight(*d, self.offset);
                t >= self.start && t < self.resume
            })
            .collect();
    }
    async fn restore(
        &mut self,
        host: &HostClient,
        id: &str,
        price: Option<u64>,
        now: i64,
    ) -> Result<(), PluginFault> {
        let reply = host
            .call(
                host::STATE_GET,
                json!(StateGetRequest {
                    namespace: "delivery".into(),
                    key: id.into()
                }),
                vec![],
            )
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
        if let Some(r) = result.record {
            self.cache_version = Some(r.version);
            if let Ok(old) = serde_json::from_value(r.value) {
                self.resume_from(old, price, now);
            }
        }
        Ok(())
    }
    async fn store(
        &self,
        host: &HostClient,
        id: &str,
        price: Option<u64>,
    ) -> Result<(), PluginFault> {
        if self.resume >= self.end {
            return Ok(());
        }
        let value = json!({"start":self.start,"end":self.end,"offset":self.offset,"pricing":price,"days":self.days});
        host.call(
            host::STATE_PUT,
            json!(StatePutRequest {
                namespace: "delivery".into(),
                key: id.into(),
                expected_version: self.cache_version,
                value
            }),
            vec![],
        )
        .await
        .map_err(SessionError::into_plugin_fault)?;
        Ok(())
    }
}
pub(super) async fn read(
    host: &HostClient,
    ids: Vec<String>,
    offset: i64,
    summary: bool,
) -> Result<Vec<Value>, PluginFault> {
    let now = accounts::now_ms();
    let (_, mut ledger) = pricing::read(host).await?;
    ledger.load_prices(host).await?;
    let defaults: BTreeMap<_, _> = ids
        .iter()
        .map(|id| (id.clone(), ledger.defaults(id)))
        .collect();
    let price_version = ledger.catalog_version();
    let mut periods = BTreeMap::new();
    let mut cache_errors = BTreeSet::new();
    for chunk in ids.chunks(8) {
        let mut jobs = tokio::task::JoinSet::new();
        for id in chunk {
            let host = host.clone();
            let id = id.clone();
            jobs.spawn(async move {
                let mut p = period(&host, &id, offset, now).await?;
                let failed = p.restore(&host, &id, price_version, now).await.is_err();
                Ok::<_, PluginFault>((id, p, failed))
            });
        }
        while let Some(result) = jobs.join_next().await {
            let (id, p, failed) = result.map_err(|_| invalid())??;
            if failed {
                cache_errors.insert(id.clone());
            }
            periods.insert(id, p);
        }
    }
    let start = periods
        .values()
        .map(|p| p.start)
        .min()
        .ok_or_else(invalid)?;
    if price_version.is_some() {
        ledger.current_preview(start)?;
    } else {
        ledger.preview(host).await;
    }
    let active: Vec<_> = periods
        .iter()
        .filter(|(_, p)| p.resume < p.end)
        .map(|(id, p)| (id.clone(), p.resume, p.end))
        .collect();
    let mut partial = false;
    // Separate cold accounts from warm ones. Never scan a year for the entire
    // pool just because one newly registered account needs a longer backfill.
    for cold in [true, false] {
        let subset: Vec<_> = active
            .iter()
            .filter(|(_, from, _)| (now - *from > 3 * DAY) == cold)
            .collect();
        if subset.is_empty() {
            continue;
        }
        let from = subset.iter().map(|(_, t, _)| *t).min().unwrap();
        let end = subset.iter().map(|(_, _, t)| *t).max().unwrap();
        let filter = (subset.len() == 1).then(|| subset[0].0.clone());
        partial |= trends::scan(host, from, end, None, filter, |r| {
            let d = &r.data;
            if let Some(p) = d.account_ref.as_ref().and_then(|id| periods.get_mut(id))
                && (now - p.resume > 3 * DAY) == cold
                && (p.resume..p.end).contains(&d.started_at_ms)
            {
                p.days
                    .entry(day(d.started_at_ms, p.offset))
                    .or_default()
                    .add(d, r.request_counted, r.usage_counted, p.offset, &ledger);
            }
        })
        .await?;
    }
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
                let failed = !partial && p.store(&host, &id, price_version).await.is_err();
                let h = if summary {
                    history::History::default()
                } else {
                    history::range(&host, &id, history::WEEK, p.start, p.end, true).await
                };
                (id, p, h, failed)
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
                closure,
                offset,
                start,
                end,
                days,
                resume,
                ..
            },
            h,
            failed,
        ) = result.map_err(|_| invalid())?;
        let service = Service::combine(&days);
        let today = day(now, offset);
        let last = purchase
            .as_ref()
            .and_then(|p| p.last)
            .or_else(|| closure.as_ref().map(|c| c.last))
            .unwrap_or(today);
        let first = purchase.as_ref().map_or(last - 44, |p| p.start);
        let mut periods = BTreeMap::<(i64, String), f64>::new();
        for span in h.spans {
            *periods.entry((span.reset, span.plan)).or_default() += span.delta;
        }
        let cycles: Vec<_> = periods
            .into_iter()
            .map(|((reset, plan), points)| json!({"reset":reset,"plan":plan,"points":points}))
            .collect();
        let defaults = defaults.get(&id).copied().flatten();
        let mut row = json!({"id":id,"version":version,"purchase":purchase,"closure":closure,"defaults":defaults,"today":today,"offset":offset,
        "start":start,"end":end,"truncated":last-first>=366,"partial":partial,"quotaPartial":h.read_incomplete,
        "first":service.first,"last":service.last,"active":service.active.len(),"requests":service.requests,
        "success":service.success,"input":service.input,"output":service.output,"tokens":service.tokens,
        "priced":service.priced,"reference":service.reference,"usd":service.usd,"known":service.known,"usage":service.usage,"cycles":cycles,"finished":h.finished,
        "gaps":h.gaps,"early":h.early,"rollbacks":h.rollbacks,"resets":h.resets.iter().rev().take(64).collect::<Vec<_>>()});
        row["firstRecord"] = json!(service.first_record);
        row["lastUsage"] = json!(service.last_usage);
        row["quotaDeferred"] = json!(summary);
        row["scanStart"] = json!(resume);
        row["cacheError"] = json!(failed || cache_errors.contains(&id));
        if let Some(p) = &purchase {
            crate::archive::costs(&mut row, p, now)?;
        } else {
            crate::archive::project(&mut row, now);
        }
        row["usageHours"] = json!(service.hours);
        if !partial
            && (purchase.is_some() || service.first.is_some())
            && last - first < 366
            && crate::archive::snapshot(host, &id, &row).await.is_err()
        {
            row["archiveError"] = json!(true);
        }
        row.as_object_mut().unwrap().remove("usageHours");
        rows.push(row);
    }
    Ok(rows)
}
// A user-triggered, single-ID read. Never resolve a deleted credential or
// send a quota request. Missing usage must not overwrite a better archive.
async fn recover(host: &HostClient, id: &str, offset: i64) -> Result<Value, PluginFault> {
    let now = accounts::now_ms();
    let mut row = crate::archive::entry(host, id, offset, now).await?;
    if row["end"].is_number() && row["partial"] == false {
        row["recovery"] = json!("existing");
        return Ok(row);
    }
    let offset = row["offset"].as_i64().ok_or_else(invalid)?;
    let last = row["purchase"]["last"]
        .as_i64()
        .or_else(|| row["closure"]["last"].as_i64())
        .unwrap_or(day(now, offset));
    let first = row["purchase"]["start"].as_i64().unwrap_or(last - 365);
    let start = midnight(first.max(last - 365), offset);
    let mut end = now.min(midnight(last + 1, offset));
    if row["identity"]["freeSince"].is_number()
        && let Some(stop) = crate::archive::paid_until(&row["identity"], &row, now)
    {
        end = end.min(stop);
        if end <= start {
            row["recovery"] = json!("missing");
            return Ok(row);
        }
    }
    let (version, mut ledger) = pricing::read(host).await?;
    if version.is_some() {
        ledger.current_preview(start)?;
    } else {
        ledger.preview(host).await;
    }
    let mut s = Service::default();
    let partial = trends::scan(host, start, end, None, Some(id.to_owned()), |r| {
        if r.data.account_ref.as_deref() == Some(id) {
            s.add(&r.data, r.request_counted, r.usage_counted, offset, &ledger);
        }
    })
    .await?;
    if partial || s.success == 0 || last - first >= 366 {
        row["recovery"] = json!(if partial || last - first >= 366 {
            "partial"
        } else {
            "missing"
        });
        return Ok(row);
    }
    let mut recovered = json!({"id":id,"version":row["version"],"defaults":row["defaults"],"today":day(now,offset),"offset":offset,
        "start":start,"end":end,"truncated":false,"partial":false,"quotaPartial":true,"quotaDeferred":true,
        "firstRecord":s.first_record,"lastUsage":s.last_usage,"first":s.first,"last":s.last,"active":s.active.len(),
        "requests":s.requests,"success":s.success,"usage":s.usage,"input":s.input,"output":s.output,"tokens":s.tokens,
        "known":s.known,"usd":s.usd,"priced":s.priced,"reference":s.reference,"cycles":[],"early":0,"rollbacks":0,"gaps":0,
        "recovered":true});
    if row["cycles"].as_array().is_some_and(|v| !v.is_empty()) && row["start"] == start {
        recovered["cycles"] = row["cycles"].clone();
    }
    recovered["usageHours"] = json!(s.hours);
    crate::archive::snapshot(host, id, &recovered).await?;
    let mut saved = crate::archive::entry(host, id, offset, now).await?;
    saved["recovery"] = json!(if saved["recovered"] == true && saved["partial"] == false {
        "found"
    } else {
        "existing"
    });
    Ok(saved)
}
fn end_origin(
    mut old: Option<Purchase>,
    origin: &Origin,
    start: i64,
    now: i64,
) -> Result<Value, PluginFault> {
    if !(-720..=840).contains(&origin.offset)
        || !(1..=start.min(day(now, origin.offset))).contains(&origin.last)
        || !matches!(
            origin.reason.as_str(),
            "banned" | "early" | "removed" | "other"
        )
    {
        return Err(invalid());
    }
    if let Some(p) = old.as_mut() {
        if p.last.is_some() || p.offset != origin.offset {
            return Err(invalid());
        }
        p.last = Some(origin.last);
        p.reason = Some(origin.reason.clone());
        if !p.valid(now) {
            return Err(invalid());
        }
        Ok(json!(p))
    } else {
        Ok(
            json!({"closure":Closure{last:origin.last,reason:origin.reason.clone(),offset:origin.offset}}),
        )
    }
}
fn expire(old: Option<Purchase>, last: i64, offset: i64, now: i64) -> Result<Value, PluginFault> {
    if !(1..=day(now, offset)).contains(&last) {
        return Err(invalid());
    }
    if let Some(mut p) = old {
        if p.last.is_some() || p.offset != offset {
            return Err(invalid());
        }
        p.last = Some(last);
        p.reason = Some("expired".into());
        if !p.valid(now) {
            return Err(invalid());
        }
        Ok(json!(p))
    } else {
        Ok(json!({"closure":Closure{last,offset,reason:"expired".into()}}))
    }
}
fn fits(value: &Value) -> bool {
    serde_json::to_vec(value).is_ok_and(|data| data.len() <= 4096)
}
async fn put_registration(
    host: &HostClient,
    key: String,
    expected_version: Option<u64>,
    value: Value,
) -> Result<u64, PluginFault> {
    let put = StatePutRequest {
        namespace: "lifespan".into(),
        key,
        expected_version,
        value,
    };
    let reply = host
        .call(host::STATE_PUT, json!(put), vec![])
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: StatePutResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
    Ok(result.version)
}
async fn save(
    host: &HostClient,
    id: String,
    version: Option<u64>,
    purchase: Purchase,
    origin: Option<Origin>,
    allow_expired: bool,
) -> Result<Value, PluginFault> {
    let now = accounts::now_ms();
    let value = json!(purchase);
    if !purchase.valid(now) || !fits(&value) {
        return Err(invalid());
    }
    let (current, old, previous_end) = stored(host, &id).await?;
    if current != version || (previous_end.is_some() && purchase.last.is_none()) {
        return Err(invalid());
    }
    let mut ids = BTreeSet::from([id.clone()]);
    let mut closure = None;
    if let Some(o) = origin {
        if purchase.replaces.as_ref() != Some(&o.id)
            || o.id == id
            || !crate::archive::known(host, &o.id).await?
        {
            return Err(invalid());
        }
        // Do not let a stale dialog close an account that has rejoined the paid pool.
        let accounts = accounts::account_facts(host, Some("openai".into())).await?;
        if accounts.iter().any(|a| a.account_id == o.id) {
            let profile = crate::profile(host, &o.id).await.ok_or_else(invalid)?;
            if profile["auth"] != "oauth"
                || !profile["plan"]
                    .as_str()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case("free"))
            {
                return Err(invalid());
            }
        }
        let (v, existing, ended) = stored(host, &o.id).await?;
        if o.version != v || ended.is_some() {
            return Err(invalid());
        }
        let record = end_origin(existing, &o, purchase.start, now)?;
        if !fits(&record) {
            return Err(invalid());
        }
        ids.insert(o.id.clone());
        closure = Some((o, record));
    } else if let Some(prev) = &purchase.replaces {
        let (_, parent, end) = stored(host, prev).await?;
        if (parent
            .as_ref()
            .is_some_and(|p| p.reason.as_deref() == Some("expired"))
            || end.is_some_and(|e| e.reason == "expired"))
            && !allow_expired
            && old.as_ref().and_then(|p| p.replaces.as_ref()) != Some(prev)
        {
            return Err(invalid());
        }
    }
    crate::archive::check_link(
        host,
        &id,
        &purchase,
        closure.as_ref().map(|(o, _)| (o.id.as_str(), o.last)),
    )
    .await?;
    crate::archive::remember(host, ids).await?;
    // CPR has per-record CAS only. Both records have been validated under the
    // dispatch mutex. A failed second write leaves a valid, independently
    // confirmed end. Report it explicitly and never replay either write.
    let confirmed = if let Some((o, record)) = closure {
        let saved = put_registration(host, o.id.clone(), o.version, record).await?;
        Some((o, saved))
    } else {
        None
    };
    let child = put_registration(host, id, version, value).await;
    if let Some((o, v)) = confirmed {
        let parent = crate::archive::entry(host, &o.id, o.offset, now).await.ok();
        return Ok(json!({"saved":child.ok(),"origin":parent,"closedVersion":v}));
    }
    Ok(json!({"saved":child?}))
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
        return Ok(json!({"rows":read(host, batch.ids, batch.offset,batch.summary).await?}));
    }
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let id = req.id;
    if !(-720..=840).contains(&req.offset) || id.is_empty() || id.len() > 160 {
        return Err(invalid());
    }
    if req.recover && (!req.archived || req.purchase.is_some() || crate::archive::manual(&id)) {
        return Err(invalid());
    }
    if req.archived {
        if !(crate::archive::known(host, &id).await?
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

    if let Some(last) = req.expire_free {
        if !req.archived
            || req.purchase.is_some()
            || req.origin.is_some()
            || req.recover
            || req.allow_expired
            || crate::archive::manual(&id)
        {
            return Err(invalid());
        }
        let row = crate::archive::entry(host, &id, req.offset, accounts::now_ms()).await?;
        let profile = crate::profile(host, &id).await.ok_or_else(invalid)?;
        if !pricing::free(&profile)
            || !row["identity"]["freeSince"].is_number()
            || row["offset"] != req.offset
        {
            return Err(invalid());
        }
        let (version, old, closed) = stored(host, &id).await?;
        if req.version != version || closed.is_some() {
            return Err(invalid());
        }
        let now = accounts::now_ms();
        let value = expire(old, last, req.offset, now)?;
        if !fits(&value) {
            return Err(invalid());
        }
        crate::archive::remember(host, BTreeSet::from([id.clone()])).await?;
        put_registration(host, id.clone(), version, value).await?;
        return crate::archive::entry(host, &id, req.offset, now).await;
    }
    if let Some(purchase) = req.purchase {
        return save(
            host,
            id,
            req.version,
            purchase,
            req.origin,
            req.allow_expired,
        )
        .await;
    }
    if req.origin.is_some() || req.allow_expired {
        return Err(invalid());
    }
    if req.archived {
        if req.recover {
            return recover(host, &id, req.offset).await;
        }
        return crate::archive::entry(host, &id, req.offset, accounts::now_ms()).await;
    }
    read(host, vec![id], req.offset, req.summary)
        .await?
        .pop()
        .ok_or_else(invalid)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expiration_never_invents_payment() {
        let value = expire(None, 20, 0, 21 * DAY).unwrap();
        assert_eq!(value["closure"]["reason"], "expired");
        assert!(value.get("price").is_none());
        assert!(expire(None, 22, 0, 21 * DAY).is_err());
        let p = json!({"price":60,"start":10,"offset":0,"charges":[{"kind":"refund","day":21,"amount":5}]});
        let saved = expire(Some(serde_json::from_value(p).unwrap()), 20, 0, 21 * DAY).unwrap();
        assert_eq!(saved["charges"][0]["amount"], 5.0);
        assert!(
            expire(
                Some(serde_json::from_value(saved).unwrap()),
                19,
                0,
                21 * DAY
            )
            .is_err()
        );
    }
    #[test]
    fn closing_an_unregistered_origin_creates_no_payment() {
        let mut o = Origin {
            id: "old".into(),
            version: None,
            last: 50,
            reason: "removed".into(),
            offset: 0,
        };
        let v = end_origin(None, &o, 50, 60 * DAY).unwrap();
        assert!(v.get("price").is_none() && v.get("start").is_none());
        assert!(matches!(
            serde_json::from_value::<Stored>(v),
            Ok(Stored::End { .. })
        ));
        assert!(end_origin(None, &o, 49, 60 * DAY).is_err());
        o.reason = "expired".into();
        assert!(end_origin(None, &o, 50, 60 * DAY).is_err());
    }
    #[test]
    fn ending_original_preserves_refunds_and_checks_paid_dates() {
        let o = Origin {
            id: "old".into(),
            version: Some(3),
            last: 50,
            reason: "early".into(),
            offset: 0,
        };
        let p = json!({"price":60,"start":40,"offset":0,"charges":[{"kind":"refund","day":55,"amount":10.0}]});
        let closed = end_origin(
            Some(serde_json::from_value(p.clone()).unwrap()),
            &o,
            51,
            60 * DAY,
        )
        .unwrap();
        assert_eq!(closed["charges"], p["charges"]);
        assert_eq!(closed["last"], 50);
        assert!(
            end_origin(
                Some(serde_json::from_value(closed).unwrap()),
                &o,
                51,
                60 * DAY
            )
            .is_err()
        );
    }
    #[test]
    fn daily_cache_replaces_recent_days_and_does_not_replay_closed_periods() {
        let mk = |end| Period {
            start: DAY,
            end,
            offset: 0,
            purchase: None,
            closure: None,
            version: None,
            days: BTreeMap::new(),
            resume: DAY,
            cache_version: None,
        };
        let history = || Daily {
            offset: 0,
            start: DAY,
            end: 10 * DAY + 1,
            pricing: Some(4),
            days: (1..=10)
                .map(|d| {
                    (
                        d,
                        Service {
                            input: 10,
                            usage: 1,
                            success: 1,
                            first: Some(d * DAY),
                            last: Some(d * DAY),
                            active: BTreeSet::from([d]),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        };
        let mut active = mk(10 * DAY + 100);
        active.resume_from(history(), Some(4), 10 * DAY + 100);
        assert_eq!(active.resume, 9 * DAY);
        assert_eq!(Service::combine(&active.days).input, 80);
        let mut closed = mk(6 * DAY);
        closed.resume_from(history(), Some(4), 10 * DAY + 100);
        assert_eq!(closed.resume, closed.end);
        let sum = Service::combine(&closed.days);
        assert_eq!(
            (sum.active.len(), sum.first, sum.last),
            (5, Some(DAY), Some(5 * DAY))
        );
        let mut changed = mk(11 * DAY);
        changed.resume_from(history(), Some(5), 11 * DAY);
        assert!(changed.days.is_empty());
        assert_eq!(changed.resume, DAY);
    }
    #[test]
    fn cache_serialization_keeps_day_keys_and_token_totals() {
        let d = Daily {
            offset: 480,
            start: DAY,
            end: 3 * DAY,
            pricing: None,
            days: BTreeMap::from([(
                2,
                Service {
                    input: 9_000_000_000,
                    output: 100,
                    usage: 5,
                    ..Default::default()
                },
            )]),
        };
        let restored: Daily = serde_json::from_value(json!(d)).unwrap();
        assert_eq!(restored.days[&2].input, 9_000_000_000);
    }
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

//! Join two host projections in memory. No prompts, request IDs or raw samples in the response.
use crate::{
    history::{self, DAY, Span},
    invalid,
    pricing::{self, Ledger, Quote},
};
use gateway_plugin_sdk::{PluginFault, call::services::usage::*, client::HostClient};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub async fn profiles(
    host: &HostClient,
    ids: &[String],
) -> Result<BTreeMap<String, Value>, PluginFault> {
    let mut out = BTreeMap::new();
    for chunk in ids.chunks(8) {
        let mut tasks = tokio::task::JoinSet::new();
        for id in chunk {
            let host = host.clone();
            let id = id.clone();
            tasks.spawn(async move {
                let p = crate::profile(&host, &id).await;
                (id, p)
            });
        }
        while let Some(value) = tasks.join_next().await {
            let (id, p) = value.map_err(|_| invalid())?;
            if let Some(profile) = p {
                out.insert(id, profile);
            }
        }
    }
    Ok(out)
}

#[derive(Default, Serialize)]
pub(crate) struct Amounts {
    count: u64,
    priced: u64,
    long: u64,
    reference: f64,
    base: f64,
    billed: f64,
    revenue: f64,
    input: u128,
    cached: u128,
    output: u128,
    hosted: f64,
    known: u64,
    resolved: u64,
    fallback: u64,
    substitute: f64,
}
impl Amounts {
    pub(crate) fn add(&mut self, d: &UsageRecordData, q: Option<&Quote>, sale: Option<f64>) {
        self.count += 1;
        let mut usd = None;
        if let UsageCost::Known {
            currency, amount, ..
        } = &d.cost
            && currency == "USD"
            && let Ok(n) = amount.parse::<f64>()
            && n.is_finite()
            && n >= 0.
        {
            usd = Some(n);
            self.hosted += n;
            self.known += 1;
        }
        if let Some(q) = q {
            self.priced += 1;
            self.long += u64::from(q.long);
            self.reference += q.reference;
            self.base += q.base;
            self.revenue += q.revenue;
            if q.billed {
                self.billed += q.reference
            }
        } else {
            self.long += u64::from(d.tokens.input_tokens.is_some_and(|v| v.0 > 272_000));
            // Only substitute when calculating estimated sales. Keep API and quota metrics pure.
            if let Some(price) = sale {
                if price == 0. {
                    self.resolved += 1;
                } else if let Some(n) = usd {
                    self.resolved += 1;
                    self.fallback += 1;
                    self.substitute += n;
                    self.revenue += n * price;
                }
            }
        }
        self.input += u128::from(d.tokens.input_tokens.unwrap_or_default().0);
        self.cached += u128::from(d.tokens.cached_input_tokens.unwrap_or_default().0);
        self.output += u128::from(d.tokens.output_tokens.unwrap_or_default().0);
    }
}
#[derive(Clone)]
pub struct Completion {
    pub at: i64,
    pub model: String,
    pub quote: Option<Quote>,
    pub tokens: [u64; 3],
    pub tier: &'static str,
    pub workload: Option<u128>,
}
#[derive(Default, Serialize)]
struct ModelUsage {
    count: usize,
    input: u128,
    cached: u128,
    output: u128,
    reference: f64,
    base: f64,
}
#[derive(Default, Serialize)]
struct Sample {
    points: f64,
    reference: f64,
    base: f64,
    records: usize,
    intervals: usize,
    duration: i64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    parts: BTreeMap<String, ModelUsage>,
    cost: f64,
    #[serde(rename = "costGap")]
    cost_gap: bool,
}
type Series = BTreeMap<(String, String, Option<String>, i64), Sample>;
#[derive(Default, Serialize)]
pub struct Coverage {
    incomplete: usize,
    unmatched: usize,
    unpriced: usize,
    empty: usize,
    unallocated: f64,
}
// Group contiguous readings before assigning a model: a rounded 1% jump may pay for
// several preceding completions. Never merge across a gap, plan, cycle or daily cut.
fn observation_blocks(spans: Vec<Span>, start: i64) -> Vec<Span> {
    let mut blocks = Vec::<Span>::new();
    for span in spans.into_iter().filter(|s| s.start >= start) {
        if let Some(last) = blocks.last_mut()
            && last.end == span.start
            && last.plan == span.plan
            && last.reset == span.reset
            && (last.end - start) / 600_000 == (span.end - start) / 600_000
        {
            last.end = span.end;
            last.delta += span.delta;
        } else {
            blocks.push(span);
        }
    }
    blocks
}
fn align(
    (id, ledger): (&str, &Ledger),
    plan: &str,
    spans: Vec<Span>,
    facts: Vec<Completion>,
    start: i64,
    out: &mut Series,
    coverage: &mut Coverage,
) {
    matched_blocks(plan, spans, facts, start, coverage, |span, matched| {
        let model = matched
            .iter()
            .all(|r| r.model == matched[0].model)
            .then(|| matched[0].model.clone());
        let mixed = model.is_none();
        let day = (span.end - start) / DAY;
        let s = out
            .entry((id.to_owned(), plan.to_owned(), model, day))
            .or_default();
        s.points += span.delta;
        s.records += matched.len();
        s.duration += span.end - span.start;
        s.intervals += 1;
        if span.delta > 0. {
            if let Some(rate) = ledger.weekly_rate(id, span.start, span.end) {
                s.cost += rate * span.delta / 100.;
            } else {
                s.cost_gap = true;
            }
        }
        for r in matched {
            let Some(q) = &r.quote else { continue };
            if mixed {
                let part = s.parts.entry(r.model.clone()).or_default();
                part.count += 1;
                part.input += u128::from(r.tokens[0]);
                part.cached += u128::from(r.tokens[1]);
                part.output += u128::from(r.tokens[2]);
                part.reference += q.reference;
                part.base += q.base;
            }
            s.reference += q.reference;
            s.base += q.base;
        }
    });
}
pub fn matched_blocks(
    plan: &str,
    spans: Vec<Span>,
    facts: Vec<Completion>,
    start: i64,
    coverage: &mut Coverage,
    mut visit: impl FnMut(&Span, &[Completion]),
) {
    let mut unpriced = 0;
    let mut points = 0.;
    visit_blocks(
        plan,
        spans,
        facts,
        start,
        coverage,
        |f| f.at,
        |span, matched| {
            if matched.iter().any(|r| r.quote.is_none()) {
                points += span.delta;
                unpriced += matched.len();
            } else {
                visit(span, matched)
            }
        },
    );
    coverage.unpriced += unpriced;
    coverage.unallocated += points;
}

// Token observations remain useful even if a catalogue entry is missing.
pub fn visit_blocks<T>(
    plan: &str,
    spans: Vec<Span>,
    mut facts: Vec<T>,
    start: i64,
    coverage: &mut Coverage,
    at: impl Fn(&T) -> i64,
    mut visit: impl FnMut(&Span, &[T]),
) {
    facts.sort_by_key(&at);
    let mut pos = 0;
    for span in observation_blocks(spans, start) {
        if span.plan != plan {
            continue;
        }
        // Host quota history uses completion time. The left observation already includes that request.
        while pos < facts.len() && at(&facts[pos]) <= span.start {
            coverage.unmatched += 1;
            pos += 1;
        }
        let first = pos;
        while pos < facts.len() && at(&facts[pos]) <= span.end {
            pos += 1;
        }
        let matched = &facts[first..pos];
        if matched.is_empty() {
            coverage.unallocated += span.delta;
            coverage.empty += 1;
            continue;
        }
        visit(&span, matched);
    }
    coverage.unmatched += facts.len() - pos;
}

#[derive(Default)]
struct Scan {
    outside: HashSet<String>,
    seen: HashSet<String>,
    duplicates: u64,
    partial: bool,
    groups: BTreeMap<(String, String, String), Amounts>,
    completions: BTreeMap<String, Vec<Completion>>,
    coverage: Coverage,
    traffic: crate::trends::Traffic,
    span_ms: i64,
    hourly: BTreeMap<i64, crate::trends::Traffic>,
    estimate: bool,
    reasons: BTreeMap<&'static str, u64>,
    calendar: Option<i64>,
    by_day: BTreeMap<i64, Amounts>,
}
impl Scan {
    fn record_day(&mut self, d: &UsageRecordData, q: Option<&Quote>, ledger: &Ledger) {
        if let Some(offset) = self.calendar {
            self.by_day
                .entry(crate::lifespan::day(d.started_at_ms, offset))
                .or_default()
                .add(d, q, ledger.sale(d));
        }
    }
    fn add(
        &mut self,
        r: UsageRecordFact,
        plans: &BTreeMap<String, String>,
        ledger: &Ledger,
        end: i64,
        collect: bool,
    ) {
        if !self.seen.insert(r.id) {
            self.duplicates += 1;
            return;
        }
        let d = r.data;
        let Some(id) = d.account_ref.as_ref().filter(|id| plans.contains_key(*id)) else {
            return;
        };
        // A closed account can still be listed by CPR. Apply the same
        // exclusive cutoff as the archive before grouping sales or tokens.
        if ledger
            .service(id)
            .is_some_and(|(_, until)| d.started_at_ms >= until)
        {
            return;
        }
        if !ledger.has_member(&d, id) && (r.usage_counted || d.outcome == UsageOutcome::Succeeded) {
            self.outside.insert(id.clone());
        }
        if r.request_counted && !collect {
            self.traffic.record(&d);
            if d.started_at_ms >= end - self.span_ms {
                self.hourly
                    .entry(
                        (d.started_at_ms - end + self.span_ms)
                            / if self.span_ms > DAY {
                                DAY
                            } else {
                                history::HOUR
                            },
                    )
                    .or_default()
                    .record(&d);
            }
        }
        if !r.usage_counted {
            return;
        }
        let model = d.model.clone().unwrap_or_default();
        let quote = match ledger.calculate(&d) {
            Ok(q) => Some(q),
            Err(reason) => {
                *self.reasons.entry(reason).or_default() += 1;
                None
            }
        };
        self.record_day(&d, quote.as_ref(), ledger);
        self.groups
            .entry((id.clone(), d.client_key_ref.clone(), model.clone()))
            .or_default()
            .add(
                &d,
                quote.as_ref(),
                if self.estimate && quote.is_none() {
                    ledger.sale(&d)
                } else {
                    None
                },
            );
        if !collect {
            return;
        }
        if let Some(at) = d
            .completed_at_ms
            .filter(|t| *t >= d.started_at_ms && *t < end)
        {
            self.completions
                .entry(id.clone())
                .or_default()
                .push(Completion {
                    at,
                    model,
                    quote,
                    tier: service_tier(&d),
                    workload: workload(&d),
                    tokens: [
                        d.tokens.input_tokens.unwrap_or_default().0,
                        d.tokens.cached_input_tokens.unwrap_or_default().0,
                        d.tokens.output_tokens.unwrap_or_default().0,
                    ],
                });
        } else {
            self.coverage.unmatched += 1;
        }
    }
}

pub fn service_tier(d: &UsageRecordData) -> &'static str {
    match d
        .service_tier
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "" | "standard" | "default" => "Standard",
        "priority" | "fast" => "Fast",
        "flex" => "Flex",
        "ultrafast" => "Ultrafast",
        _ => "",
    }
}

pub fn workload(d: &UsageRecordData) -> Option<u128> {
    let t = &d.tokens;
    if t.image_input_tokens.is_some_and(|n| n.0 > 0)
        || t.image_output_tokens.is_some_and(|n| n.0 > 0)
    {
        return None;
    }
    let fresh = t.input_tokens?.0.checked_sub(t.cached_input_tokens?.0)?;
    Some(u128::from(fresh) + u128::from(t.output_tokens?.0))
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct CapacitySample {
    points: f64,
    value: f64,
    work_points: f64,
    work: u128,
    checks: usize,
    absolute_error: f64,
}
impl CapacitySample {
    fn add(&mut self, span: &Span, matched: &[Completion]) {
        if let Some(value) = matched
            .iter()
            .map(|r| r.quote.as_ref().map(|q| q.reference))
            .sum::<Option<f64>>()
        {
            self.points += span.delta;
            self.value += value;
        }
        if let Some(work) = matched.iter().map(|r| r.workload).sum::<Option<u128>>() {
            // Score each completed block against earlier observations only.
            if self.work_points >= 5. && self.work > 0 && work > 0 {
                let predicted = work as f64 * self.work_points / self.work as f64;
                self.absolute_error += (predicted - span.delta).abs();
                self.checks += 1;
            }
            self.work_points += span.delta;
            self.work += work;
        }
    }
}

// Only return aggregates. Never attribute a completion to the window before a reset.
fn window_stats(
    h: history::History,
    facts: Vec<Completion>,
    plan: &str,
    start: i64,
    end: i64,
    length: i64,
) -> Value {
    if h.read_incomplete {
        return Value::Null;
    }
    let reset = h
        .latest
        .and_then(|s| s.reset_at_ms)
        .filter(|r| *r > end && *r <= end + length);
    let mut used = 0.;
    let mut missing = 0;
    for fact in facts
        .iter()
        .filter(|f| reset.is_some_and(|r| f.at >= r - length))
    {
        if let Some(q) = &fact.quote {
            used += q.reference;
        } else {
            missing += 1;
        }
    }
    let mut total = CapacitySample::default();
    let mut models = BTreeMap::<String, CapacitySample>::new();
    visit_blocks(
        plan,
        h.spans,
        facts,
        start,
        &mut Coverage::default(),
        |f| f.at,
        |span, matched| {
            total.add(span, matched);
            let first = &matched[0];
            if !first.model.is_empty()
                && !first.tier.is_empty()
                && matched
                    .iter()
                    .all(|r| r.model == first.model && r.tier == first.tier)
            {
                models
                    .entry(format!("{} · {}", first.model, first.tier))
                    .or_default()
                    .add(span, matched);
            }
        },
    );
    json!({"reset":reset,"used":used,"missing":missing,"points":total.points,"value":total.value,
    "checks":total.checks,"absoluteError":total.absolute_error,"workPoints":total.work_points,"work":total.work,"models":models})
}

pub enum Basis {
    History,
    Estimate(bool, i64),
    Current,
}
pub async fn report(
    host: &HostClient,
    ids: Vec<String>,
    key: Option<String>,
    end: i64,
    period: (u8, Option<u8>),
    window: &str,
    basis: Basis,
) -> Result<Value, PluginFault> {
    let (days, hours) = period;
    if hours.is_some() && (hours != Some(5) || days != 1 || window != "summary") {
        return Err(invalid());
    }
    if !matches!(days, 1 | 7) || !matches!(window, "summary" | "week" | "short" | "capacity") {
        return Err(invalid());
    }
    let start = end - hours.map_or(i64::from(days) * DAY, |n| i64::from(n) * history::HOUR);
    let (version, mut ledger) = pricing::read(host).await?;
    ledger.preview(host).await;
    let current = matches!(basis, Basis::Current);
    let estimate = !matches!(basis, Basis::History);
    if current {
        ledger.current_preview(start)?;
    }
    let estimated_before = if estimate {
        ledger.extend_preview(start)
    } else {
        None
    };
    let profiles = profiles(host, &ids).await?;
    let plans: BTreeMap<_, _> = profiles
        .iter()
        .filter(|(_, p)| pricing::paid(p))
        .map(|(id, p)| {
            (
                id.clone(),
                p["plan"].as_str().unwrap_or_default().trim().to_lowercase(),
            )
        })
        .collect();
    let members: Vec<_> = plans.keys().cloned().collect();
    let full = matches!(basis, Basis::Estimate(true, _)) && key.is_none() && window != "capacity";
    let automatic = estimate && !current && key.is_none() && window != "capacity";
    let mut retired = if let Basis::Estimate(_, offset) = basis
        && automatic
    {
        crate::settlement::load(host, &mut ledger, &members, full, &profiles, offset).await?
    } else {
        crate::settlement::Historical::default()
    };
    let mut past = Amounts::default();
    let mut counts = BTreeMap::new();
    let participation = if key.is_some() || window == "capacity" {
        BTreeMap::new()
    } else {
        ledger.participation(&members, start, end)
    };
    let mut scan = Scan {
        span_ms: end - start,
        calendar: match basis {
            Basis::Estimate(true, offset) if full && window == "summary" && days == 7 => {
                Some(offset)
            }
            _ => None,
        },
        estimate,
        ..Default::default()
    };
    if !plans.is_empty() || !retired.rows.is_empty() {
        let mut reader = host
            .scan_usage_records(ScanUsageRecords {
                filter: UsageReadFilter {
                    routing_group_ref: None,
                    records: UsageRecordFilter {
                        start_ms: start,
                        end_ms: end,
                        provider: Some("openai".into()),
                        model: None,
                        account_ref: None,
                        client_key_ref: key.clone(),
                    },
                },
                batch_size: Some(512),
            })
            .await?;
        'pages: loop {
            match reader.next_batch().await {
                Ok(None) => break,
                Err(_) => {
                    scan.partial = true;
                    break;
                }
                Ok(Some(batch)) => {
                    for item in batch.items {
                        let UsageReadItem::Record(r) = item else {
                            scan.partial = true;
                            break 'pages;
                        };
                        if key.as_ref().is_some_and(|k| k != &r.data.client_key_ref)
                            || !(start..end).contains(&r.data.started_at_ms)
                            || r.data.provider.as_deref() != Some("openai")
                        {
                            scan.partial = true;
                            continue;
                        }
                        if let Some(id) = r.data.account_ref.as_ref()
                            && retired.rows.contains_key(id)
                        {
                            if scan.seen.insert(r.id)
                                && r.usage_counted
                                && retired.accepts(&ledger, id, r.data.started_at_ms)
                            {
                                let d = &r.data;
                                let quote = ledger
                                    .calculate(d)
                                    .map_err(|reason| {
                                        *scan.reasons.entry(reason).or_default() += 1;
                                    })
                                    .ok();
                                past.add(d, quote.as_ref(), ledger.sale(d));
                                scan.record_day(d, quote.as_ref(), &ledger);
                                *counts.entry(id.clone()).or_default() += 1;
                            }
                        } else {
                            scan.add(
                                *r,
                                &plans,
                                &ledger,
                                end,
                                window != "summary" && key.is_none(),
                            );
                        }
                        if scan.seen.len() >= 200_000 || scan.groups.len() >= 1500 {
                            scan.partial = true;
                            break 'pages;
                        }
                    }
                }
            }
        }
        reader.close().await?;
    }
    if window == "capacity" {
        if days != 7 || key.is_some() {
            return Err(invalid());
        }
        let mut balances = BTreeMap::new();
        if !scan.partial {
            let active: Vec<_> = scan.completions.keys().cloned().collect();
            for chunk in active.chunks(8) {
                let mut tasks = tokio::task::JoinSet::new();
                for id in chunk {
                    let host = host.clone();
                    let id = id.clone();
                    tasks.spawn(async move {
                        let short = history::load(&host, &id, history::SHORT, end).await;
                        let week = history::load(&host, &id, history::WEEK, end).await;
                        (id, short, week)
                    });
                }
                while let Some(result) = tasks.join_next().await {
                    let (id, short, week) = result.map_err(|_| invalid())?;
                    let facts = scan.completions.remove(&id).unwrap_or_default();
                    let plan = &plans[&id];
                    let short =
                        window_stats(short, facts.clone(), plan, start, end, 5 * history::HOUR);
                    let week = window_stats(week, facts, plan, start, end, 7 * DAY);
                    balances.insert(id, json!({"short":short,"week":week}));
                }
            }
        }
        return Ok(
            json!({"plans":plans,"balances":balances,"partial":scan.partial,"unmatched":scan.coverage.unmatched}),
        );
    }
    retired.settle(&ledger, start, end, &counts);
    // A frozen denominator may contain an already closed member. Preserve
    // their unassigned fixed share as a pool expense, never a second purchase.
    let common = if full {
        let allocated = participation.values().map(|v| v.0).sum::<f64>() + retired.cost;
        (ledger.fixed(start, end) + ledger.purchases(start, end) - allocated).max(0.)
    } else {
        0.
    };
    let costs: BTreeMap<_, _> = participation
        .iter()
        .map(|(id, &(amount, duration))| {
            let valid = if ledger.unknown.contains_key(id) {
                false
            } else if ledger.registered(id) {
                !scan.outside.contains(id)
            } else {
                duration == end - start
                    || (duration > 0 && ledger.covers_start(start) && !scan.outside.contains(id))
            };
            (id, valid.then_some(amount))
        })
        .collect();
    let purchases = if automatic && window == "summary" && days == 1 && hours.is_none() {
        ledger.purchase_summary(&members)
    } else {
        BTreeMap::new()
    };
    let mut calendar = Vec::new();
    if let Some(offset) = scan.calendar
        && version.is_some()
        && !scan.partial
        && profiles.len() == ids.len()
    {
        let today = crate::lifespan::day(end - 1, offset);
        for day in (today - 6..=today).rev() {
            let a = day * DAY - offset * 60_000;
            let b = (a + DAY).min(end);
            let totals = scan.by_day.remove(&day).unwrap_or_default();
            let paid = ledger.purchases(a, b);
            let fixed = ledger.fixed(a, b);
            let adjustment = ledger.adjustments(a, b);
            let visible_credit =
                (totals.priced + totals.resolved == totals.count).then_some(totals.revenue);
            let credit = visible_credit.filter(|_| !retired.credit_gap_during(&ledger, a, b));
            let complete = !retired.cost_gap && costs.values().all(Option::is_some);
            calendar.push(json!({"day":day,"regular":paid-adjustment,"fixed":fixed,"adjustment":adjustment,"credit":credit,
                "net":credit.filter(|_|complete).map(|n|paid+fixed-n),
                "estimatedNet":visible_credit.filter(|_|complete && credit.is_none()).map(|n|paid+fixed-n)}));
        }
    }
    let mut series = Series::new();
    if window != "summary" && key.is_none() && !scan.partial {
        let bucket = if window == "week" {
            history::WEEK
        } else {
            history::SHORT
        };
        let active: Vec<_> = scan.completions.keys().cloned().collect();
        for chunk in active.chunks(8) {
            let mut tasks = tokio::task::JoinSet::new();
            for id in chunk {
                let host = host.clone();
                let id = id.clone();
                tasks.spawn(async move {
                    let h = history::load(&host, &id, bucket, end).await;
                    (id, h)
                });
            }
            while let Some(r) = tasks.join_next().await {
                let (id, h) = r.map_err(|_| invalid())?;
                let facts = scan.completions.remove(&id).unwrap_or_default();
                if h.read_incomplete {
                    scan.coverage.incomplete += 1;
                    scan.coverage.unmatched += facts.len();
                } else {
                    align(
                        (&id, &ledger),
                        &plans[&id],
                        h.spans,
                        facts,
                        start,
                        &mut series,
                        &mut scan.coverage,
                    );
                }
            }
            if series.len() > 4000 {
                scan.partial = true;
                series.clear();
                break;
            }
        }
    }
    let samples:Vec<_>=series.into_iter().map(|((id,plan,model,day),stats)|{
        json!({"id":id,"plan":plan,"model":model,"day":day,"stats":stats})
    }).collect();
    let hourly: BTreeMap<_, _> = scan
        .hourly
        .into_iter()
        .map(|(i, v)| (i, v.finish()))
        .collect();
    let groups: Vec<_> = scan
        .groups
        .into_iter()
        .map(|((id, key, model), stats)| json!({"id":id,"key":key,"model":model,"stats":stats}))
        .collect();
    Ok(
        json!({"version":version,"start":start,"end":end,"days":days,"hours":(end-start)/history::HOUR,"window":window,"plans":plans,
        "purchases":purchases,"adjustments":ledger.adjustments(start,end),"calendar":calendar,"retiredCost":retired.cost,"retiredCount":retired.count,"retiredGap":retired.cost_gap,
        "retiredRevenueGap":retired.revenue_gap,"retiredUsageGap":retired.usage_gap,"visibleHistory":retired.visible_only,"gaps":retired.gaps,"past":past,
        "commonCost":common,"inferred":members.iter().filter(|id|ledger.inferred.contains(*id)).count(),
        "historicalInferred":retired.inferred,"freeCount":profiles.values().filter(|p|pricing::free(p)).count(),"missingProfiles":ids.len()-profiles.len(),"costs":costs,"participation":participation,"registered":members.iter().filter(|id|ledger.registered(id)&& !ledger.inferred.contains(*id)).count(),"groups":groups,"samples":samples,
        "current":current,"traffic":scan.traffic.finish(),"hourly":hourly,"estimatedBefore":estimated_before,"reasons":scan.reasons,"coverage":scan.coverage,"partial":scan.partial,"duplicates":scan.duplicates}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listed_account_stops_at_confirmed_end_and_free_is_excluded() {
        let mut scan = Scan {
            span_ms: 7 * DAY,
            ..Scan::default()
        };
        let mut ledger = Ledger::default();
        ledger.add_purchase(
            "a".into(),
            crate::lifespan::estimate(DAY, 0, Some(4), 32., 24, 7 * DAY).unwrap(),
        );
        let plans = BTreeMap::from([("a".to_string(), "plus".to_string())]);
        for (id, at) in [("a", 5 * DAY - 1), ("a", 5 * DAY), ("free", 3 * DAY)] {
            let mut data = pricing::tests::request(at);
            data.account_ref = Some(id.into());
            scan.add(
                UsageRecordFact {
                    id: at.to_string(),
                    usage_counted: true,
                    request_counted: true,
                    recovered: false,
                    user_agent: None,
                    reasoning_effort: None,
                    subagent_kind: None,
                    request_kind: None,
                    routing_scope: None,
                    routing_group_refs: vec![],
                    data,
                },
                &plans,
                &ledger,
                7 * DAY,
                false,
            );
        }
        assert!(scan.outside.is_empty());
        assert_eq!(scan.groups.values().map(|a| a.count).sum::<u64>(), 1);
    }
    #[test]
    fn incomplete_history_cannot_supply_window_estimates() {
        let mut h = history::History::default();
        h.read_incomplete = true;
        assert_eq!(window_stats(h, vec![], "plus", 0, DAY, DAY), Value::Null);
    }
    #[test]
    fn known_usd_never_becomes_token_value_or_double_sales() {
        let mut d = crate::pricing::tests::request(1);
        d.cost = UsageCost::Known {
            source: UsageCostSource::Calculated,
            currency: "USD".into(),
            amount: "14".into(),
        };
        let mut a = Amounts::default();
        a.add(&d, None, Some(0.5));
        assert_eq!(
            (a.known, a.long, a.input, a.priced, a.revenue, a.reference),
            (1, 1, 300000, 0, 7., 0.)
        );
        let q = Quote {
            reference: 10.,
            base: 8.,
            long: true,
            billed: true,
            revenue: 5.,
        };
        a.add(&d, Some(&q), Some(0.5));
        d.cost = UsageCost::Unavailable;
        a.add(&d, None, Some(0.5));
        a.add(&d, None, Some(0.));
        assert_eq!(
            (
                a.count, a.priced, a.fallback, a.resolved, a.hosted, a.revenue
            ),
            (4, 1, 1, 2, 28., 12.)
        );
    }
    fn span(start: i64, end: i64, delta: f64) -> Span {
        Span {
            start,
            end,
            plan: "plus".into(),
            reset: 1000,
            delta,
        }
    }
    fn fact(at: i64, model: &str) -> Completion {
        Completion {
            at,
            model: model.into(),
            tier: "Standard",
            workload: Some(6),
            tokens: [10, 7, 3],
            quote: (!model.is_empty()).then_some(Quote {
                reference: 3.,
                base: 2.,
                long: true,
                billed: false,
                revenue: 0.,
            }),
        }
    }
    #[test]
    fn calibration_compares_prior_rate_before_learning_from_the_next_block() {
        let mut sample = CapacitySample::default();
        sample.add(&span(10, 20, 6.), &[fact(20, "a")]);
        sample.add(&span(20, 30, 4.), &[fact(30, "a")]);
        assert_eq!((sample.checks, sample.absolute_error), (1, 2.));
        sample.add(&span(30, 40, 5.), &[fact(40, "a")]);
        assert_eq!((sample.checks, sample.absolute_error), (2, 2.));
    }

    #[test]
    fn matched_interval_includes_right_boundary_and_retains_zero_deltas() {
        let mut out = Series::new();
        let mut coverage = Coverage::default();
        align(
            ("a", &Ledger::default()),
            "plus",
            vec![span(10, 20, 0.), span(20, 30, 3.), span(30, 600_000, 2.)],
            vec![
                fact(40, "x"),
                fact(30, "x"),
                fact(10, "x"),
                fact(20, "x"),
                fact(33, "y"),
            ],
            0,
            &mut out,
            &mut coverage,
        );
        let x = &out[&("a".into(), "plus".into(), Some("x".into()), 0)];
        assert_eq!((x.points, x.records, x.reference, x.base), (3., 2, 6., 4.));
        let mixed = &out[&("a".into(), "plus".into(), None, 0)];
        assert_eq!((mixed.points, mixed.records), (2., 2));
        assert!(x.parts.is_empty());
        assert_eq!(mixed.parts["x"].count, 1);
        assert_eq!(mixed.parts["y"].cached, 7);
        assert_eq!(
            mixed.parts.values().map(|p| p.reference).sum::<f64>(),
            mixed.reference
        );
        assert!(mixed.cost_gap);
        assert_eq!(coverage.unmatched, 1);
    }
    #[test]
    fn integer_steps_are_grouped_before_model_attribution() {
        let mut out = Series::new();
        let mut c = Coverage::default();
        align(
            ("a", &Ledger::default()),
            "plus",
            vec![span(0, 10, 0.), span(10, 20, 1.)],
            vec![fact(5, "x"), fact(20, "y")],
            0,
            &mut out,
            &mut c,
        );
        assert_eq!(out.len(), 1);
        let mixed = &out[&("a".into(), "plus".into(), None, 0)];
        assert_eq!((mixed.points, mixed.records, mixed.intervals), (1., 2, 1));
    }
    #[test]
    fn missing_price_excludes_entire_span_and_gaps_do_not_bridge() {
        let mut out = Series::new();
        let mut c = Coverage::default();
        align(
            ("a", &Ledger::default()),
            "plus",
            vec![span(5, 10, 1.), span(10, 20, 3.), span(30, 40, 1.)],
            vec![fact(6, "x"), fact(11, "x"), fact(20, ""), fact(21, "y")],
            7,
            &mut out,
            &mut c,
        );
        assert!(out.is_empty());
        assert_eq!(
            (c.unmatched, c.unpriced, c.empty, c.unallocated),
            (2, 2, 1, 4.)
        );
    }
    #[test]
    fn scenario_separates_tiers_and_does_not_require_price() {
        let mut h = history::History::default();
        h.spans = vec![
            span(0, 10, 6.),
            span(10, 600_000, 4.),
            span(600_000, 1_200_000, 3.),
        ];
        let mut unpriced = fact(5, "x");
        unpriced.quote = None;
        let mut fast = fact(12, "x");
        fast.tier = "Fast";
        let out = window_stats(
            h,
            vec![unpriced, fast, fact(13, "x"), fact(600_001, "y")],
            "plus",
            0,
            DAY,
            DAY,
        );
        assert_eq!(out["workPoints"], 13.);
        assert_eq!(out["points"], 7.);
        assert_eq!(out["models"]["x · Standard"]["workPoints"], 6.);
        assert_eq!(out["models"]["x · Standard"]["points"], 0.);
        assert_eq!(out["models"]["y · Standard"]["points"], 3.);
        assert_eq!(out["models"].as_object().unwrap().len(), 2);
    }
}

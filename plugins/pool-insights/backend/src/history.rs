//! The host pages by completion, not observation time. Sort only after collecting the baseline.
use gateway_plugin_sdk::{
    call::data::{QuotaHistoryQuery, QuotaHistorySample as Sample},
    client::HostClient,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 24 * HOUR;
pub const WEEK: &str = "codex:604800s";
pub const SHORT: &str = "codex:18000s";

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    partial: bool,
    pub read_incomplete: bool,
    #[serde(skip)]
    pub spans: Vec<Span>,
    omitted_ends: usize,
    omitted_increases: usize,
    merged_resets: usize,
    plan_conflict: Option<i64>,
    pub gaps: usize,
    #[serde(skip)]
    pub early: usize,
    #[serde(skip)]
    pub resets: Vec<Reset>,
    #[serde(skip)]
    measured: Vec<Span>,
    #[serde(skip)]
    pub finished: Vec<(String, f64)>,
    pub rollbacks: usize,
    observed_7d: Option<f64>,
    // Observed weekly consumption by rolling day, separate from forecast inputs.
    daily: Vec<(usize, String, f64)>,
    recent: Vec<(usize, String, f64)>,
    pub latest: Option<Sample>,
    // End timestamp, observed increase, elapsed milliseconds and historical plan.
    #[serde(skip)]
    increases: Vec<(i64, f64, i64, String)>,
    // Last observation, total delta, duration, plan, intervals and exact positive pairs.
    #[serde(rename = "increases")]
    hourly: Vec<(i64, f64, i64, String, usize, usize)>,
    // Preserve the matched numerator and denominator before hourly aggregation.
    pub pairs: (usize, f64, f64),
    // Reset timestamp, distance from last observation, upper bound, plan, exclusion reason.
    ends: Vec<(i64, i64, Option<f64>, String, &'static str)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reset {
    from: i64,
    at: i64,
    expected: i64,
    next: i64,
    plan: String,
    restored: Option<f64>,
}
#[derive(Debug, Clone)]
pub struct Span {
    pub start: i64,
    pub end: i64,
    pub delta: f64,
    pub plan: String,
    pub reset: i64,
}

#[derive(Default)]
struct Cycle {
    last: i64,
    high: f64,
    used: f64,
    issue: &'static str,
    reset: i64,
    early: bool,
    plan: String,
}

#[cfg(test)]
fn summarize(samples: Vec<Sample>, end: i64, partial: bool) -> History {
    summarize_since(samples, end, partial, end - 7 * DAY, false)
}

fn summarize_since(
    mut samples: Vec<Sample>,
    end: i64,
    partial: bool,
    start: i64,
    lifetime: bool,
) -> History {
    let mut out = History {
        partial,
        read_incomplete: partial,
        ..Default::default()
    };
    samples.sort_by_key(|s| s.observed_at_ms);
    let mut cycles = BTreeMap::<i64, Cycle>::new();
    let mut previous: Option<i64> = None;
    let mut index = 0;
    while index < samples.len() {
        let s = &samples[index];
        let t = s.observed_at_ms;
        let mut conflict = false;
        let mut conflicting_plan = false;
        index += 1;
        while index < samples.len() && samples[index].observed_at_ms == t {
            conflicting_plan |= samples[index].plan_type != s.plan_type;
            conflict |= &samples[index] != s;
            index += 1;
        }
        let reset = s.reset_at_ms.unwrap_or_default();
        let plan = s.plan_type.as_deref().unwrap_or("").trim().to_lowercase();
        // Plan evidence survives missing reset timestamps and output truncation.
        if (1..end).contains(&t) {
            if conflicting_plan {
                out.plan_conflict = Some(t);
            } else if !plan.is_empty() {
                out.latest = Some(s.clone());
            }
        }
        // Compare against the original reset, never chain successive small shifts.
        let anchor = previous
            .filter(|old| reset > t && cycles[old].reset > t && old.abs_diff(reset) <= 60_000)
            .unwrap_or(reset);
        if conflict
            || !(1..end).contains(&t)
            || reset <= t
            || !(0.0..=100.0).contains(&s.used_percent)
        {
            out.gaps += 1;
            if let Some(c) = cycles.get_mut(&anchor) {
                c.issue = if conflict {
                    "同刻读数冲突"
                } else {
                    "读数异常"
                };
            }
            previous = None;
            continue;
        }
        if let Some(old) = previous
            && old != anchor
        {
            out.gaps += 1;
            if let Some(c) = cycles.get_mut(&old)
                && c.reset > t
            {
                out.early += 1;
                c.early = true;
                // A moved timestamp alone is not evidence of additional quota.
                let matched =
                    c.issue.is_empty() && c.plan == plan && !plan.is_empty() && plan != "unknown";
                out.resets.push(Reset {
                    from: c.last,
                    at: t,
                    expected: c.reset,
                    next: reset,
                    plan: plan.clone(),
                    restored: (matched && c.used > s.used_percent)
                        .then_some(c.used - s.used_percent),
                });
            }
        }
        let c = cycles.entry(anchor).or_default();
        if c.last > 0 && c.reset != reset {
            out.merged_resets += 1;
        }
        c.reset = reset;
        if c.last > 0 {
            let duration = t - c.last;
            if c.plan == plan && s.used_percent < c.high {
                c.issue = "用量回退";
                out.rollbacks += 1;
            } else if previous != Some(anchor)
                || (!lifetime && duration > 4 * HOUR)
                || c.plan != plan
                || c.last < start
            {
                out.gaps += 1;
            } else {
                let delta = s.used_percent - c.high;
                out.spans.push(Span {
                    start: c.last,
                    end: t,
                    delta,
                    plan: plan.clone(),
                    reset: anchor,
                });
                *out.observed_7d.get_or_insert(0.) += delta;
                if c.last >= end - DAY {
                    out.increases.push((t, delta, duration, plan.clone()));
                } else if t >= end - DAY {
                    out.gaps += 1
                }
            }
            if c.plan != plan {
                c.issue = "套餐变化";
                c.high = 0.0
            }
        }
        c.plan = plan;
        c.used = s.used_percent;
        c.high = c.high.max(s.used_percent);
        c.last = t;
        previous = Some(anchor);
    }
    // A rollback or an unexpected reset invalidates the cycle for value attribution.
    // For lifetime consumption retain confirmed increases before an early reset.
    // Never count a drop as consumed or infer how much a reset card replenished.
    if lifetime {
        if !partial {
            out.finished = cycles
                .into_values()
                .filter(|c| {
                    c.last >= start
                        && c.reset <= end
                        && !c.early
                        && c.issue.is_empty()
                        && !c.plan.is_empty()
                        && c.plan != "unknown"
                })
                .map(|c| (c.plan, c.high))
                .collect();
        }
        return out;
    }
    out.measured = out.spans.clone();
    out.spans.retain(|s| {
        cycles
            .get(&s.reset)
            .is_some_and(|c| c.issue.is_empty() && !c.early)
    });
    for c in cycles.into_values() {
        if (end - 7 * DAY..end).contains(&c.reset) || c.early {
            let reason = if c.early {
                "周期提前变化"
            } else {
                c.issue
            };
            out.ends.push((
                c.reset,
                c.reset - c.last,
                reason.is_empty().then_some(100. - c.high),
                c.plan,
                reason,
            ));
        }
    }
    // Limit transport size independently. Preserve recent evidence in each series.
    out.ends.sort_by_key(|row| row.0);
    out.omitted_ends = out.ends.len().saturating_sub(64);

    out.partial |= out.omitted_ends + out.omitted_increases > 0;
    out.ends.drain(..out.omitted_ends);

    out
}

fn consumption(spans: &[Span], end: i64, count: i64, step: i64) -> Vec<(usize, String, f64)> {
    let start = end - count * step;
    let mut totals = BTreeMap::new();
    for span in spans {
        if span.start >= start && span.end < end {
            let slot = ((span.end - start) / step) as usize;
            *totals.entry((slot, span.plan.clone())).or_insert(0.) += span.delta;
        }
    }
    totals
        .into_iter()
        .map(|((slot, plan), delta)| (slot, plan, delta))
        .collect()
}

#[test]
fn consumption_excludes_cross_boundary_and_preserves_measured_zero() {
    let span = |start, end, delta| Span {
        start,
        end,
        delta,
        plan: "plus".into(),
        reset: 0,
    };
    let spans = [
        span(4, 6, 5.),
        span(6, 7, 0.),
        span(7, 9, 2.),
        span(8, 9, 1.),
    ];
    assert_eq!(
        consumption(&spans, 10, 5, 1),
        vec![(2, "plus".into(), 0.), (4, "plus".into(), 3.)]
    );
}

// Pair before folding. Two increases in the same hour may cover different intervals.
pub fn aggregate(week: &mut History, short: &mut History, end: i64) {
    week.daily = consumption(&week.measured, end, 7, DAY);
    week.recent = consumption(&week.measured, end, 5, HOUR);
    let weekly: BTreeMap<_, _> = week
        .increases
        .iter()
        .filter(|r| r.1 > 0.)
        .map(|r| ((r.0, r.2, r.3.as_str()), r.1))
        .collect();
    if let Some(plan) = short.latest.as_ref().and_then(|s| s.plan_type.as_deref()) {
        let plan = plan.trim().to_lowercase();
        for (t, delta, duration, p) in &short.increases {
            if *delta > 0.
                && p == &plan
                && let Some(w) = weekly.get(&(*t, *duration, p.as_str()))
            {
                short.pairs.0 += 1;
                short.pairs.1 += delta;
                short.pairs.2 += w;
            }
        }
    }
    fold(short, end, &weekly);
    drop(weekly);
    fold(week, end, &BTreeMap::new());
}

fn fold(history: &mut History, end: i64, positive: &BTreeMap<(i64, i64, &str), f64>) {
    let mut bins = BTreeMap::new();
    for (at, delta, duration, plan) in history.increases.drain(..) {
        let paired = delta > 0. && positive.contains_key(&(at, duration, plan.as_str()));
        let key = ((at - (end - DAY)) / HOUR, plan.clone());
        let entry = bins.entry(key).or_insert((at, 0., 0, plan, 0, 0));
        entry.0 = at;
        entry.1 += delta;
        entry.2 += duration;
        entry.4 += 1;
        entry.5 += usize::from(paired);
    }
    // Guard pathological plan churn independently of request volume.
    history.omitted_increases = bins.len().saturating_sub(512);
    history.partial |= history.omitted_increases > 0;
    history.hourly = bins.into_values().skip(history.omitted_increases).collect();
}

pub async fn load(host: &HostClient, id: &str, key: &str, end: i64) -> History {
    range(host, id, key, end - 7 * DAY, end, false).await
}

pub async fn range(
    host: &HostClient,
    id: &str,
    key: &str,
    start: i64,
    end: i64,
    lifetime: bool,
) -> History {
    let id = id.to_owned();
    let key = key.to_owned();
    let host = host.clone();
    collect_range(start, end, lifetime, async move |cursor| {
        host.quota_history(QuotaHistoryQuery {
            account_id: id.clone(),
            window_key: key.clone(),
            start_ms: start,
            end_ms: end,
            cursor,
        })
        .await
        .ok()
    })
    .await
}

use gateway_plugin_sdk::call::data::QuotaHistoryPage;

#[cfg(test)]
async fn collect(
    end: i64,
    read: impl AsyncFnMut(Option<String>) -> Option<QuotaHistoryPage>,
) -> History {
    collect_range(end - 7 * DAY, end, false, read).await
}
async fn collect_range(
    start: i64,
    end: i64,
    lifetime: bool,
    mut read: impl AsyncFnMut(Option<String>) -> Option<QuotaHistoryPage>,
) -> History {
    let mut samples = Vec::new();
    let mut cursor = None;
    let mut seen = BTreeSet::new();
    for _ in 0..64 {
        let Some(page) = read(cursor).await else {
            break;
        };
        if page.schema_version != 1 {
            break;
        }
        samples.extend(page.samples);
        cursor = page.next_cursor;
        if cursor.is_none() {
            samples.extend(page.baseline);
            return summarize_since(samples, end, false, start, lifetime);
        }
        if !seen.insert(cursor.clone()) || samples.len() > 20_000 {
            break;
        }
    }
    summarize_since(samples, end, true, start, lifetime)
}

#[cfg(test)]
mod tests {
    use super::*;
    const END: i64 = 10 * DAY;
    fn point(t: i64, r: i64, v: u8) -> Sample {
        Sample {
            observed_at_ms: END + t * 60000,
            reset_at_ms: Some(END + r * 60000),
            used_percent: v.into(),
            plan_type: Some("plus".into()),
        }
    }
    #[test]
    fn pair_totals_ignore_unmatched_increases_in_the_same_hour() {
        let mut w = summarize(
            vec![
                point(-55, 100, 0),
                point(-50, 100, 1),
                point(-45, 100, 2),
                point(-40, 100, 3),
                point(-35, 100, 9),
            ],
            END,
            false,
        );
        let mut s = summarize(
            vec![
                point(-55, 100, 0),
                point(-50, 100, 6),
                point(-45, 100, 12),
                point(-40, 100, 18),
            ],
            END,
            false,
        );
        aggregate(&mut w, &mut s, END);
        assert_eq!(s.pairs, (3, 18., 3.));
    }
    #[test]
    fn finished_windows_count_only_trustworthy_resets() {
        let points = vec![
            point(-180, -100, 80),
            point(-80, -20, 90),
            point(-40, -20, 15),
            point(-10, 200, 50),
        ];
        let h = summarize_since(points.clone(), END, false, END - DAY, true);
        assert_eq!(h.finished, vec![("plus".to_owned(), 80.)]);
        assert!(
            summarize_since(points, END, true, END - DAY, true)
                .finished
                .is_empty()
        );
    }
    #[test]
    fn lifetime_retains_observed_work_before_an_early_reset() {
        let h = summarize_since(
            vec![
                point(-600, 100, 10),
                point(-100, 100, 85),
                point(-90, 500, 5),
                point(-50, 500, 40),
            ],
            END,
            false,
            END - DAY,
            true,
        );
        assert_eq!(h.early, 1);
        assert_eq!(h.spans.iter().map(|s| s.delta).sum::<f64>(), 110.);
    }
    #[test]
    fn early_reset_keeps_chart_consumption_without_inflating_attribution() {
        let mut h = summarize(
            vec![
                point(-150, 100, 10),
                point(-120, 100, 85),
                point(-90, 500, 5),
                point(-50, 500, 40),
            ],
            END,
            false,
        );
        aggregate(&mut h, &mut History::default(), END);
        assert_eq!(h.resets[0].restored, Some(80.));
        assert_eq!(h.spans.iter().map(|s| s.delta).sum::<f64>(), 35.);
        for chart in [&h.daily, &h.recent] {
            assert_eq!(chart.iter().map(|s| s.2).sum::<f64>(), 110.);
        }
        assert_eq!(h.hourly.iter().map(|s| s.1).sum::<f64>(), 110.);
        let shifted = summarize(vec![point(-120, 100, 25), point(-90, 500, 30)], END, false);
        assert_eq!(shifted.resets[0].restored, None);
    }
    #[test]
    fn attribution_discards_rollbacks_and_reset_edges() {
        let h = summarize(
            vec![
                point(-180, -120, 20),
                point(-150, -120, 30),
                point(-140, -120, 25),
                point(-110, 100, 10),
                point(-30, 100, 15),
            ],
            END,
            false,
        );
        assert_eq!(h.spans.len(), 1);
        assert_eq!(h.spans[0].delta, 5.);
    }
    #[test]
    fn unknown_plan_still_has_observed_deltas() {
        let mut points = vec![
            point(-1800, 100, 10),
            point(-1700, 100, 20),
            point(-20, 100, 30),
            point(-10, 100, 32),
        ];
        for item in &mut points {
            item.plan_type = None
        }
        let h = summarize(points, END, false);
        assert_eq!(h.observed_7d, Some(12.));
        assert_eq!(h.increases.len(), 1);
        assert_eq!(h.increases[0].1, 2.);
        assert!(h.latest.is_none());
    }
    #[test]
    fn cycles_and_duplicates() {
        let rows = [
            (-380, -300, 40),
            (-330, -300, 55),
            (-260, -30, 10),
            (-260, -30, 10),
            (-32, -30, 80),
            (-12, 250, 5),
            (-2, 250, 7),
        ];
        let h = summarize(
            rows.into_iter()
                .rev()
                .map(|(t, r, v)| point(t, r, v))
                .collect(),
            END,
            false,
        );
        assert_eq!(h.increases.iter().map(|s| s.1).sum::<f64>(), 87.);
        assert_eq!(h.ends.len(), 2);
        assert_eq!(h.ends[0].2, Some(45.));
        assert_eq!(h.ends[1].2, Some(20.));
    }
    #[test]
    fn high_water_and_partial() {
        let h = summarize(
            vec![point(-15, -1, 60), point(-9, -1, 40), point(-4, -1, 65)],
            END,
            false,
        );
        assert_eq!(h.increases[0].1, 5.);
        assert_eq!(h.ends[0].2, None);
        assert_eq!(
            summarize(vec![point(-6, -1, 60)], END, true).ends[0].2,
            Some(40.)
        );
    }
    #[test]
    fn no_bridging() {
        let mut changed = point(-6, 60, 80);
        changed.plan_type = Some("pro".into());
        let h = summarize(
            vec![
                point(-500, 80, 10),
                point(-100, 80, 20),
                point(-30, 60, 45),
                changed,
            ],
            END,
            false,
        );
        assert!(h.increases.is_empty());
        assert!(h.ends.iter().any(|e| e.4 == "周期提前变化"));
    }

    #[test]
    fn drift_is_bounded_and_does_not_cross_a_reset() {
        let h = summarize(
            vec![point(-600, -10, 10), point(-130, -9, 93), point(-8, -7, 4)],
            END,
            false,
        );
        assert_eq!(h.merged_resets, 1);
        assert_eq!(h.ends.len(), 2);
        assert_eq!(h.ends[0].2, Some(7.));
        assert_eq!(h.ends[1].2, Some(96.));
        assert!(h.increases.is_empty());
        let h = summarize(
            vec![point(-60, -10, 10), point(-50, -9, 11), point(-40, -8, 12)],
            END,
            false,
        );
        assert_eq!(h.ends.len(), 2);
        assert_eq!(h.ends[0].4, "周期提前变化");
    }

    #[test]
    fn independent_limits_keep_latest_and_do_not_clear_bounds() {
        let mut samples: Vec<_> = (1..=65)
            .map(|i| point(-600 - i * 4, -599 - i * 4, 30))
            .collect();
        samples.extend((1..=515).map(|i| point(-i - 1, -1, 65)));
        let h = summarize(samples, END, false);
        assert_eq!((h.omitted_ends, h.omitted_increases), (2, 0));
        assert!(!h.read_incomplete);
        assert_eq!(h.ends.last().unwrap().2, Some(35.));
        assert_eq!(h.increases.last().unwrap().0, END - 120000);
    }

    #[test]
    fn busy_accounts_keep_every_interval_and_only_exact_pairs() {
        let samples: Vec<_> = (0..720)
            .map(|i| point(-720 + i, 100, (i / 10) as u8))
            .collect();
        let mut week = summarize(samples.clone(), END, false);
        let mut short = summarize(samples, END, false);
        short.increases[9].2 -= 1;
        aggregate(&mut week, &mut short, END);
        assert_eq!(week.hourly.len(), 12);
        assert_eq!(week.hourly.iter().map(|r| r.1).sum::<f64>(), 71.);
        assert_eq!(week.hourly.iter().map(|r| r.2).sum::<i64>(), 719 * 60000);
        assert_eq!(week.hourly.iter().map(|r| r.4).sum::<usize>(), 719);
        assert_eq!(short.hourly.iter().map(|r| r.5).sum::<usize>(), 70);
        assert!(!week.partial);
        assert_eq!(
            serde_json::to_value(&week).unwrap()["increases"]
                .as_array()
                .unwrap()
                .len(),
            12
        );
    }

    #[test]
    fn plan_without_reset_and_local_conflicts() {
        let mut last = point(-2, 50, 0);
        last.reset_at_ms = None;
        let h = summarize(
            vec![
                point(-90, -80, 5),
                point(-85, -80, 10),
                point(-85, -80, 15),
                point(-40, -30, 90),
                last,
            ],
            END,
            false,
        );
        assert_eq!(h.ends[0].4, "同刻读数冲突");
        assert_eq!(h.ends[1].2, Some(10.));
        assert_eq!(h.latest.unwrap().observed_at_ms, END - 120000);
    }

    #[tokio::test]
    async fn empty_page_baseline_and_partial_reads() {
        let page = |samples, baseline, next_cursor| QuotaHistoryPage {
            schema_version: 1,
            samples,
            baseline,
            next_cursor,
        };
        let h = collect(END, async |cursor| {
            Some(match cursor.as_deref() {
                None => page(vec![point(-2, 100, 30)], None, Some("a".into())),
                Some("a") => page(vec![], None, Some("b".into())),
                _ => page(vec![point(-5, 100, 10)], Some(point(-10100, -1, 50)), None),
            })
        })
        .await;
        assert!(!h.partial);
        assert_eq!(h.increases[0].1, 20.);
        assert_eq!(h.ends.len(), 1);
        let repeat = collect(END, async |_| Some(page(vec![], None, Some("loop".into())))).await;
        assert!(repeat.partial);
        let interrupted = collect(END, async |cursor| {
            cursor
                .is_none()
                .then(|| page(vec![point(-3, -1, 90)], None, Some("more".into())))
        })
        .await;
        assert!(interrupted.partial);
        assert!(interrupted.read_incomplete);
        assert_eq!(interrupted.ends[0].2, Some(10.));
    }
}

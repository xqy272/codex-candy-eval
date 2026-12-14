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
    gaps: usize,
    rollbacks: usize,
    pub latest: Option<Sample>,
    // End timestamp, observed increase, elapsed milliseconds and historical plan.
    increases: Vec<(i64, f64, i64, String)>,
    // Reset timestamp, distance from last observation, upper bound, plan, early change.
    ends: Vec<(i64, i64, Option<f64>, String, bool)>,
}

#[derive(Default)]
struct Cycle {
    last: i64,
    high: f64,
    invalid: bool,
    early: bool,
    plan: String,
}

fn summarize(mut samples: Vec<Sample>, end: i64, partial: bool) -> History {
    let mut out = History {
        partial,
        ..Default::default()
    };
    samples.sort_by_key(|s| s.observed_at_ms);
    let mut cycles = BTreeMap::<i64, Cycle>::new();
    let mut previous = None;
    let mut index = 0;
    while index < samples.len() {
        let s = &samples[index];
        let t = s.observed_at_ms;
        let mut conflict = false;
        index += 1;
        while index < samples.len() && samples[index].observed_at_ms == t {
            conflict |= &samples[index] != s;
            index += 1;
        }
        let reset = s.reset_at_ms.unwrap_or_default();
        let plan = s.plan_type.as_deref().unwrap_or("").trim().to_lowercase();
        if conflict
            || !(1..end).contains(&t)
            || reset <= t
            || !(0.0..=100.0).contains(&s.used_percent)
            || plan.is_empty()
        {
            out.gaps += 1;
            if conflict {
                out.partial = true;
            }
            if let Some(c) = cycles.get_mut(&reset) {
                c.invalid = true
            }
            previous = None;
            continue;
        }
        out.latest = Some(s.clone());
        if let Some(old) = previous
            && old != reset
        {
            out.gaps += 1;
            if old > t
                && let Some(c) = cycles.get_mut(&old)
            {
                c.early = true
            }
        }
        let c = cycles.entry(reset).or_default();
        if c.last > 0 {
            let duration = t - c.last;
            if previous != Some(reset)
                || duration > 4 * HOUR
                || c.plan != plan
                || c.last < end - 7 * DAY
            {
                c.invalid = true;
                out.gaps += 1;
            } else if s.used_percent < c.high {
                c.invalid = true;
                out.rollbacks += 1;
            } else if t >= end - DAY && c.last >= end - DAY {
                out.increases
                    .push((t, s.used_percent - c.high, duration, plan.clone()));
            } else if t >= end - DAY {
                out.gaps += 1
            }
            if c.plan != plan {
                c.high = 0.0
            }
        }
        c.plan = plan;
        c.high = c.high.max(s.used_percent);
        c.last = t;
        previous = Some(reset);
    }
    for (reset, c) in cycles {
        if (end - 7 * DAY..end).contains(&reset) || c.early {
            let distance = reset - c.last;
            let reliable = !out.partial && !c.invalid && !c.early && distance <= 300_000;
            out.ends.push((
                reset,
                distance,
                reliable.then_some(100. - c.high),
                c.plan,
                c.early,
            ));
        }
    }
    if out.increases.len() > 512 || out.ends.len() > 64 {
        out.partial = true;
        out.increases.truncate(512);
        out.ends.truncate(64);
        for row in &mut out.ends {
            row.2 = None
        }
    }
    out
}

pub async fn load(host: &HostClient, id: &str, key: &str, end: i64) -> History {
    let id = id.to_owned();
    let key = key.to_owned();
    let host = host.clone();
    collect(end, async move |cursor| {
        host.quota_history(QuotaHistoryQuery {
            account_id: id.clone(),
            window_key: key.clone(),
            start_ms: end - 7 * DAY,
            end_ms: end,
            cursor,
        })
        .await
        .ok()
    })
    .await
}

use gateway_plugin_sdk::call::data::QuotaHistoryPage;

async fn collect(
    end: i64,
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
            return summarize(samples, end, false);
        }
        if !seen.insert(cursor.clone()) || samples.len() > 20_000 {
            break;
        }
    }
    summarize(samples, end, true)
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
        assert_eq!(h.ends[0].2, None);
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
            None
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
        assert!(h.ends[0].4);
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
        assert_eq!(interrupted.ends[0].2, None);
    }
}

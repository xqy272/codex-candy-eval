use gateway_plugin_sdk::call::data::{QuotaDetails, QuotaHistorySample, QuotaWindowDetails};
use serde::Serialize;

pub(super) const HOUR_MS: i64 = 3_600_000;
pub(super) const DAY_MS: i64 = 24 * HOUR_MS;
pub(super) const HISTORY_DAYS: i64 = 7;
pub(super) const WEEKLY: &str = "codex:604800s";
pub(super) const SHORT: &str = "codex:18000s";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Window {
    pub(super) used: Option<f64>,
    pub(super) reset_at_ms: Option<i64>,
    pub(super) reached: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Status {
    Ready,
    WeekLimited,
    ShortLimited,
    Limited,
    ResetPending,
    Stale,
    Unknown,
    ReadFailed,
    Disabled,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Quota {
    pub(super) status: Status,
    pub(super) weekly: Option<Window>,
    pub(super) short: Option<Window>,
    pub(super) observed_at_ms: Option<i64>,
}

impl Quota {
    pub(super) fn from_details(enabled: bool, details: Option<QuotaDetails>, now: i64) -> Self {
        let Some(details) = details else {
            return Self {
                status: if enabled {
                    Status::ReadFailed
                } else {
                    Status::Disabled
                },
                weekly: None,
                short: None,
                observed_at_ms: None,
            };
        };
        let window = |key, seconds| {
            let mut found = details.windows.iter().filter(|raw| {
                let raw: &&QuotaWindowDetails = raw;
                raw.key == key && raw.window_seconds == Some(seconds)
            });
            let raw = found.next()?;
            found.next().is_none().then(|| Window {
                used: raw.used_percent.filter(|v| (0. ..=100.).contains(v)),
                reset_at_ms: raw.reset_at_ms.filter(|v| *v > 0),
                reached: raw.limit_reached || raw.used_percent == Some(100.),
            })
        };
        let weekly = window(WEEKLY, 604_800);
        let short = window(SHORT, 18_000);
        let observed_at_ms = details.observed_at_ms.filter(|v| (1..=now).contains(v));
        let status = match (&weekly, observed_at_ms) {
            _ if !enabled => Status::Disabled,
            (Some(week), _) if week.reset_at_ms.is_some_and(|reset| reset <= now) => {
                Status::ResetPending
            }
            (_, None) | (None, _) => Status::Unknown,
            (_, Some(at)) if now - at > DAY_MS => Status::Stale,
            (Some(week), _) if week.reached => Status::WeekLimited,
            (Some(week), _) if week.used.is_none() => Status::Unknown,
            (_, _) if short.as_ref().is_some_and(|window| window.reached) => Status::ShortLimited,
            (_, _) if details.limit_reached => Status::Limited,
            _ => Status::Ready,
        };
        Self {
            status,
            weekly,
            short,
            observed_at_ms,
        }
    }

    pub(super) fn remaining(&self) -> Option<f64> {
        match self.status {
            Status::WeekLimited => Some(0.),
            Status::Ready | Status::Limited | Status::ShortLimited => {
                self.weekly.as_ref()?.used.map(|used| 100. - used)
            }
            _ => None,
        }
    }

    pub(super) fn reset(&self) -> Option<i64> {
        self.weekly.as_ref()?.reset_at_ms
    }
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct History {
    pub(super) plan: Option<String>,
    pub(super) plan_inferred: bool,
    pub(super) used_day: Option<f64>,
    pub(super) per_day: Option<f64>,
    pub(super) busy_day: Option<f64>,
    pub(super) sample_hours: f64,
    pub(super) partial: bool,
}

fn same_reset(a: Option<i64>, b: Option<i64>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a > 0 && a.abs_diff(b) <= 2_000)
}

pub(super) fn summarize_history(
    mut samples: Vec<QuotaHistorySample>,
    quota: &Quota,
    now: i64,
    partial: bool,
) -> History {
    let start = now - HISTORY_DAYS * DAY_MS;
    samples.retain(|sample| {
        (0. ..=100.).contains(&sample.used_percent)
            && sample.observed_at_ms > 0
            && sample.observed_at_ms <= now
            && sample
                .reset_at_ms
                .is_some_and(|reset| sample.observed_at_ms < reset)
    });
    samples.sort_by_key(|sample| sample.observed_at_ms);
    samples.dedup_by_key(|sample| sample.observed_at_ms);
    let matches_current = samples
        .last()
        .is_some_and(|sample| same_reset(sample.reset_at_ms, quota.reset()));
    let plan = samples.last().and_then(|sample| {
        (matches_current || sample.observed_at_ms >= now - 2 * DAY_MS)
            .then_some(sample.plan_type.as_ref())
            .flatten()
            .filter(|plan| {
                !plan.is_empty()
                    && plan.len() <= 48
                    && !plan.eq_ignore_ascii_case("unknown")
                    && plan
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            })
            .map(|plan| plan.to_ascii_lowercase())
    });
    let plan_inferred = plan.is_some() && !matches_current;
    if !plan_inferred
        && let (Some(plan), Some(observed_at_ms), Some(weekly)) =
            (&plan, quota.observed_at_ms, &quota.weekly)
        && samples
            .last()
            .is_some_and(|sample| sample.observed_at_ms < observed_at_ms)
        && let (Some(reset), Some(used_percent)) = (weekly.reset_at_ms, weekly.used)
        && observed_at_ms < reset
    {
        samples.push(QuotaHistorySample {
            plan_type: Some(plan.clone()),
            observed_at_ms,
            used_percent,
            reset_at_ms: Some(reset),
        });
    }

    let mut daily = [0.; HISTORY_DAYS as usize];
    let mut total = 0.;
    let mut covered_ms = 0;
    let mut first = None;
    let mut observed_day = false;
    let mut high_water = 0_f64;
    for pair in samples.windows(2) {
        let [a, b] = [&pair[0], &pair[1]];
        if a.observed_at_ms < start
            || !same_reset(a.reset_at_ms, b.reset_at_ms)
            || a.plan_type != b.plan_type
            || b.plan_type.as_ref().map(|v| v.to_ascii_lowercase()) != plan
            || b.used_percent + 1. < a.used_percent
        {
            high_water = b.used_percent;
            continue;
        }
        let increase = (b.used_percent - high_water.max(a.used_percent)).max(0.);
        high_water = high_water.max(b.used_percent);
        total += increase;
        first.get_or_insert(a.observed_at_ms);
        covered_ms += b.observed_at_ms - a.observed_at_ms;
        let day = ((now - b.observed_at_ms) / DAY_MS) as usize;
        if let Some(bucket) = daily.get_mut(day)
            && (day != 0 || a.observed_at_ms >= now - DAY_MS)
        {
            *bucket += increase;
            observed_day |= day == 0;
        }
    }
    let per_day = first
        .filter(|_| covered_ms >= HOUR_MS)
        .map(|at| total / (((now - at) as f64 / DAY_MS as f64).max(1.)));
    History {
        plan,
        plan_inferred,
        used_day: observed_day.then_some(daily[0]),
        per_day,
        busy_day: per_day.map(|pace| daily.into_iter().fold(pace, f64::max)),
        sample_hours: covered_ms as f64 / HOUR_MS as f64,
        partial,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 100 * DAY_MS;

    fn window(key: &str, seconds: u64, used: f64, reset_at_ms: i64) -> QuotaWindowDetails {
        QuotaWindowDetails {
            key: key.into(),
            group: "codex".into(),
            label: key.into(),
            limit_id: None,
            limit_name: None,
            role: None,
            window_seconds: Some(seconds),
            used_percent: Some(used),
            reset_at_ms: Some(reset_at_ms),
            limit_reached: used == 100.,
        }
    }

    fn details(windows: Vec<QuotaWindowDetails>) -> QuotaDetails {
        QuotaDetails {
            schema_version: 1,
            account_id: "a".into(),
            observed_at_ms: Some(NOW),
            limit_reached: false,
            windows,
            credits: None,
        }
    }

    #[test]
    fn expired_week_and_separate_short_window() {
        let short = window(SHORT, 18_000, 100., NOW + HOUR_MS);
        let expired = window(WEEKLY, 604_800, 90., NOW);
        let active = window(WEEKLY, 604_800, 65., NOW + DAY_MS);
        let quota = Quota::from_details(true, Some(details(vec![expired, short.clone()])), NOW);
        assert_eq!(quota.status, Status::ResetPending);
        assert_eq!(quota.remaining(), None);
        let quota = Quota::from_details(true, Some(details(vec![active, short])), NOW);
        assert_eq!(quota.status, Status::ShortLimited);
        assert_eq!(quota.remaining(), Some(35.));
    }

    #[test]
    fn model_specific_and_stale_facts_do_not_supply_capacity() {
        let special = window("spark:604800s", 604_800, 0., NOW + DAY_MS);
        let quota = Quota::from_details(true, Some(details(vec![special])), NOW);
        assert_eq!(quota.status, Status::Unknown);
        let mut old = details(vec![window(WEEKLY, 604_800, 20., NOW + DAY_MS)]);
        old.observed_at_ms = Some(NOW - DAY_MS - 1);
        let quota = Quota::from_details(true, Some(old), NOW);
        assert_eq!(quota.status, Status::Stale);
        assert_eq!(quota.remaining(), None);
    }

    #[test]
    fn consumption_uses_observed_increases_within_each_cycle() {
        let reset = NOW + 6 * DAY_MS;
        let quota = Quota::from_details(
            true,
            Some(details(vec![window(WEEKLY, 604_800, 14., reset)])),
            NOW,
        );
        let sample = |hours, used_percent, reset_at_ms| QuotaHistorySample {
            plan_type: Some("plus".into()),
            observed_at_ms: NOW - hours * HOUR_MS,
            used_percent,
            reset_at_ms: Some(reset_at_ms),
        };
        let summary = summarize_history(
            vec![
                sample(10, 5., reset),
                sample(33, 80., NOW - DAY_MS),
                sample(6, 10., reset),
                sample(4, 9.5, reset),
            ],
            &quota,
            NOW,
            false,
        );
        assert_eq!(summary.plan.as_deref(), Some("plus"));
        assert_eq!(summary.used_day, Some(9.));
        assert_eq!(summary.per_day, Some(9.));
    }
}

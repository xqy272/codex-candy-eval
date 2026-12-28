//! Time-bounded source rules. Never infer a site's billing from an API key or alias.
use crate::{accounts, archive, history::HOUR, invalid, trends};
use gateway_plugin_sdk::{
    PluginFault,
    call::services::usage::{UsageOutcome, UsageRecordFact},
    client::HostClient,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
const KEY: &str = "sites-v1";

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Rule {
    group: bool,
    id: String,
    site: String,
    paid: bool,
}
#[derive(Serialize, Deserialize)]
struct Revision {
    at: i64,
    rules: Vec<Rule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: Option<u64>,
    rules: Option<Vec<Rule>>,
    hours: Option<i64>,
}

fn resolve<'a>(rules: &'a [Rule], id: &str, groups: &[String]) -> Option<&'a Rule> {
    if id.is_empty() {
        return None;
    }
    if let Some(r) = rules.iter().find(|r| !r.group && r.id == id) {
        return Some(r);
    }
    let mut hits = rules.iter().filter(|r| r.group && groups.contains(&r.id));
    let first = hits.next()?;
    hits.all(|r| r.site == first.site && r.paid == first.paid)
        .then_some(first)
}

#[derive(Default, Serialize)]
struct Stats {
    success: u64,
    failed: u64,
    other: u64,
    tokens: u128,
    metered: u64,
    delivered: u64,
    last: i64,
}
impl Stats {
    fn add(&mut self, r: &UsageRecordFact) {
        let d = &r.data;
        if r.request_counted {
            match d.outcome {
                UsageOutcome::Succeeded => {
                    self.success += 1;
                    self.last = self.last.max(d.completed_at_ms.unwrap_or(d.started_at_ms));
                }
                UsageOutcome::Failed => self.failed += 1,
                UsageOutcome::Running => (),
                _ => self.other += 1,
            }
        }
        if r.usage_counted {
            self.delivered += 1;
            if let (Some(i), Some(o)) = (d.tokens.input_tokens, d.tokens.output_tokens) {
                self.tokens += u128::from(i.0) + u128::from(o.0);
                self.metered += 1;
            }
        }
    }
}
fn rules_at(history: &[Revision], time: i64) -> &[Rule] {
    history
        .iter()
        .rev()
        .find(|v| v.at <= time)
        .map_or(&[], |v| v.rules.as_slice())
}
pub async fn handle(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let now = accounts::now_ms();
    let (version, raw) = archive::get(host, KEY.into()).await?;
    let mut history: Vec<Revision> = if version.is_some() {
        serde_json::from_value(raw["history"].clone()).map_err(|_| invalid())?
    } else {
        vec![]
    };
    if let Some(rules) = req.rules {
        if req.version != version
            || req.hours.is_some()
            || rules.len() > 128
            || rules.iter().enumerate().any(|(i, r)| {
                r.id.is_empty()
                    || r.id.len() > 512
                    || r.site.trim().is_empty()
                    || r.site.len() > 96
                    || r.site.trim() != r.site
                    || rules[..i]
                        .iter()
                        .any(|a| a.group == r.group && a.id == r.id)
            })
        {
            return Err(invalid());
        }
        if history.last().is_some_and(|v| v.at >= now) {
            return Err(invalid());
        }
        let cut = history
            .partition_point(|v| v.at <= now - 168 * HOUR)
            .saturating_sub(1);
        history.drain(..cut);
        if rules != rules_at(&history, now) {
            history.push(Revision { at: now, rules });
        }
        let value = json!({"history":history});
        if serde_json::to_vec(&value).map_err(|_| invalid())?.len() > 250000 {
            return Err(invalid());
        }
        archive::put(host, KEY.into(), version, value).await?;
        return Ok(json!({"saved":true}));
    }
    let hours = req.hours.ok_or_else(invalid)?;
    if !matches!(hours, 1 | 24 | 168) {
        return Err(invalid());
    }
    let mut rows = BTreeMap::<(bool, String), Stats>::new();
    let mut details = BTreeMap::<(bool, String, String, String), Stats>::new();
    let mut trimmed = false;
    for rule in rules_at(&history, now) {
        rows.entry((rule.paid, rule.site.clone())).or_default();
    }
    let partial = trends::scan(host, now - hours * HOUR, now, None, None, |r| {
        if r.request_kind.as_deref() == Some("prewarm") {
            return;
        }
        let id = r.data.account_ref.as_deref().unwrap_or_default();
        let key = resolve(
            rules_at(&history, r.data.started_at_ms),
            id,
            &r.routing_group_refs,
        )
        .map(|v| (v.paid, v.site.clone()))
        .unwrap_or_default();
        rows.entry(key.clone()).or_default().add(&r);
        if !key.1.is_empty() {
            let item = (
                key.0,
                key.1,
                id.chars().take(160).collect(),
                r.data
                    .model
                    .as_deref()
                    .unwrap_or("未知模型")
                    .chars()
                    .take(100)
                    .collect(),
            );
            if details.len() < 300 || details.contains_key(&item) {
                details.entry(item).or_default().add(&r);
            } else {
                trimmed = true;
            }
        }
    })
    .await?;
    let rows = rows
        .into_iter()
        .map(|((paid, site), stats)| json!({"paid":paid,"site":site,"stats":stats}))
        .collect::<Vec<_>>();
    let details=details.into_iter().map(|((paid,site,id,model),stats)|json!({"paid":paid,"site":site,"id":id,"model":model,"stats":stats})).collect::<Vec<_>>();
    Ok(
        json!({"version":version,"rules":rules_at(&history,now),"rows":rows,"details":details,"trimmed":trimmed,"end":now,"partial":partial,"since":history.first().map(|v|v.at)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_account_wins_and_no_retroactive_reclassification() {
        let rule = |group: bool, id: &str, site: &str| Rule {
            group,
            id: id.into(),
            site: site.into(),
            paid: false,
        };
        let groups = vec!["a".into(), "b".into()];
        let h = [
            Revision {
                at: 5,
                rules: vec![
                    rule(true, "a", "one"),
                    rule(true, "b", "two"),
                    rule(false, "x", "fixed"),
                ],
            },
            Revision {
                at: 10,
                rules: vec![],
            },
        ];
        assert!(rules_at(&h, 4).is_empty());
        assert!(resolve(rules_at(&h, 5), "y", &groups).is_none());
        assert_eq!(
            resolve(rules_at(&h, 6), "x", &groups).unwrap().site,
            "fixed"
        );
        assert_eq!(
            resolve(rules_at(&h, 9), "y", &groups[..1]).unwrap().site,
            "one"
        );
        assert!(rules_at(&h, 10).is_empty());
    }
}

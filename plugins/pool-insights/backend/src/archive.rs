//! Instance-wide purchase register. Only IDs previously observed by this instance
//! or explicit manual entries can be reopened after the host drops an account.
use crate::{
    accounts,
    history::DAY,
    invalid,
    lifespan::{self, Purchase},
    pricing,
};
use gateway_plugin_sdk::{
    PluginFault,
    call::host::{self, StateGetRequest, StateGetResult, StatePutRequest},
    client::{HostClient, SessionError},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) async fn get(
    host: &HostClient,
    key: String,
) -> Result<(Option<u64>, Value), PluginFault> {
    let result = host
        .call(
            host::STATE_GET,
            json!(StateGetRequest {
                namespace: "purchases".into(),
                key
            }),
            vec![],
        )
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let record: StateGetResult = serde_json::from_value(result.result).map_err(|_| invalid())?;
    Ok(record
        .record
        .map(|r| (Some(r.version), r.value))
        .unwrap_or_default())
}
pub(super) async fn put(
    host: &HostClient,
    key: String,
    expected_version: Option<u64>,
    value: Value,
) -> Result<(), PluginFault> {
    host.call(
        host::STATE_PUT,
        json!(StatePutRequest {
            namespace: "purchases".into(),
            key,
            expected_version,
            value
        }),
        vec![],
    )
    .await
    .map_err(SessionError::into_plugin_fault)?;
    Ok(())
}
pub(super) async fn index(
    host: &HostClient,
) -> Result<(Option<u64>, BTreeSet<String>), PluginFault> {
    let (version, v) = get(host, "members".into()).await?;
    Ok((
        version,
        if version.is_some() {
            serde_json::from_value(v["ids"].clone()).map_err(|_| invalid())?
        } else {
            BTreeSet::new()
        },
    ))
}
pub async fn remember(host: &HostClient, more: BTreeSet<String>) -> Result<(), PluginFault> {
    let (version, mut ids) = index(host).await?;
    if !more.is_subset(&ids) {
        ids.extend(more);
        put(host, "members".into(), version, json!({"ids":ids})).await?;
    }
    Ok(())
}
// Keep the last paid display identity apart from purchase amounts. Never
// store an email verbatim or let a partial page remove an older identity.
fn display_hint(name: &str) -> String {
    let name = name.trim();
    if let Some((local, domain)) = name.split_once('@') {
        let front: String = local
            .chars()
            .take(3.min(local.chars().count().saturating_sub(1)))
            .collect();
        let back = if local.chars().count() > 6 {
            local
                .chars()
                .rev()
                .take(2)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        } else {
            String::new()
        };
        format!(
            "{front}…{back}@{}",
            domain
                .chars()
                .take(64)
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
                .collect::<String>()
        )
    } else {
        name.chars().filter(|c| !c.is_control()).take(80).collect()
    }
}
type Directory = BTreeMap<String, Value>;
pub(super) async fn directory(host: &HostClient) -> Result<(Option<u64>, Directory), PluginFault> {
    let (version, record) = get(host, "labels".into()).await?;
    let labels = if version.is_some() {
        serde_json::from_value(record["items"].clone()).map_err(|_| invalid())?
    } else {
        Directory::new()
    };
    Ok((version, labels))
}
fn observe(labels: &mut Directory, rows: &[Value], now: i64) -> bool {
    let mut changed = false;
    for row in rows {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        if !pricing::paid(&row["profile"]) {
            if pricing::free(&row["profile"])
                && let Some(old) = labels.get_mut(id)
                && old["freeSince"].is_null()
                && old["seen"].as_i64().is_some_and(|t| t < now)
            {
                old["freeSince"] = json!(now);
                changed = true;
            }
            continue;
        }
        let name = row["name"]
            .as_str()
            .filter(|s| *s != id)
            .map(display_hint)
            .unwrap_or_default();
        let plan = row["profile"]["plan"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(48)
            .collect::<String>();
        let old = labels.entry(id.to_owned()).or_default();
        if old["seen"].as_i64().is_some_and(|t| t > now) {
            continue;
        }
        let label = if name.is_empty() {
            old["label"].as_str().unwrap_or_default()
        } else {
            &name
        };
        if old["freeSince"].is_number()
            || old["label"] != label
            || old["plan"] != plan
            || old["seen"].as_i64().is_none_or(|t| now - t >= DAY)
        {
            *old = json!({"label":label,"plan":plan,"seen":now});
            changed = true;
        }
    }
    changed
}
pub async fn capture(host: &HostClient, rows: &[Value]) -> Result<(), PluginFault> {
    let (version, mut labels) = directory(host).await?;
    if observe(&mut labels, rows, accounts::now_ms()) {
        put(host, "labels".into(), version, json!({"items":labels})).await?;
    }
    Ok(())
}
pub async fn ids(host: &HostClient) -> Result<BTreeSet<String>, PluginFault> {
    let mut result = index(host).await?.1;
    result.extend(pricing::read(host).await?.1.historical_ids());
    Ok(result)
}
pub async fn known(host: &HostClient, id: &str) -> Result<bool, PluginFault> {
    Ok(ids(host).await?.contains(id) || directory(host).await?.1.contains_key(id))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    id: String,
    version: Option<u64>,
    alias: String,
    note: String,
}
pub async fn save_note(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Note = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let alias = req.alias.trim();
    let note = req.note.trim();
    if req.id.is_empty()
        || req.id.len() > 160
        || alias.chars().count() > 80
        || note.chars().count() > 200
        || alias.chars().chain(note.chars()).any(char::is_control)
        || !known(host, &req.id).await?
    {
        return Err(invalid());
    }
    let key = format!("n-{}", req.id);
    let put = StatePutRequest {
        namespace: "purchases".into(),
        key,
        expected_version: req.version,
        value: json!({"alias":alias,"note":note}),
    };
    let reply = host
        .call(host::STATE_PUT, json!(put), vec![])
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: host::StatePutResult =
        serde_json::from_value(reply.result).map_err(|_| invalid())?;
    Ok(json!({"alias":alias,"note":note,"noteVersion":result.version}))
}
pub fn manual(id: &str) -> bool {
    id.strip_prefix("manual-")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}
type Links = BTreeMap<String, (Option<i64>, i64, Option<String>)>;
fn valid_links(links: &Links) -> bool {
    let mut replaced = BTreeSet::new();
    for (id, (_, start, previous)) in links {
        if let Some(prev) = previous {
            if !replaced.insert(prev)
                || !links
                    .get(prev)
                    .is_some_and(|(last, _, _)| last.is_some_and(|day| day <= *start))
            {
                return false;
            }
            let mut current = Some(prev);
            for _ in 0..links.len() {
                let Some(v) = current else {
                    break;
                };
                if v == id {
                    return false;
                }
                current = links.get(v).and_then(|t| t.2.as_ref());
            }
        }
    }
    true
}
pub async fn check_link(
    host: &HostClient,
    id: &str,
    p: &Purchase,
    closing: Option<(&str, i64)>,
) -> Result<(), PluginFault> {
    let known = index(host).await?.1;
    // An unregistered, open ID cannot be a parent. A closure-only parent
    // still needs validation when it is converted to a dated purchase.
    if p.replaces.is_none()
        && (!known.contains(id)
            || match lifespan::stored(host, id).await? {
                (_, Some(old), _) => old.last == p.last && old.replaces.is_none(),
                (_, None, closing) => closing.is_none(),
            })
    {
        return Ok(());
    }
    let mut links = Links::new();
    for other in known {
        if other == id {
            continue;
        }
        let (_, registration, closure) = lifespan::stored(host, &other).await?;
        if let Some(q) = registration {
            links.insert(other, (q.last, q.start, q.replaces));
        } else if let Some(c) = closure {
            links.insert(other, (Some(c.last), c.last, None));
        }
    }
    if let Some((prev, last)) = closing {
        links.entry(prev.into()).or_insert((None, last, None)).0 = Some(last);
    }
    links.insert(id.into(), (p.last, p.start, p.replaces.clone()));
    if !valid_links(&links) {
        return Err(invalid());
    }
    Ok(())
}
// Store only totals and window evidence, never request bodies, names, keys or credentials.
pub async fn snapshot(host: &HostClient, id: &str, row: &Value) -> Result<(), PluginFault> {
    let key = format!("d-{id}");
    let (version, old) = get(host, key.clone()).await?;
    let mut v = row.clone();
    let map = v.as_object_mut().ok_or_else(invalid)?;
    map.remove("purchase");
    map.remove("closure");
    for transient in [
        "schedule",
        "periods",
        "daily",
        "loss",
        "asOf",
        "scanStart",
        "cacheError",
    ] {
        map.remove(transient);
    }
    // A fast usage read must never erase separately measured quota evidence.
    let same = old["start"] == v["start"] && old["end"].as_i64() <= v["end"].as_i64();
    if same && (v["quotaDeferred"] == true || v["quotaPartial"] == true) && old["cycles"].is_array()
    {
        for k in [
            "cycles",
            "finished",
            "gaps",
            "early",
            "rollbacks",
            "resets",
            "quotaAsOf",
        ] {
            v[k] = old[k].clone();
        }
        v["quotaPartial"] = json!(true);
    } else if v["quotaDeferred"] != true && v["quotaPartial"] != true {
        v["quotaAsOf"] = v["end"].clone();
    }
    if v["quotaDeferred"] == true {
        v["quotaPartial"] = json!(true);
        if same && old["end"] == v["end"] && old["quotaPartial"] == false {
            v["quotaPartial"] = json!(false);
            v["quotaDeferred"] = json!(false);
        }
    }
    if old["start"] == v["start"]
        && old["end"].as_i64() <= v["end"].as_i64()
        && (["success", "usage", "active"]
            .iter()
            .any(|k| old[*k].as_i64() > v[*k].as_i64())
            || points(&old) > points(&v) + 0.000001)
    {
        return Ok(());
    }
    if old["version"].as_u64() > v["version"].as_u64()
        || (old["version"] == v["version"] && old["end"].as_i64() > v["end"].as_i64())
    {
        return Ok(());
    }
    if old != v {
        put(host, key, version, v).await?;
    }
    Ok(())
}
fn points(r: &Value) -> f64 {
    r["cycles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["points"].as_f64())
        .sum()
}
pub(super) fn costs(row: &mut Value, p: &Purchase, now: i64) -> Result<(), PluginFault> {
    let a = p.allocation(now)?;
    row["schedule"] = json!(a);
    row["loss"] = json!(a.loss);
    // Rolling 24-hour buckets, with the very same cutoff as the totals.
    row["daily"] = json!(
        (1..=30)
            .rev()
            .map(|i| {
                let start = now - i * DAY;
                let regular = a.amount(start, start + DAY, false);
                [regular, a.amount(start, start + DAY, true) - regular]
            })
            .collect::<Vec<_>>()
    );
    row["asOf"] = json!(now);
    row["periods"] = json!([
        a.amount(now - DAY, now, true),
        a.amount(now - 7 * DAY, now, true),
        a.amount(now - 30 * DAY, now, true)
    ]);
    Ok(())
}
pub(super) fn project(row: &mut Value, now: i64) {
    if row["purchase"].is_null()
        && let (Some(first), Some(offset), Some(price), Some(days)) = (
            row["first"].as_i64(),
            row["offset"].as_i64(),
            row["defaults"][0].as_f64(),
            row["defaults"][1].as_u64(),
        )
        && price > 0.
        && row["truncated"] != true
        && let Ok(days) = u16::try_from(days)
        && let Some(a) = lifespan::estimate(
            first,
            offset,
            row["closure"]["last"].as_i64(),
            price,
            days,
            now,
        )
    {
        row["schedule"] = json!(a);
    }
}
pub(super) fn paid_until(label: &Value, row: &Value, now: i64) -> Option<i64> {
    let stop = label["freeSince"].as_i64().unwrap_or(now);
    let paid_end = row["end"].as_i64().filter(|_| row["recovered"] != true);
    paid_end
        .into_iter()
        .chain(label["seen"].as_i64())
        .max()
        .map(|at| at.min(stop))
}
fn decorate(row: &mut Value, id: &str, labels: &Directory, ledger: &pricing::Ledger) {
    if let Some(map) = row.as_object_mut() {
        map.remove("usageHours");
    }
    row["identity"] = json!(labels.get(id));
    if let Some(rate) = ledger.former_price(id) {
        row["defaults"] = json!([rate["price"], rate["days"]]);
        row["formerPrice"] = rate;
    }
    let now = accounts::now_ms();
    project(row, now);
    if row["identity"]["freeSince"].is_number()
        && let Some(stop) = paid_until(&row["identity"], row, now)
        && let Some(end) = row["schedule"]["end"].as_i64()
    {
        row["schedule"]["end"] = json!(end.min(stop));
        if row["lastUsage"].as_i64().is_some_and(|t| t >= stop) {
            row["partial"] = json!(true);
        }
    }
}
pub async fn entry(
    host: &HostClient,
    id: &str,
    offset: i64,
    now: i64,
) -> Result<Value, PluginFault> {
    let mut row = record(host, id, offset, now).await?;
    let mut ledger = pricing::read(host).await?.1;
    ledger.load_prices(host).await?;
    decorate(&mut row, id, &directory(host).await?.1, &ledger);
    Ok(row)
}
async fn record(host: &HostClient, id: &str, offset: i64, now: i64) -> Result<Value, PluginFault> {
    let (version, p, closure) = lifespan::stored(host, id).await?;
    let offset = p
        .as_ref()
        .map(|p| p.offset)
        .or_else(|| closure.as_ref().map(|c| c.offset))
        .unwrap_or(offset);
    let today = lifespan::day(now, offset);
    let mut row = get(host, format!("d-{id}")).await?.1;
    if row.is_null() {
        row = json!({"cycles":[],"active":0,"success":0,"first":null,"last":null,"usage":0,"requests":0,"known":0,"tokens":0,"early":0,"rollbacks":0,"partial":true,"quotaPartial":true});
    }
    if let Some(p) = &p {
        costs(&mut row, p, now)?;
        let a = p.allocation(now)?;
        // Narrowing an auto-observed interval to the first successful day
        // need not discard a snapshot entirely contained in the new period.
        let aligned = row["start"] == a.start
            || (row["first"].as_i64().is_some_and(|t| t >= a.start)
                && row["start"].as_i64().is_some_and(|t| t < a.start)
                && row["firstRecord"].as_i64().is_some_and(|t| t >= a.start));
        if row["start"] != a.start {
            row["quotaPartial"] = json!(true);
        }
        if !aligned
            || row["end"]
                .as_i64()
                .is_some_and(|end| end > a.end || end < now.min(a.end) - DAY)
        {
            row["partial"] = json!(true);
            row["quotaPartial"] = json!(true);
        }
    }
    if p.is_none()
        && closure.is_none()
        && let Some(saved_offset) = row["offset"].as_i64()
    {
        row["today"] = json!(lifespan::day(now, saved_offset));
    } else {
        row["offset"] = json!(offset);
        row["today"] = json!(today);
    }
    let (note_version, note) = get(host, format!("n-{id}")).await?;
    row["alias"] = note["alias"].clone();
    row["note"] = note["note"].clone();
    row["noteVersion"] = json!(note_version);
    row["id"] = json!(id);
    row["archived"] = json!(true);
    row["version"] = json!(version);

    if let Some(c) = closure {
        if row["end"]
            .as_i64()
            .is_some_and(|t| t < now.min((c.last + 1) * DAY - c.offset * 60_000) - DAY)
        {
            row["partial"] = json!(true);
        }
        if row["last"]
            .as_i64()
            .is_some_and(|t| lifespan::day(t, c.offset) > c.last)
        {
            row["partial"] = json!(true);
            row["quotaPartial"] = json!(true);
        }
        row["closure"] = json!(c);
    }
    row["purchase"] = json!(p);
    Ok(row)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    offset: i64,
    #[serde(default)]
    exclude: BTreeSet<String>,
}
pub async fn list(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    if !(-720..=840).contains(&req.offset) {
        return Err(invalid());
    }
    let now = accounts::now_ms();
    let mut ledger = pricing::read(host).await?.1;
    ledger.load_prices(host).await?;
    let labels = directory(host).await?.1;
    let mut known = index(host).await?.1;
    known.extend(ledger.historical_ids());
    // Earlier versions allowed purchases without saving a price book. Recover those
    // registrations from the host's current stable IDs, never from caller-supplied IDs.
    let mut candidates = known.clone();
    candidates.extend(labels.keys().cloned());
    for account in accounts::account_facts(host, Some("openai".into())).await? {
        candidates.insert(account.account_id);
    }
    // Old registrations may predate the first rate book. Only trust live
    // host profiles for newly indexed IDs, never the request alone.
    let unseen = candidates
        .intersection(&req.exclude)
        .filter(|id| !known.contains(*id))
        .cloned()
        .collect::<Vec<_>>();
    for chunk in unseen.chunks(8) {
        let profiles = crate::economics::profiles(host, chunk).await?;
        for (id, profile) in profiles {
            if pricing::paid(&profile) && lifespan::registration(host, &id).await?.1.is_some() {
                known.insert(id);
            }
        }
    }
    candidates.retain(|id| !req.exclude.contains(id));
    let mut rows = Vec::new();
    for chunk in candidates.into_iter().collect::<Vec<_>>().chunks(8) {
        let mut jobs = tokio::task::JoinSet::new();
        for id in chunk {
            let id = id.clone();
            let host = host.clone();
            jobs.spawn(async move { record(&host, &id, req.offset, now).await });
        }
        while let Some(result) = jobs.join_next().await {
            let mut v = result.map_err(|_| invalid())??;
            let id = v["id"].as_str().ok_or_else(invalid)?.to_owned();
            if v["purchase"].is_object()
                || (known.contains(&id) || labels.contains_key(&id)) && !manual(&id)
            {
                if v["purchase"].is_object() {
                    known.insert(id.clone());
                }
                decorate(&mut v, &id, &labels, &ledger);
                rows.push(v);
            }
        }
    }
    remember(host, known).await?;
    rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(json!({"rows":rows}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paid_identity_survives_removal_and_rejects_stale_snapshots() {
        let mut directory = Directory::new();
        let mut row = json!({"id":"acct","name":"example123@example.com","profile":{"auth":"oauth","plan":"plus"}});
        assert!(observe(&mut directory, &[row.clone()], DAY));
        assert_eq!(directory["acct"]["label"], "exa…23@example.com");
        assert!(!observe(&mut directory, &[row.clone()], DAY + 10));
        assert!(!observe(&mut directory, &[], DAY + 20));
        row["name"] = json!("older");
        assert!(!observe(&mut directory, &[row.clone()], DAY - 10));
        row["profile"]["plan"] = json!("free");
        assert!(observe(&mut directory, &[row.clone()], 3 * DAY));
        assert!(!observe(&mut directory, &[row], 4 * DAY));
        assert_eq!(directory["acct"]["freeSince"], 3 * DAY);
        assert_eq!(directory["acct"]["plan"], "plus");
        assert_eq!(directory["acct"]["seen"], DAY);
    }
    #[test]
    fn replacements_are_linear_and_cannot_reopen_the_original() {
        let mut l = Links::from([
            ("a".into(), (Some(5), 1, None)),
            ("b".into(), (None, 5, Some("a".into()))),
        ]);
        assert!(valid_links(&l));
        l.get_mut("a").unwrap().0 = None;
        assert!(!valid_links(&l));
        l.insert("a".into(), (Some(5), 5, Some("b".into())));
        l.get_mut("b").unwrap().0 = Some(5);
        assert!(!valid_links(&l));
        l.insert("a".into(), (Some(5), 1, None));
        l.insert("c".into(), (None, 6, Some("a".into())));
        assert!(!valid_links(&l));
    }
}

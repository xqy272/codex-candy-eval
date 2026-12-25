//! Manual confirmations only. The routing cache and website sessions are independent.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    account_id: String,
    action: Action,
    day: u64,
    version: Option<u64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Track,
    Remove,
    Confirm,
    Undo,
}

// A tracked account has either no confirmation or its most recent Beijing day.
type Entries = HashMap<String, Option<u64>>;
fn clock(seconds: u64) -> (u64, u64) {
    let local = seconds + 8 * 3600;
    (local / 86400, 86400 - local % 86400)
}
fn apply(
    entries: &mut Entries,
    change: Change,
    day: u64,
    version: Option<u64>,
    allowed: &HashSet<String>,
) -> Result<(), PluginFault> {
    if !allowed.contains(&change.account_id) {
        return Err(bad("请先保存该公益账号。"));
    }
    if change.day != day || change.version != version {
        return Err(conflict());
    }
    match (entries.entry(change.account_id), change.action) {
        (Entry::Vacant(e), Action::Track) => {
            e.insert(None);
        }
        (Entry::Occupied(e), Action::Remove) => {
            e.remove();
        }
        (Entry::Occupied(mut e), Action::Confirm) if *e.get() != Some(day) => {
            e.insert(Some(day));
        }
        (Entry::Occupied(mut e), Action::Undo) if *e.get() == Some(day) => {
            e.insert(None);
        }
        _ => return Err(conflict()),
    }
    Ok(())
}

pub(super) async fn handle(
    client: &HostClient,
    payload: &[u8],
    allowed: &HashSet<String>,
) -> Result<Value, PluginFault> {
    let input: Value = serde_json::from_slice(payload).map_err(|_| bad("签到请求无效。"))?;
    let query = StateGetRequest {
        namespace: "checkins".into(),
        key: "xingchi".into(),
    };
    let reply = client
        .call(host::STATE_GET, json!(query), vec![])
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| denied())?;
    let (mut entries, mut version) = match result.record {
        None => (Entries::new(), None),
        Some(r) => (
            serde_json::from_value(r.value).map_err(|_| denied())?,
            Some(r.version),
        ),
    };
    entries.retain(|id, _| allowed.contains(id));
    let (day, remaining) = clock(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| denied())?
            .as_secs(),
    );
    if input != json!({}) {
        let change = serde_json::from_value(input).map_err(|_| bad("签到操作无效。"))?;
        apply(&mut entries, change, day, version, allowed)?;
        let update = StatePutRequest {
            namespace: query.namespace,
            key: query.key,
            value: json!(entries),
            expected_version: version,
        };
        let reply = client
            .call(host::STATE_PUT, json!(update), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let saved: StatePutResult = serde_json::from_value(reply.result).map_err(|_| denied())?;
        version = Some(saved.version);
    }
    let tracked: Vec<_> = entries
        .iter()
        .map(|(id, last)| json!({"id":id,"confirmed":*last==Some(day)}))
        .collect();
    Ok(json!({"day":day,"remaining":remaining,"version":version,"tracked":tracked}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midnight_is_beijing_time() {
        assert_eq!(clock(57599), (0, 1));
        assert_eq!(clock(57600), (1, 86400));
    }
    #[test]
    fn only_current_opted_in_accounts_can_confirm() {
        let allowed = HashSet::from(["b".to_owned()]);
        let mut entries = Entries::new();
        let change = |id: &str, action| Change {
            account_id: id.into(),
            action,
            day: 7,
            version: Some(2),
        };
        let mut run = |id: &str, action, day, v| {
            apply(&mut entries, change(id, action), day, Some(v), &allowed)
        };
        assert!(run("a", Action::Track, 7, 2).is_err());
        assert!(run("b", Action::Confirm, 7, 2).is_err());
        run("b", Action::Track, 7, 2).unwrap();
        assert!(run("b", Action::Confirm, 8, 2).is_err());
        assert!(run("b", Action::Confirm, 7, 3).is_err());
        run("b", Action::Confirm, 7, 2).unwrap();
        assert!(run("b", Action::Track, 7, 2).is_err());
        run("b", Action::Undo, 7, 2).unwrap();
        run("b", Action::Remove, 7, 2).unwrap();
        assert!(entries.is_empty());
    }
}

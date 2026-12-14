//! Opt-in rotation reconciles the plugin's own CPR group by stable resource key.
use super::{PoolAccount, PoolState, account_facts, now_ms, observations, quota::Status};
use crate::history::{callback, invalid};
use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::{
        data::AccountFacts,
        host::{StateGetRequest, StateGetResult, StatePutRequest, StatePutResult},
        resources::{GroupEnsureRequest, GroupMembersChange, ManagedResource},
    },
    client::HostClient,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc, time::Duration};

const RESOURCE: &str = "weekly-rotation";
const NAME: &str = "Candy 账号池轮转";
const CHECK_MS: i64 = 60_000;
const SOURCE_LIMIT: usize = 100;
const HOST_CHANGE_LIMIT: usize = 200;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Strategy {
    ResetFirst,
    MostRemaining,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    enabled: bool,
    source_account_ids: Option<BTreeSet<String>>,
    strategy: Strategy,
    active_count: u16,
    minimum_remaining: u8,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    revision: u64,
    settings: Option<Settings>,
    group: Option<ManagedResource>,
    members: Vec<String>,
    checked_at_ms: Option<i64>,
    changed_at_ms: Option<i64>,
    outcome: Option<Outcome>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Outcome {
    Applied,
    Waiting,
    GroupDisabled,
    Failed,
}

#[derive(Serialize)]
pub(super) struct View {
    record: Record,
    #[serde(skip)]
    version: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SaveRequest {
    expected_revision: u64,
    settings: Settings,
}

pub(super) async fn load(host: &HostClient) -> Result<View, PluginFault> {
    let (result, _): (StateGetResult, _) = callback(
        host,
        "host.state.get",
        StateGetRequest {
            namespace: "pool".into(),
            key: "rotation".into(),
        },
        vec![],
    )
    .await?;
    match result.record {
        Some(record) => Ok(View {
            record: serde_json::from_value(record.value).map_err(|_| invalid())?,
            version: Some(record.version),
        }),
        None => Ok(View {
            record: Record::default(),
            version: None,
        }),
    }
}

pub(crate) async fn configured(host: &HostClient) -> Result<bool, PluginFault> {
    Ok(load(host).await?.record.settings.is_some())
}

async fn write(host: &HostClient, view: View) -> Result<View, PluginFault> {
    let (saved, _): (StatePutResult, _) = callback(
        host,
        "host.state.put",
        StatePutRequest {
            namespace: "pool".into(),
            key: "rotation".into(),
            value: serde_json::to_value(&view.record).map_err(|_| invalid())?,
            expected_version: view.version,
        },
        vec![],
    )
    .await?;
    Ok(View {
        record: view.record,
        version: Some(saved.version),
    })
}

pub(crate) async fn save(
    state: &Arc<PoolState>,
    host: &HostClient,
    request: SaveRequest,
) -> Result<Value, PluginFault> {
    let _lock = state.rotation.lock().await;
    let mut view = load(host).await?;
    if view.record.revision != request.expected_revision {
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "轮转设置已在其他页面更新，请重新读取",
        ));
    }
    let settings = request.settings;
    if !(1..=100).contains(&settings.active_count)
        || settings.minimum_remaining >= 100
        || settings.source_account_ids.as_ref().is_some_and(|ids| {
            ids.is_empty()
                || ids.len() > SOURCE_LIMIT
                || ids
                    .iter()
                    .any(|id| id.is_empty() || id.len() > 128 || id.chars().any(char::is_control))
        })
    {
        return Err(PluginFault::new(
            ErrorCode::InvalidInput,
            "轮转来源、主力名额或最低周余量无效",
        ));
    }
    if settings.enabled
        && let Some(selected) = &settings.source_account_ids
    {
        let accounts = account_facts(host, Some("openai".into())).await?;
        let count = accounts
            .iter()
            .filter(|account| selected.contains(&account.account_id))
            .count();
        if count != selected.len() {
            return Err(PluginFault::new(
                ErrorCode::Conflict,
                "有来源账号已删除，请重新选择",
            ));
        }
    }
    let enabled = settings.enabled;
    view.record.revision = view.record.revision.checked_add(1).ok_or_else(invalid)?;
    view.record.settings = Some(settings);
    view.record.checked_at_ms = None;
    let view = write(host, view).await?;
    if enabled {
        return Ok(json!(reconcile(state, host, view).await?));
    }
    Ok(json!(view))
}

pub(crate) async fn run(state: &Arc<PoolState>, host: &HostClient) -> Result<Value, PluginFault> {
    let _lock = state.rotation.lock().await;
    let view = load(host).await?;
    Ok(json!(reconcile(state, host, view).await?))
}

pub(crate) async fn maintain(state: &Arc<PoolState>, host: &HostClient) {
    let Ok(_lock) = state.rotation.try_lock() else {
        return;
    };
    let Ok(view) = load(host).await else { return };
    if view
        .record
        .checked_at_ms
        .is_some_and(|at| now_ms() - at < CHECK_MS)
    {
        return;
    }
    let _ = reconcile(state, host, view).await;
}

async fn reconcile(
    state: &Arc<PoolState>,
    host: &HostClient,
    mut view: View,
) -> Result<View, PluginFault> {
    let Some(settings) = view
        .record
        .settings
        .clone()
        .filter(|settings| settings.enabled)
    else {
        return Ok(view);
    };
    let now = now_ms();
    // Leave the maintenance call time for the model-test worker even on large, slow pools.
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        apply(state, host, &settings, &mut view.record),
    )
    .await;
    view.record.checked_at_ms = Some(now);
    view.record.outcome = Some(match result {
        Ok(Ok(outcome)) => outcome,
        _ => Outcome::Failed,
    });
    write(host, view).await
}

async fn apply(
    state: &Arc<PoolState>,
    host: &HostClient,
    settings: &Settings,
    record: &mut Record,
) -> Result<Outcome, PluginFault> {
    let group = host
        .ensure_group(GroupEnsureRequest {
            resource_key: RESOURCE.into(),
            name: NAME.into(),
            color: "#4F68CFFF".into(),
            description: Some("由模型测试插件根据账号池周额度管理成员。".into()),
        })
        .await?;
    record.group = Some(group.clone());
    if !group.enabled {
        return Ok(Outcome::GroupDisabled);
    }
    let accounts = account_facts(host, None).await?;
    let current: BTreeSet<_> = record.members.iter().cloned().collect();
    let eligible: Vec<_> = accounts
        .iter()
        .filter(|account| {
            account.enabled
                && account.provider_id == "openai"
                && settings
                    .source_account_ids
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&account.account_id))
        })
        .collect();
    let rows = observations(
        host,
        state,
        eligible.iter().map(|account| (*account).clone()).collect(),
        false,
    )
    .await?;
    let (desired, ready) = choose_members(settings, &current, &eligible, &rows);
    // Membership is absent from some host account projections. Reassert the complete set.
    // Remove the previously applied members in the same transaction as their replacements.
    let mut remove: Vec<_> = accounts
        .into_iter()
        .map(|account| account.account_id)
        .filter(|id| !desired.contains(id))
        .collect();
    remove.sort_by_key(|id| !current.contains(id));
    if sync_members(host, &desired, &remove).await? {
        record.changed_at_ms = Some(now_ms());
    }
    record.members = desired.into_iter().collect();
    Ok(if ready {
        Outcome::Applied
    } else {
        Outcome::Waiting
    })
}

async fn sync_members(
    host: &HostClient,
    desired: &BTreeSet<String>,
    remove: &[String],
) -> Result<bool, PluginFault> {
    let initial = remove.len().min(HOST_CHANGE_LIMIT - desired.len());
    let result = host
        .change_group_members(GroupMembersChange {
            resource_key: RESOURCE.into(),
            add: desired.iter().cloned().collect(),
            remove: remove[..initial].to_vec(),
        })
        .await?;
    let mut changed = result.added + result.removed > 0;
    for chunk in remove[initial..].chunks(HOST_CHANGE_LIMIT) {
        let result = host
            .change_group_members(GroupMembersChange {
                resource_key: RESOURCE.into(),
                add: vec![],
                remove: chunk.to_vec(),
            })
            .await?;
        changed |= result.removed > 0;
    }
    Ok(changed)
}

fn choose_members(
    settings: &Settings,
    current: &BTreeSet<String>,
    eligible: &[&AccountFacts],
    rows: &[PoolAccount],
) -> (BTreeSet<String>, bool) {
    let enough = |row: &&PoolAccount| {
        row.quota.reset().is_some()
            && row
                .quota
                .remaining()
                .is_some_and(|value| value > f64::from(settings.minimum_remaining))
    };
    let mut ready: Vec<_> = rows
        .iter()
        .filter(|row| row.quota.status == Status::Ready)
        .filter(enough)
        .collect();
    ready.sort_by(|a, b| {
        let remaining = || {
            b.quota
                .remaining()
                .unwrap_or_default()
                .total_cmp(&a.quota.remaining().unwrap_or_default())
        };
        let reset = || a.quota.reset().cmp(&b.quota.reset());
        current
            .contains(&b.id)
            .cmp(&current.contains(&a.id))
            .then_with(|| match settings.strategy {
                Strategy::ResetFirst => reset().then_with(remaining),
                Strategy::MostRemaining => remaining().then_with(reset),
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    let limit = usize::from(settings.active_count);
    let mut selected: BTreeSet<_> = ready.iter().take(limit).map(|row| row.id.clone()).collect();
    let ready_count = selected.len();
    // When no replacement is verified, retain eligible existing members for CPR to admit or cool down.
    if ready_count < limit {
        selected.extend(
            eligible
                .iter()
                .filter(|account| {
                    current.contains(&account.account_id) && !selected.contains(&account.account_id)
                })
                .take(limit - ready_count)
                .map(|account| account.account_id.clone())
                .collect::<Vec<_>>(),
        );
    }
    (selected, ready_count == limit)
}

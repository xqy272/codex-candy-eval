//! Named analysis filters belong to this plugin instance. Never use them as permissions.
use crate::invalid;
use gateway_plugin_sdk::{
    PluginFault,
    call::host::{self, StateGetRequest, StateGetResult, StatePutRequest, StatePutResult},
    client::{HostClient, SessionError},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct View {
    name: String,
    key: String,
    group: String,
    plan: String,
    activity: String,
    ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: Option<u64>,
    items: Option<Vec<View>>,
}

fn valid(items: &[View]) -> bool {
    let mut names = HashSet::new();
    items.len() <= 16
        && items.iter().all(|v| {
            !v.name.trim().is_empty()
                && v.name.chars().count() <= 40
                && names.insert(v.name.trim())
                && [&v.key, &v.group, &v.plan].iter().all(|s| s.len() <= 512)
                && matches!(v.activity.as_str(), "all" | "active" | "idle")
                && v.ids.len() <= 10000
                && v.ids.iter().all(|s| !s.is_empty() && s.len() <= 512)
        })
}

pub async fn handle(client: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    if let Some(items) = req.items {
        if !valid(&items) {
            return Err(invalid());
        }
        let put = StatePutRequest {
            namespace: "views".into(),
            key: "filters".into(),
            expected_version: req.version,
            value: json!({"items":items}),
        };
        let reply = client
            .call(host::STATE_PUT, json!(put), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let result: StatePutResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
        Ok(json!({"version":result.version,"items":items}))
    } else {
        let get = StateGetRequest {
            namespace: "views".into(),
            key: "filters".into(),
        };
        let reply = client
            .call(host::STATE_GET, json!(get), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
        Ok(match result.record {
            Some(record) => json!({"version":record.version,"items":record.value["items"]}),
            None => json!({"version":null,"items":[]}),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_views_and_unique_names() {
        let view = |name: &str| View {
            name: name.into(),
            key: String::new(),
            group: String::new(),
            plan: "*".into(),
            activity: "all".into(),
            ids: vec![],
        };
        assert!(valid(&[view("主力")]));
        assert!(!valid(&[view(" ")]));
        assert!(!valid(&[view("主力"), view(" 主力")]));
        assert!(!valid(
            &(0..17).map(|n| view(&n.to_string())).collect::<Vec<_>>()
        ));
    }
}

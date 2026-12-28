//! 保存退出前的绑定和启用范围，按安全顺序切换宿主调度
use super::*;
use gateway_plugin_sdk::{
    call::middleware::{MiddlewareHeader, http::Version},
    client::{HttpBody, HttpFrame, HttpRequest},
};

#[derive(Serialize, Deserialize)]
pub(super) struct Backup {
    bindings: Vec<Value>,
    enabled: HashSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    version: Option<u64>,
    enable: bool,
}

async fn admin(client: &HostClient, path: &str, body: Option<Value>) -> Result<Value, PluginFault> {
    let mut response = client
        .dispatch_http(HttpRequest {
            settings: Value::Null,
            method: if body.is_some() { "POST" } else { "GET" }.into(),
            uri: format!("/api/admin/{path}"),
            version: Version::Http11,
            timeout_ms: None,
            headers: vec![MiddlewareHeader {
                name: "content-type".into(),
                value: b"application/json".to_vec(),
            }],
            body: HttpBody::from_bytes(
                body.map(|v| v.to_string().into_bytes()).unwrap_or_default(),
            ),
        })
        .await?;
    let mut bytes = Vec::new();
    while let Some(frame) = response.body.read().await? {
        if let HttpFrame::Data(data) = frame {
            if bytes.len() + data.len() > 8 * 1024 * 1024 {
                response.body.close().await?;
                return Err(denied());
            }
            bytes.extend(data);
        }
    }
    if response.status == 409 {
        return Err(conflict());
    }
    if response.status != 200 {
        return Err(bad(match path {
            "plugins/instances" => "无法读取 CPR 实例，请核对运行状态",
            "plugins/instances/update" => "未能切换请求绑定，请刷新核对",
            _ => "未能切换公益账号，请刷新核对",
        }));
    }
    let mut result: Value = serde_json::from_slice(&bytes).map_err(|_| denied())?;
    if path.starts_with("plugins/extensions/") {
        if result["complete"] != true {
            return Err(denied());
        }
        return Ok(result);
    }
    Ok(result["data"].take())
}

async fn instance(call: &TypedCall<ManagementRequest>) -> Result<Value, PluginFault> {
    let mut list = admin(&call.host, "plugins/instances", None).await?;
    let item = list
        .as_array_mut()
        .and_then(|items| {
            items
                .iter_mut()
                .find(|i| i["id"] == call.context.instance_id)
        })
        .ok_or_else(denied)?;
    if item["enabled"] != true
        || item["running"] != true
        || !item["revision"].is_u64()
        || item["runtime"]["actualRevision"] != item["revision"]
        || !item["bindings"].is_array()
    {
        return Err(bad("实例尚未完成切换，请刷新列表核对"));
    }
    Ok(item.take())
}

fn enabled(cfg: &Config, accounts: &[Choice]) -> HashSet<String> {
    accounts
        .iter()
        .filter(|a| a.enabled && cfg.account_ids.contains(&a.id))
        .map(|a| a.id.clone())
        .collect()
}

pub(super) async fn status(
    call: &TypedCall<ManagementRequest>,
    s: &Snapshot,
    accounts: &[Choice],
) -> Result<Value, PluginFault> {
    let Some(saved) = &s.retired else {
        return Ok(Value::Null);
    };
    let current = instance(call).await?;
    Ok(
        json!({"detached":current["bindings"]==json!([]),"stopped":enabled(&s.config,accounts).is_empty(),"restoreCount":accounts.iter().filter(|a|saved.enabled.contains(&a.id)).count()}),
    )
}

async fn set_accounts(
    client: &HostClient,
    ids: &HashSet<String>,
    on: bool,
) -> Result<(), PluginFault> {
    if !ids.is_empty() {
        admin(
            client,
            "accounts/batch-update",
            Some(json!({"accountIds":ids,"enabled":on})),
        )
        .await?;
    }
    Ok(())
}

impl Settings {
    async fn persist(
        &self,
        client: &HostClient,
        s: &Snapshot,
        backup: Option<&Backup>,
    ) -> Result<(), PluginFault> {
        let mut value = json!(&*s.config);
        if let Some(saved) = backup {
            value["retired"] = json!(saved);
        }
        if serde_json::to_vec(&value).map_err(|_| denied())?.len() > 65536 {
            return Err(bad("设置和绑定合计超过 64 KiB，请精简配置后再退出"));
        }
        let q = StatePutRequest {
            namespace: "routing".into(),
            key: "current".into(),
            expected_version: s.version,
            value,
        };
        let mut cache = self.cache.lock().await;
        *cache = None;
        client
            .call(host::STATE_PUT, json!(q), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        Ok(())
    }

    pub(super) async fn switch(
        &self,
        call: &TypedCall<ManagementRequest>,
        s: Snapshot,
        accounts: &[Choice],
    ) -> Result<Value, PluginFault> {
        let op: Switch =
            serde_json::from_slice(&call.payload).map_err(|_| bad("请选择退出或启用"))?;
        if op.version != s.version {
            return Err(conflict());
        }
        let client = &call.host;
        let item = instance(call).await?;
        let bindings = item["bindings"].as_array().ok_or_else(denied)?;
        let cfg = &s.config;
        let active = enabled(cfg, accounts);
        if s.retired.is_none()
            && (cfg.validate().is_err()
                || cfg
                    .account_ids
                    .iter()
                    .any(|id| !accounts.iter().any(|a| &a.id == id)))
        {
            return Err(bad("请核对已保存的公益账号"));
        }
        if let Some(saved) = &s.retired
            && !bindings.is_empty()
            && bindings != &saved.bindings
        {
            return Err(bad("请求绑定已变更，请先核对并恢复原绑定"));
        }
        let target = if op.enable {
            let saved = s.retired.as_ref().ok_or_else(conflict)?;
            if !saved.enabled.is_subset(&cfg.account_ids) {
                return Err(denied());
            }
            if !bindings.is_empty() {
                // 退出期间可能已删除账号，只恢复仍在公开目录内的原账号
                let restore: HashSet<_> = accounts
                    .iter()
                    .filter(|a| saved.enabled.contains(&a.id))
                    .map(|a| a.id.clone())
                    .collect();
                set_accounts(client, &restore, true).await?;
                if !restore.is_subset(&enabled(cfg, &directory(client).await?.0)) {
                    return Err(denied());
                }
                self.persist(client, &s, None).await?;
                return Ok(json!({"complete":true}));
            }
            json!(saved.bindings)
        } else {
            if s.retired.is_none() {
                if !["request", "scheduling", "attempt"]
                    .iter()
                    .all(|stage| bindings.iter().any(|b| b["stage"] == *stage))
                {
                    return Err(bad("请先核对请求、调度和发送绑定"));
                }
                self.persist(
                    client,
                    &s,
                    Some(&Backup {
                        bindings: bindings.clone(),
                        enabled: active.clone(),
                    }),
                )
                .await?;
            }
            set_accounts(client, &active, false).await?;
            if !enabled(cfg, &directory(client).await?.0).is_empty() {
                return Err(denied());
            }
            if bindings.is_empty() {
                return Ok(json!({"complete":true}));
            }
            json!([])
        };
        // 修改实例会更换插件进程，恢复账号交给新进程核对实际发布版本后执行
        let update = json!({"id":call.context.instance_id,"instance":{
            "name":item["name"],"artifactSha256":item["artifactSha256"],"configuration":item["configuration"],
            "expectedRevision":item["revision"],"enabled":true,"bindings":target
        }});
        admin(client, "plugins/instances/update", Some(update)).await?;
        if op.enable {
            // 原页面的管理桥固定在旧 revision，由宿主将后续操作交给已发布的新实例
            let current = instance(call).await?;
            if current["bindings"] != target || current["artifactSha256"] != item["artifactSha256"]
            {
                return Err(conflict());
            }
            let path = format!(
                "plugins/extensions/{}/{}/{}/api/api/switch",
                call.context.instance_id,
                current["artifactSha256"].as_str().ok_or_else(denied)?,
                current["revision"]
            );
            return admin(
                client,
                &path,
                Some(json!({"version":s.version,"enable":true})),
            )
            .await;
        }
        Ok(json!({"complete":true}))
    }
}

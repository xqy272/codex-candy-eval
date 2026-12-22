//! 按题执行并持久保存进度，未知消费结果不会自动重放
use crate::{history, management::AppState, model, prompts};
use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::{
        host::{
            ModelExecuteRequest, ModelOperation, ModelStreamCloseRequest, ModelStreamReadRequest,
            ModelStreamReadResult, ModelStreamResult,
        },
        management::ManagementRequest,
    },
    client::{CallCancellation, HostClient, TypedCall},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;

// Drawing can spend several minutes reasoning before producing SVG. Keep a
// finite whole-request limit, independent of early headers/reasoning events.
pub fn model_timeout(kind: &str) -> Duration {
    Duration::from_secs(if kind == "pelican" { 600 } else { 150 })
}
pub fn required_budget(kind: &str) -> Duration {
    model_timeout(kind) + Duration::from_secs(10)
}

fn default_profile() -> String {
    "simple-v1".into()
}

pub const TEST_KINDS: &[&str] = &["candy", "fingerprint", "pelican", "ciallo"];

pub fn valid_profile(kind: &str, profile: &str) -> bool {
    profile == "simple-v1" || (kind != "ciallo" && profile == "codex-context-v1")
}

pub fn validate_model_effort(model: &str, effort: &str) -> Result<(), PluginFault> {
    if matches!(model, "gpt-6.3-astra" | "gpt-6.2-astra" | "gpt-6.2-sol")
        && matches!(effort, "none" | "minimal")
    {
        return Err(PluginFault::new(
            ErrorCode::InvalidInput,
            "该模型不支持 none 或 minimal，请选择默认或 low 及以上",
        ));
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunRequest {
    pub id: String,
    pub account_id: String,
    pub client_key_id: String,
    pub model: String,
    pub effort: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub step: u8,
    #[serde(default = "default_profile")]
    pub profile: String,
}
pub fn valid_message(kind: &str, message: Option<&str>) -> bool {
    message.is_none_or(|text| {
        kind == "ciallo" && text.len() <= 8192 && !text.trim().is_empty() && !text.contains('\0')
    })
}

impl RunRequest {
    pub fn valid(&self) -> bool {
        [&self.id, &self.account_id, &self.client_key_id, &self.model]
            .into_iter()
            .all(|s| !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
            && valid_message(&self.kind, self.message.as_deref())
            && TEST_KINDS.contains(&self.kind.as_str())
            && matches!(
                self.effort.as_str(),
                "" | "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
            )
            && valid_profile(&self.kind, &self.profile)
            && self.step < if self.kind == "fingerprint" { 3 } else { 1 }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    pub prompt: String,
    pub instructions: String,
    pub expected_count: Option<u64>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    prompt: String,
    instructions: String,
    expected_count: Option<u64>,
    request_id: Option<String>,
    status: String,
    answer: Option<model::Answer>,
    duration_ms: u64,
    error: Option<Value>,
}
#[derive(Deserialize)]
struct Challenge {
    system: String,
    user_prefix: String,
    prompt: String,
    expected_count: u64,
}
fn conflict() -> PluginFault {
    PluginFault::new(ErrorCode::Conflict, "测试进度已变化，请刷新记录")
}

pub fn plan(req: &RunRequest) -> Result<Vec<Planned>, PluginFault> {
    let kind = req.kind.as_str();
    if kind != "fingerprint" {
        let (prompt, instructions) = match kind {
            "ciallo" => (req.message.as_deref().unwrap_or("ciallo"), ""),
            "candy" | "pelican" => (
                if kind == "candy" {
                    prompts::CANDY
                } else {
                    prompts::PELICAN
                },
                "Answer the user's request directly without using tools or external resources.",
            ),
            _ => return Err(history::invalid()),
        };
        return Ok(vec![Planned {
            prompt: prompt.into(),
            instructions: instructions.into(),
            expected_count: None,
        }]);
    }
    let suite: Vec<Challenge> =
        serde_json::from_slice(include_bytes!("../../data/enrollment-suite.json"))
            .map_err(|_| history::invalid())?;
    let mut indices: Vec<usize> = (0..suite.len()).collect();
    let mut selected = Vec::new();
    for _ in 0..3 {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|_| history::invalid())?;
        let index =
            indices.swap_remove((u64::from_le_bytes(bytes) % indices.len() as u64) as usize);
        let c = &suite[index];
        selected.push(Planned {
            prompt: if c.user_prefix.is_empty() {
                c.prompt.clone()
            } else {
                format!("{}\n\nFinal task:\n{}", c.user_prefix, c.prompt)
            },
            instructions: c.system.clone(),
            expected_count: Some(c.expected_count),
        });
    }
    Ok(selected)
}

pub async fn ask(
    host: &HostClient,
    cancellation: &CallCancellation,
    req: &RunRequest,
    p: &Planned,
    cancel: &mut watch::Receiver<bool>,
    diagnostic: &mut Option<Value>,
) -> Result<(String, model::Answer), (Option<String>, &'static str)> {
    ask_observed(host, cancellation, req, p, cancel, diagnostic, None).await
}
pub async fn ask_observed(
    host: &HostClient,
    cancellation: &CallCancellation,
    req: &RunRequest,
    p: &Planned,
    cancel: &mut watch::Receiver<bool>,
    diagnostic: &mut Option<Value>,
    progress: Option<&std::sync::Mutex<model::Progress>>,
) -> Result<(String, model::Answer), (Option<String>, &'static str)> {
    if *cancel.borrow() {
        return Err((None, "cancelled"));
    }
    let mut body = json!({"model":req.model,"input":[{"role":"user","content":p.prompt}],"stream":true,"store":false,"tools":[],"tool_choice":"none"});
    let classic_pelican = req.kind == "pelican" && p.instructions.is_empty();
    if req.kind != "ciallo" && !classic_pelican {
        body["instructions"] = json!(p.instructions);
    }
    if req.profile == "codex-context-v1" {
        let context: Value =
            serde_json::from_slice(include_bytes!("../../data/codex-context.json"))
                .map_err(|_| (None, "invalid_request"))?;
        let base = context["base_instructions"].as_str().unwrap_or_default();
        body["instructions"] = if classic_pelican {
            json!(base)
        } else {
            json!(format!("{base}\n\n{}", p.instructions))
        };
        let mut input = Vec::new();
        for message in context["messages"]
            .as_array()
            .ok_or((None, "invalid_request"))?
        {
            let content: Vec<Value> = message["content"]
                .as_array()
                .ok_or((None, "invalid_request"))?
                .iter()
                .map(|part| json!({"type":"input_text","text":part["text"]}))
                .collect();
            input.push(json!({"role":message["role"],"content":content}));
        }
        input.push(json!({"role":"user","content":"<environment_context>\n<cwd>/home/user/workspace</cwd>\n<shell>bash</shell>\n<timezone>Etc/UTC</timezone>\n</environment_context>"}));
        input.push(json!({"role":"user","content":p.prompt}));
        body["input"] = json!(input);
        body["tools"] = context["tools"].clone();
        body["text"] = json!({"verbosity":"low"});
    }
    if !req.effort.is_empty() {
        body["reasoning"] = json!({"effort":req.effort});
    }
    let metadata = ModelExecuteRequest {
        client_key_id: Some(req.client_key_id.clone()),
        provider: Some("openai".into()),
        account_id: Some(req.account_id.clone()),
        model: req.model.clone(),
        protocol: "openai".into(),
        operation: ModelOperation::Generate,
        previous_response_id: None,
    };
    // 同一父调用内拉取有界分块，不累计 reasoning/wire 等整轮原始事件
    let mut request_id = None;
    let mut stream_id = None;
    let mut decoder = model::Decoder::default();
    let execution = async {
        let (started, _): (ModelStreamResult, _) = history::callback(
            host,
            "host.model.execute_stream",
            metadata,
            serde_json::to_vec(&body).map_err(|_| "invalid_request")?,
        )
        .await
        .map_err(|e| {
            let detail=e.details.as_ref();
            let bounded=|name:&str|detail.and_then(|d|d.get(name)).and_then(Value::as_str).filter(|v|v.len()<=128 && v.chars().all(|c|c.is_ascii_alphanumeric() || "_-.:".contains(c)));
            *diagnostic=Some(json!({"code":e.code,"kind":bounded("kind"),"upstreamCode":bounded("code"),"httpStatus":e.http_status,"sendState":e.send_state}));
            failure_kind(&e)
        })?;
        request_id = Some(started.request_id);
        stream_id = Some(started.stream.clone());
        if let Some(p) = progress.and_then(|p| p.lock().ok()).as_mut() {
            p.phase = "waiting_events".into();
            p.request_id = request_id.clone();
        }
        loop {
            let (chunk, payload): (ModelStreamReadResult, _) = history::callback(
                host,
                "host.model.stream_read",
                ModelStreamReadRequest {
                    stream: started.stream.clone(),
                    maximum_bytes: 1024 * 1024,
                },
                vec![],
            )
            .await
            .map_err(|e| {
            let detail=e.details.as_ref();
            let bounded=|name:&str|detail.and_then(|d|d.get(name)).and_then(Value::as_str).filter(|v|v.len()<=128 && v.chars().all(|c|c.is_ascii_alphanumeric() || "_-.:".contains(c)));
            *diagnostic=Some(json!({"code":e.code,"kind":bounded("kind"),"upstreamCode":bounded("code"),"httpStatus":e.http_status,"sendState":e.send_state}));
            failure_kind(&e)
        })?;
            if !payload.is_empty() {
                decoder.push(&payload)?;
                if let Some(p) = progress.and_then(|p| p.lock().ok()).as_mut() {
                    let a = decoder.partial();
                    p.last_event_at = Some(
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64,
                    );
                    p.text_bytes = a.text.len();
                    p.phase = if a.text.is_empty() {
                        "receiving_events"
                    } else {
                        "receiving_text"
                    }
                    .into();
                    p.partial_text = a.text.chars().take(4096).collect();
                    p.partial_truncated = p.partial_text.len() < a.text.len();
                }
            }
            if chunk.end {
                break;
            }
        }
        let facts = decoder.diagnostic();
        decoder.clone().finish().inspect_err(|_| {
            *diagnostic = Some(facts);
        })
    };
    let result = tokio::select! {
        biased;
        _=cancellation.cancelled()=>Err("cancelled"),
        _=cancel.changed()=>Err("cancelled"),
        _=tokio::time::sleep(model_timeout(&req.kind))=>{
            *diagnostic=Some(json!({"code":"plugin_deadline","kind":"request_deadline","timeoutMs":model_timeout(&req.kind).as_millis(),"origin":"plugin"}));
            Err("timeout")
        },
        result=execution=>result,
    };
    if result.is_err() {
        let partial = decoder.partial();
        if !partial.text.is_empty() {
            let detail = diagnostic.get_or_insert_with(|| json!({}));
            detail["partialAnswer"] = json!(partial);
        }
    }
    if let Some(stream) = stream_id {
        // 正常 EOF、错误、用户取消均显式关闭；父取消由宿主再次兜底回收
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            history::callback::<_, serde_json::Value>(
                host,
                "host.model.stream_close",
                ModelStreamCloseRequest { stream },
                vec![],
            ),
        )
        .await;
    }
    match result {
        Ok(answer) => Ok((request_id.unwrap_or_default(), answer)),
        Err(reason) => Err((request_id, reason)),
    }
}

pub fn failure_kind(error: &PluginFault) -> &'static str {
    let kind = error
        .details
        .as_ref()
        .and_then(|d| d.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match kind {
        "concurrency_queue_full" => "queue_full",
        "concurrency_queue_timeout" => "queue_timeout",
        "account_capacity_unavailable" => "account_capacity",
        "rate_limited" => "rate_limited",
        "no_available_provider" => "no_provider",
        _ => match error.code {
            ErrorCode::PermissionDenied | ErrorCode::Rejected => "permission_denied",
            ErrorCode::Timeout => "timeout",
            ErrorCode::Cancelled => "cancelled",
            ErrorCode::Capacity
                if error.message == "model response requires streaming"
                    || error.message == "model event batch is too large" =>
            {
                "response_buffer_limit"
            }
            ErrorCode::Capacity
                if error.message == "model event exceeds the requested read size"
                    || error.message == "model event exceeds the stream payload limit" =>
            {
                "event_too_large"
            }
            ErrorCode::Capacity => "capacity",
            _ => "execution_failed",
        },
    }
}

pub async fn run(
    state: Arc<AppState>,
    call: &TypedCall<ManagementRequest>,
    req: RunRequest,
    mut cancel: watch::Receiver<bool>,
) -> Result<Value, PluginFault> {
    let started = Instant::now();
    let mut record = match history::find(&call.host, &req.id).await? {
        Some(mut record) => {
            for (key, value) in [
                ("accountId", &req.account_id),
                ("clientKeyId", &req.client_key_id),
                ("model", &req.model),
                ("effort", &req.effort),
                ("kind", &req.kind),
            ] {
                if record[key] != value.as_str() {
                    return Err(conflict());
                }
            }
            if record["message"].as_str() != req.message.as_deref()
                || record["requestProfile"].as_str().unwrap_or("simple-v1") != req.profile
            {
                return Err(conflict());
            }
            // 已记录的终态直接返回，重复提交不会再次消费模型额度。
            if !matches!(record["status"].as_str(), Some("running" | "partial")) {
                return Ok(json!({"record":record,"persisted":true,"nextStep":Value::Null}));
            }
            if !record["pendingStep"].is_null() {
                record["status"] = json!("interrupted");
                record["pendingStep"] = Value::Null;
                record["remaining"] = json!([]);
                history::append(&call.host, record.clone()).await?;
                return Ok(json!({"record":record,"persisted":true,"nextStep":Value::Null}));
            }
            if req.kind == "fingerprint"
                && record["detectorRevision"] != crate::jobs::source()?["detectorRevision"]
            {
                return Err(PluginFault::new(
                    ErrorCode::Conflict,
                    "检测器或参考资源已变化，请新建检测",
                ));
            }
            record
        }
        None => {
            if req.step != 0 {
                return Err(conflict());
            }
            validate_model_effort(&req.model, &req.effort)?;
            let source = crate::jobs::source()?;
            json!({"message":req.message,"id":req.id,"accountId":req.account_id,"actualAccountId":Value::Null,"clientKeyId":req.client_key_id,"model":req.model,"effort":req.effort,"kind":req.kind,"status":"partial","startedAt":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),"durationMs":0,"samples":[],"remaining":plan(&req)?,"pendingStep":Value::Null,"expectedSamples":if req.kind=="fingerprint"{3}else{1},"attribution":Value::Null,"detectorVersion":state.detector.built_at(),"detectorRevision":source["detectorRevision"],"requestContextSha256":if req.profile=="codex-context-v1" {source["files"]["data/codex-context.json"].clone()} else {Value::Null},"requestProfile":req.profile,"gradingAnswer":if req.kind=="candy"{Some(21)}else{None},"pluginVersion":env!("CARGO_PKG_VERSION"),"upstreamAttempts":Value::Null})
        }
    };
    let count = record["samples"]
        .as_array()
        .ok_or_else(history::invalid)?
        .len();
    if usize::from(req.step) != count {
        return Err(conflict());
    }
    let planned: Planned = serde_json::from_value(
        record["remaining"]
            .as_array()
            .and_then(|p| p.first())
            .cloned()
            .ok_or_else(history::invalid)?,
    )
    .map_err(|_| history::invalid())?;
    record["status"] = json!("running");
    record["pendingStep"] = json!(req.step);
    // 先落执行意图再发请求，中断后保留已完成样本，不推测上游是否消费。
    history::append(&call.host, record.clone()).await?;
    let mut diagnostic = None;
    let result = ask(
        &call.host,
        &call.cancellation,
        &req,
        &planned,
        &mut cancel,
        &mut diagnostic,
    )
    .await;
    let (status, request_id, answer) = match result {
        Ok((id, a)) => ("completed", Some(id), Some(a)),
        Err((id, s)) => (s, id, None),
    };
    let sample = Sample {
        error: diagnostic,
        prompt: planned.prompt,
        instructions: planned.instructions,
        expected_count: planned.expected_count,
        request_id,
        status: status.into(),
        answer,
        duration_ms: started.elapsed().as_millis() as u64,
    };
    record["samples"]
        .as_array_mut()
        .ok_or_else(history::invalid)?
        .push(serde_json::to_value(sample).map_err(|_| history::invalid())?);
    record["remaining"]
        .as_array_mut()
        .ok_or_else(history::invalid)?
        .remove(0);
    record["pendingStep"] = Value::Null;
    record["durationMs"] = json!(
        record["durationMs"].as_u64().unwrap_or_default() + started.elapsed().as_millis() as u64
    );
    let mut next_step = None;
    if status != "completed" {
        record["status"] = json!(if status == "cancelled" {
            "cancelled"
        } else {
            "failed"
        });
        record["remaining"] = json!([]);
    } else if req.kind == "fingerprint" && count < 2 {
        record["status"] = json!("partial");
        next_step = Some(count + 1);
    } else if req.kind == "candy" {
        record["status"] = json!(if prompts::has_answer(
            record["samples"][0]["answer"]["text"]
                .as_str()
                .unwrap_or_default()
        ) {
            "correct"
        } else {
            "wrong"
        });
    } else if req.kind == "fingerprint" {
        let outputs: Vec<lmfpd::Output> = record["samples"]
            .as_array()
            .ok_or_else(history::invalid)?
            .iter()
            .map(|s| lmfpd::Output {
                text: s["answer"]["text"].as_str().unwrap_or_default().into(),
                expected_count: s["expectedCount"].as_u64().unwrap_or_default(),
            })
            .collect();
        record["status"] = json!("unscorable");
        if let Ok(analysis) = state.detector.analyze(&outputs, true) {
            if !analysis.results.is_empty() {
                record["status"] = json!("completed");
            }
            record["attribution"] =
                serde_json::to_value(analysis).map_err(|_| history::invalid())?;
        }
    } else {
        record["status"] = json!("completed");
    }
    let persisted = history::append(&call.host, record.clone()).await.is_ok();
    Ok(json!({"record":record,"persisted":persisted,"nextStep":if persisted{next_step}else{None}}))
}

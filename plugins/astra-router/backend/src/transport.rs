//! Negotiate HTTP before Codex sends response.create. A turn hint can only
//! decline an upgrade. It cannot authorize a key or select a pool.
use super::{catalog::Catalogs, settings::Settings, valid_id};
use gateway_plugin_sdk::{
    PluginFault,
    call::middleware::MiddlewareHeader,
    client::{HttpBody, HttpCall, HttpResponse},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct TurnHint {
    model: String,
}

fn upgrade_model(method: &str, uri: &str, headers: &[MiddlewareHeader]) -> Option<String> {
    if method != "GET"
        || uri.split('?').next() != Some("/v1/responses")
        || !headers.iter().any(|h| {
            h.name.eq_ignore_ascii_case("upgrade") && h.value.eq_ignore_ascii_case(b"websocket")
        })
    {
        return None;
    }
    let mut hints = headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("x-codex-turn-metadata"));
    let bytes = &hints.next()?.value;
    if hints.next().is_some() || bytes.len() > 16384 {
        return None;
    }
    let hint: TurnHint = serde_json::from_slice(bytes).ok()?;
    valid_id(&hint.model).then_some(hint.model)
}

pub async fn http(
    call: HttpCall,
    catalogs: &Catalogs,
    settings: &Settings,
) -> Result<HttpResponse, PluginFault> {
    let r = &call.request;
    let Some(model) = upgrade_model(&r.method, &r.uri, &r.headers) else {
        return catalogs.http(call).await;
    };
    // Keep CPR's handshake validation, authentication and original errors.
    // No WS frames have been exchanged while the HTTP reply is pending.
    let response = call.next.run(call.request).await?;
    if response.status != 101 {
        return Ok(response);
    }
    let config = settings.current(&call.host).await?;
    if config.account_ids.is_empty()
        || config.client_key_ids.is_empty()
        || config.route_index(&model).is_none()
    {
        return Ok(response);
    }
    // Codex interprets 426 during the handshake as a signal to use HTTP.
    // A fresh reply drops all WS headers and the original upgrade handle.
    let mut fallback = HttpResponse::new(426, HttpBody::from_bytes(
        br#"{"error":{"code":"websocket_unavailable","message":"Use HTTP POST /v1/responses with streaming."}}"#.to_vec()
    ));
    for (name, value) in [
        ("content-type", "application/json"),
        ("cache-control", "no-store"),
        ("connection", "close"),
    ] {
        fallback.headers.push(MiddlewareHeader {
            name: name.into(),
            value: value.as_bytes().to_vec(),
        });
    }
    Ok(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, value: &str) -> MiddlewareHeader {
        MiddlewareHeader {
            name: name.into(),
            value: value.as_bytes().to_vec(),
        }
    }

    #[test]
    fn hint_is_scoped_to_responses_upgrades() {
        let headers = [
            header("Upgrade", "WebSocket"),
            header(
                "X-Codex-Turn-Metadata",
                r#"{"thread_id":"fixture","model":"custom-free"}"#,
            ),
        ];
        let path = "/v1/responses";
        assert_eq!(
            upgrade_model("GET", "/v1/responses?x=1", &headers).as_deref(),
            Some("custom-free")
        );
        assert_eq!(upgrade_model("POST", path, &headers), None);
        assert_eq!(
            upgrade_model("GET", "/v1/responses/compact", &headers),
            None
        );
        assert_eq!(upgrade_model("GET", path, &headers[1..]), None);
        assert_eq!(upgrade_model("GET", path, &headers[..1]), None);
    }

    #[test]
    fn ambiguous_or_invalid_metadata_passes_through() {
        let parse = |headers: &[MiddlewareHeader]| upgrade_model("GET", "/v1/responses", headers);
        let hint = |v: &str| header("x-codex-turn-metadata", v);
        let ws = || header("upgrade", "websocket");
        let good = r#"{"model":"custom-free"}"#;
        assert_eq!(parse(&[ws(), hint(good), hint(good)]), None);
        for v in [
            "{",
            "{}",
            r#"{"model":null}"#,
            r#"{"model":"a","model":"b"}"#,
            r#"{"nested":{"model":"a"}}"#,
            &format!("{good}{}", " ".repeat(16384)),
        ] {
            assert_eq!(parse(&[ws(), hint(v)]), None);
        }
    }
}

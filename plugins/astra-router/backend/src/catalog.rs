//! CPR validates a request-stage directory as one JSON frame. The stream credit for
//! that frame is only 256 KiB. Keep the original body handle there and replace the
//! completed HTTP document via the SDK's binary reply payload instead.
use super::{Config, denied};
use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::middleware::MiddlewareHeader,
    client::{HttpBody, HttpCall, HttpFrame, HttpResponse},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const LINK: &str = "x-cpr-astra-catalog-call";
const MAX_DOCUMENT: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub struct Catalogs(Mutex<HashMap<u64, Option<Arc<Config>>>>);

struct Pending<'a> {
    owner: &'a Catalogs,
    id: u64,
}
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Ok(mut slots) = self.owner.0.lock() {
            slots.remove(&self.id);
        }
    }
}

fn is_catalog(method: &str, uri: &str) -> bool {
    method == "GET" && uri.split('?').next() == Some("/v1/models")
}

impl Catalogs {
    // Only the client identity resolved by CPR may grant access. Never inspect
    // Authorization or take a client-supplied request ID as a correlation key.
    pub fn authorize(
        &self,
        headers: &[MiddlewareHeader],
        client_key_id: &str,
        cfg: &Arc<Config>,
    ) -> Result<bool, PluginFault> {
        if cfg.account_ids.is_empty() || !cfg.client_key_ids.contains(client_key_id) {
            return Ok(false);
        }
        let Some(id) = headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(LINK))
            .and_then(|h| std::str::from_utf8(&h.value).ok())
            .and_then(|s| s.parse::<u64>().ok())
        else {
            return Ok(false);
        };
        if let Some(slot) = self.0.lock().map_err(|_| denied())?.get_mut(&id) {
            *slot = Some(cfg.clone());
            return Ok(true);
        }
        Ok(false)
    }

    fn begin(
        &self,
        id: u64,
        headers: &mut Vec<MiddlewareHeader>,
    ) -> Result<Pending<'_>, PluginFault> {
        let mut slots = self.0.lock().map_err(|_| denied())?;
        if slots.contains_key(&id) {
            return Err(denied());
        }
        slots.insert(id, None);
        headers.retain(|h| {
            !h.name.eq_ignore_ascii_case(LINK) && !h.name.eq_ignore_ascii_case("accept-encoding")
        });
        headers.push(MiddlewareHeader {
            name: LINK.into(),
            value: id.to_string().into_bytes(),
        });
        Ok(Pending { owner: self, id })
    }

    pub async fn http(&self, call: HttpCall) -> Result<HttpResponse, PluginFault> {
        let HttpCall {
            context,
            mut request,
            next,
            ..
        } = call;
        if !is_catalog(&request.method, &request.uri) {
            return next.run(request).await;
        }
        let pending = self.begin(context.call_id, &mut request.headers)?;
        let mut response = next.run(request).await?;
        let config = self
            .0
            .lock()
            .map_err(|_| denied())?
            .get_mut(&pending.id)
            .and_then(Option::take);
        drop(pending);
        let Some(config) = config else {
            return Ok(response);
        };
        if response.status != 200
            || response.headers.iter().any(|h| {
                h.name.eq_ignore_ascii_case("content-encoding")
                    && !h.value.eq_ignore_ascii_case(b"identity")
            })
        {
            return Ok(response);
        }
        let mut bytes = Vec::new();
        while let Some(frame) = response.body.read().await? {
            let HttpFrame::Data(part) = frame else {
                return Err(denied());
            };
            if part.len() > MAX_DOCUMENT.saturating_sub(bytes.len()) {
                return Err(PluginFault::new(ErrorCode::Capacity, "模型目录超过 8 MiB"));
            }
            bytes.extend(part);
        }
        config.label(&mut bytes, true)?;
        response.headers.retain(|h| {
            ![
                "content-length",
                "etag",
                "content-md5",
                "digest",
                "content-digest",
                "transfer-encoding",
                "cache-control",
            ]
            .iter()
            .any(|name| h.name.eq_ignore_ascii_case(name))
        });
        response.headers.push(MiddlewareHeader {
            name: "cache-control".into(),
            value: b"private, no-store".to_vec(),
        });
        response.body = HttpBody::from_bytes(bytes);
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::legacy;
    use serde_json::json;

    #[test]
    fn only_catalog_gets_are_rewritten() {
        assert!(is_catalog("GET", "/v1/models"));
        assert!(is_catalog("GET", "/v1/models?client_version=0.178.0"));
        for path in [
            "/v1/models/one",
            "/v1/responses",
            "/api/admin/accounts",
            "/other?/v1/models",
        ] {
            assert!(!is_catalog("GET", path));
        }
        assert!(!is_catalog("POST", "/v1/models"));
    }

    #[test]
    fn host_identity_and_call_id_isolate_concurrent_catalogs() {
        let catalogs = Catalogs::default();
        let config = Arc::new(legacy(
            &json!({"accountIds":["fixture"],"clientKeyIds":["owner"]}),
        ));
        let mut guest = vec![];
        let first = catalogs.begin(10, &mut guest).unwrap();
        let mut owner = guest.clone();
        owner.push(MiddlewareHeader {
            name: LINK.to_uppercase(),
            value: b"10".to_vec(),
        });
        owner.push(MiddlewareHeader {
            name: "Accept-Encoding".into(),
            value: b"gzip".to_vec(),
        });
        let second = catalogs.begin(11, &mut owner).unwrap();
        assert_eq!(owner.len(), 1);
        assert_eq!(owner[0].value, b"11");
        catalogs.authorize(&guest, "guest", &config).unwrap();
        catalogs.authorize(&owner, "owner", &config).unwrap();
        assert!(catalogs.0.lock().unwrap()[&10].is_none());
        assert_eq!(catalogs.0.lock().unwrap()[&11], Some(config.clone()));
        assert!(catalogs.begin(11, &mut vec![]).is_err());
        drop(second);
        drop(first);
        catalogs.authorize(&owner, "owner", &config).unwrap();
        assert!(catalogs.0.lock().unwrap().is_empty());
    }
}

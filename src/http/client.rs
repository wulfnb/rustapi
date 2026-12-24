//! Shared, cancellable HTTP service used by GUI sends and collection runs.
use super::CookieJar;
use crate::models::*;
use anyhow::{bail, Context, Result};
use reqwest::{
    header::{HeaderMap, HeaderName, HeaderValue},
    Client,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}
pub struct HttpService {
    pub debug: crate::debug::DebugLog,
    clients: Mutex<HashMap<String, Client>>,
    runtime: std::sync::OnceLock<std::result::Result<tokio::runtime::Runtime, String>>,
    pub cookies: Arc<CookieJar>,
    pub(crate) tokens: Mutex<HashMap<String, super::oauth::Token>>,
    pub(crate) token_store: Mutex<Option<super::oauth::TokenStore>>,
    policy: Mutex<std::result::Result<Arc<crate::policy::Policy>, String>>,
}
impl Default for HttpService {
    fn default() -> Self {
        Self::for_workspace(&crate::storage::get_app_data_dir())
    }
}
impl HttpService {
    pub fn for_workspace(root: &std::path::Path) -> Self {
        let policy = if root.exists() {
            crate::policy::Policy::load(root).map_err(|error| error.to_string())
        } else {
            Ok(crate::policy::Policy::default())
        };
        Self {
            debug: Default::default(),
            clients: Default::default(),
            runtime: Default::default(),
            cookies: Default::default(),
            tokens: Default::default(),
            token_store: Default::default(),
            policy: Mutex::new(policy.map(Arc::new)),
        }
    }
    pub fn policy(&self) -> Result<Arc<crate::policy::Policy>> {
        self.policy
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .map_err(|error| anyhow::anyhow!("Workspace policy is invalid: {error}"))
    }
    pub fn reload_policy(&self, root: &std::path::Path) -> Result<()> {
        let next = crate::policy::Policy::load(root)
            .map(Arc::new)
            .map_err(|error| error.to_string());
        *self.policy.lock().unwrap_or_else(|p| p.into_inner()) = next;
        self.clients
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        self.policy()?;
        Ok(())
    }
    pub fn client(&self, s: &HttpSettings) -> Result<Client> {
        anyhow::ensure!(
            self.policy()?.allow_insecure_tls || s.verify_tls,
            "Workspace policy requires certificate verification"
        );
        anyhow::ensure!(
            s.timeout_ms > 0 && s.timeout_ms <= 3_600_000,
            "Timeout must be between 1 and 3600000 ms"
        );
        anyhow::ensure!(
            s.max_response_bytes > 0 && s.max_response_bytes <= 256 * 1024 * 1024,
            "Response limit must be between 1 byte and 256 MiB"
        );
        let key = serde_json::to_string(s)?;
        let mut clients = self.clients.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(c) = clients.get(&key) {
            return Ok(c.clone());
        }
        let mut b = Client::builder()
            .tls_backend_rustls()
            // Bundled roots plus the custom CA below. The OS verifier would apply
            // platform rules, e.g. macOS rejects private-CA certificates valid for
            // more than 825 days.
            .tls_certs_only(
                webpki_root_certs::TLS_SERVER_ROOT_CERTS
                    .iter()
                    .map(|der| reqwest::Certificate::from_der(der))
                    .collect::<reqwest::Result<Vec<_>>>()?,
            )
            .danger_accept_invalid_certs(!s.verify_tls)
            .timeout(Duration::from_millis(s.timeout_ms))
            .redirect(if s.follow_redirects {
                let policy = self.policy()?;
                reqwest::redirect::Policy::custom(move |attempt| {
                    if attempt.previous().len() >= 10 {
                        return attempt.error("Too many redirects");
                    }
                    if policy.url(attempt.url().as_str()).is_err() {
                        return attempt.error("Workspace policy blocks this redirect");
                    }
                    attempt.follow()
                })
            } else {
                reqwest::redirect::Policy::none()
            });
        if s.use_cookies {
            b = b.cookie_provider(self.cookies.clone());
        }
        if !s.proxy.is_empty() {
            b = b.proxy(reqwest::Proxy::all(&s.proxy).context("Invalid proxy")?);
        }
        if !s.ca_file.is_empty() {
            for cert in reqwest::Certificate::from_pem_bundle(
                &std::fs::read(&s.ca_file).context("Read custom CA")?,
            )? {
                b = b.add_root_certificate(cert);
            }
        }
        if !s.identity_file.is_empty() {
            b = b.identity(reqwest::Identity::from_pem(
                &std::fs::read(&s.identity_file).context("Read client certificate/key PEM")?,
            )?);
        }
        let c = b.build()?;
        if clients.len() > 32 {
            clients.clear();
        }
        clients.insert(key, c.clone());
        Ok(c)
    }
    pub fn execute(&self, request: &ApiRequest, cancel: &Cancellation) -> ApiResponse {
        let start = Instant::now();
        self.debug.push("network","info",serde_json::json!({"event":"request","method":request.method.as_str(),"url":crate::debug::safe_url(&request.url),"configured_headers":request.headers.iter().filter(|header|header.enabled).count()}));
        let run = || -> Result<ApiResponse> {
            if cancel.is_cancelled() {
                bail!("Request cancelled");
            }
            let rt = self
                .runtime
                .get_or_init(|| {
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())
                })
                .as_ref()
                .map_err(|e| anyhow::anyhow!(e.clone()))?;
            rt.block_on(async{
                tokio::select! {
                    biased;
                    _=async {while !cancel.is_cancelled(){tokio::time::sleep(Duration::from_millis(20)).await;}}=>bail!("Request cancelled"),
                    result=tokio::time::timeout(Duration::from_millis(request.settings.timeout_ms),self.execute_async(request,start))=>result.context("Request deadline exceeded")?,
                }
            })
        };
        let response = match run() {
            Ok(r) => r,
            Err(e) => ApiResponse {
                time_ms: start.elapsed().as_millis(),
                error: Some(format!("Request failed: {e:#}")),
                ..Default::default()
            },
        };
        self.debug.push("network",if response.error.is_some(){"error"}else{"info"},serde_json::json!({"event":"response","status":response.status,"headers_ms":response.headers_time_ms,"total_ms":response.time_ms,"bytes":response.size,"error":response.error.is_some(),"cancelled":cancel.is_cancelled()}));
        response
    }
    async fn execute_async(&self, r: &ApiRequest, start: Instant) -> Result<ApiResponse> {
        self.policy()?.request(r)?;
        let helper_auth = matches!(r.auth.auth_type, AuthType::AwsSigV4 | AuthType::Digest)
            && !r
                .headers
                .iter()
                .any(|field| field.enabled && field.key.eq_ignore_ascii_case("authorization"));
        let mut settings = r.settings.clone();
        if helper_auth {
            settings.follow_redirects = false;
        }
        let client = self.client(&settings)?;
        let mut r = r.clone();
        crate::graphql::prepare(&mut r)?;
        if r.auth.auth_type == AuthType::OAuth2 {
            let mut token_settings = r.settings.clone();
            token_settings.follow_redirects = false;
            let token_client = self.client(&token_settings)?;
            r.auth.bearer_token =
                super::oauth::access_token(self, &token_client, &r.auth.oauth).await?;
            r.auth.auth_type = AuthType::BearerToken;
        }
        if matches!(r.auth.auth_type, AuthType::Inherit | AuthType::Unsupported) {
            bail!("No inherited authentication context; choose an explicit auth type");
        }
        let mut params = r.query_params.clone();
        if let Some((k, v)) = r.auth.get_api_key_query_param() {
            params.push(KeyValue::new(k, v));
        }
        let path_url = crate::variables::resolve_path_variables(&r.url, &r.path_params)?;
        let url = build_url_with_params(&path_url, &params, None);
        let mut headers = HeaderMap::new();
        for (name, value) in super::effective_headers(&r)? {
            headers.append(
                HeaderName::try_from(name.as_str())?,
                crate::utils::header_value(&value)?,
            );
        }
        let mut b = client.request(
            reqwest::Method::from_bytes(r.method.as_str().as_bytes())?,
            &url,
        );
        match r.body_type {
            BodyType::None => {}
            BodyType::Json | BodyType::Text | BodyType::Xml | BodyType::Html => {
                if !headers.contains_key("content-type") {
                    let content_type = match r.body_type {
                        BodyType::Json => "application/json",
                        BodyType::Xml => "application/xml",
                        BodyType::Html => "text/html",
                        _ => "text/plain",
                    };
                    headers.insert(
                        reqwest::header::CONTENT_TYPE,
                        HeaderValue::from_static(content_type),
                    );
                }
                b = b.body(r.body.clone());
            }
            BodyType::Binary => {
                let bytes = if r.binary_file.is_empty() {
                    r.body.clone().into_bytes()
                } else {
                    std::fs::read(&r.binary_file).context("Read binary upload")?
                };
                if !headers.contains_key("content-type") {
                    headers.insert(
                        reqwest::header::CONTENT_TYPE,
                        HeaderValue::from_static("application/octet-stream"),
                    );
                }
                b = b.body(bytes);
            }
            BodyType::UrlEncoded => {
                b = b.form(
                    &r.form_data
                        .iter()
                        .filter(|v| v.enabled && !v.key.is_empty())
                        .map(|v| (v.key.clone(), v.value.clone()))
                        .collect::<Vec<_>>(),
                );
            }
            BodyType::FormData => {
                // The encoder owns Content-Type and its boundary.
                headers.remove(reqwest::header::CONTENT_TYPE);
                let mut form = reqwest::multipart::Form::new();
                for v in &r.form_data {
                    if v.enabled && !v.key.is_empty() {
                        let mut part = if v.file {
                            let bytes = std::fs::read(&v.value).context("Read multipart upload")?;
                            let name = std::path::Path::new(&v.value)
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            reqwest::multipart::Part::bytes(bytes).file_name(name)
                        } else {
                            reqwest::multipart::Part::text(v.value.clone())
                        };
                        if !v.content_type.is_empty() {
                            part = part
                                .mime_str(&v.content_type)
                                .context("Invalid part content type")?;
                        }
                        form = form.part(v.key.clone(), part);
                    }
                }
                b = b.multipart(form);
            }
        }
        let request = b.headers(headers).build()?;
        let mut response = if helper_auth {
            super::auth::send(&client, request, &r.auth, r.settings.follow_redirects).await?
        } else {
            client.execute(request).await.context("Send HTTP request")?
        };
        let status = response.status();
        let headers_time_ms = start.elapsed().as_millis();
        let headers = response
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string()))
            .collect();
        let mut raw_body = vec![];
        while let Some(chunk) = response.chunk().await.context("Read response body")? {
            if raw_body.len().saturating_add(chunk.len()) > r.settings.max_response_bytes {
                bail!(
                    "Response exceeds configured {} byte limit",
                    r.settings.max_response_bytes
                );
            }
            raw_body.extend_from_slice(&chunk);
        }
        let size = raw_body.len();
        let preview = &raw_body[..raw_body.len().min(1024 * 1024)];
        let body = String::from_utf8_lossy(preview).into_owned();
        Ok(ApiResponse {
            skipped: false,
            status: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or("Unknown").into(),
            headers,
            body,
            size,
            time_ms: start.elapsed().as_millis(),
            headers_time_ms,
            raw_body,
            error: None,
            tests: vec![],
        })
    }
}
/// Compatibility entry point; interactive sends and runs reuse an HttpService.
pub fn execute_request(request: &ApiRequest, environment: Option<&Environment>) -> ApiResponse {
    let vars = crate::variables::Variables::for_request(request, environment);
    match vars.resolve_request(request) {
        Ok(r) => HttpService::default().execute(&r, &Cancellation::default()),
        Err(e) => ApiResponse::error(e.to_string()),
    }
}
/// Build URL with query parameters
pub fn build_url_with_params(
    base_url: &str,
    params: &[KeyValue],
    environment: Option<&Environment>,
) -> String {
    let enabled_params: Vec<_> = params
        .iter()
        .filter(|p| p.enabled && !p.key.is_empty())
        .collect();

    let (original, fragment) = base_url.split_once('#').unwrap_or((base_url, ""));
    let controlled: std::collections::HashSet<_> = params
        .iter()
        .filter(|row| !row.key.is_empty())
        .map(|row| row.key.as_str())
        .collect();
    let base = if let Some((path, query)) = original.split_once('?') {
        let retained: Vec<_> = query
            .split('&')
            .filter(|pair| {
                let key = pair.split_once('=').map(|(key, _)| key).unwrap_or(pair);
                let key = key.replace('+', " ");
                !urlencoding::decode(&key).is_ok_and(|key| controlled.contains(key.as_ref()))
            })
            .collect();
        if retained.is_empty() {
            path.into()
        } else {
            format!("{path}?{}", retained.join("&"))
        }
    } else {
        original.to_string()
    };
    let suffix = if base_url.contains('#') {
        format!("#{fragment}")
    } else {
        String::new()
    };
    if enabled_params.is_empty() {
        return base + &suffix;
    }

    let query_string: String = enabled_params
        .iter()
        .map(|p| {
            let value = if let Some(env) = environment {
                env.substitute(&p.value)
            } else {
                p.value.clone()
            };
            format!(
                "{}={}",
                urlencoding::encode(&p.key),
                urlencoding::encode(&value)
            )
        })
        .collect::<Vec<_>>()
        .join("&");

    let separator = if base.ends_with('?') || (base.contains('?') && base.ends_with('&')) {
        ""
    } else if base.contains('?') {
        "&"
    } else {
        "?"
    };
    format!("{base}{separator}{query_string}{suffix}")
}

/// Format JSON body for display (pretty print)
pub fn format_json(json_str: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(json_str) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| json_str.to_string()),
        Err(_) => json_str.to_string(),
    }
}

/// Format XML body for display (pretty print)
pub fn format_xml(xml_str: &str) -> String {
    let trimmed = xml_str.trim();
    if trimmed.is_empty() {
        return xml_str.to_string();
    }
    let mut out = String::new();
    let mut indent: usize = 0;
    let mut in_cdata = false;
    let mut i = 0;
    let bytes = trimmed.as_bytes();

    while i < bytes.len() {
        if in_cdata {
            out.push(bytes[i] as char);
            if trimmed[..=i].ends_with("]]>") {
                in_cdata = false;
            }
            i += 1;
            continue;
        }

        if bytes[i] == b'<' {
            let rest = &trimmed[i..];
            if rest.starts_with("<![CDATA[") {
                in_cdata = true;
                out.push('<');
                i += 1;
                continue;
            }
            if rest.starts_with("<!--") {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                for _ in 0..indent {
                    out.push_str("  ");
                }
                if let Some(end) = rest.find("-->") {
                    out.push_str(&rest[..end + 3]);
                    i += end + 3;
                    continue;
                }
            }
            if rest.starts_with("</") {
                indent = indent.saturating_sub(1);
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                for _ in 0..indent {
                    out.push_str("  ");
                }
                if let Some(end) = rest.find('>') {
                    out.push_str(&rest[..=end]);
                    i += end + 1;
                    continue;
                }
            } else if rest.starts_with("<?") || rest.starts_with("<!") {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                for _ in 0..indent {
                    out.push_str("  ");
                }
                if let Some(end) = rest.find('>') {
                    out.push_str(&rest[..=end]);
                    i += end + 1;
                    continue;
                }
            } else {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                for _ in 0..indent {
                    out.push_str("  ");
                }
                if let Some(end) = rest.find('>') {
                    let tag = &rest[..=end];
                    out.push_str(tag);
                    if !tag.ends_with("/>") {
                        indent = indent.saturating_add(1);
                    }
                    i += end + 1;
                    continue;
                }
            }
        } else {
            let next_tag = trimmed[i..]
                .find('<')
                .map(|idx| i + idx)
                .unwrap_or(trimmed.len());
            let text = trimmed[i..next_tag].trim();
            if !text.is_empty() {
                out.push_str(text);
            }
            i = next_tag;
            continue;
        }
        i += 1;
    }
    if out.is_empty() {
        xml_str.to_string()
    } else {
        out
    }
}

/// Synchronize URL query string into the query_params table
pub fn sync_url_to_query_params(url: &str, query_params: &mut Vec<KeyValue>) {
    let (url_without_hash, _) = url.split_once('#').unwrap_or((url, ""));
    let query_str = match url_without_hash.split_once('?') {
        Some((_, q)) => q,
        None => {
            query_params.retain(|p| !p.enabled);
            return;
        }
    };

    let pairs: Vec<(String, String)> = query_str
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let decoded_k = urlencoding::decode(k)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| k.to_string());
            let decoded_v = urlencoding::decode(v)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| v.to_string());
            (decoded_k, decoded_v)
        })
        .collect();

    let mut updated_enabled = Vec::new();
    let mut disabled_rows = Vec::new();
    for row in query_params.drain(..) {
        if row.enabled {
            updated_enabled.push(row);
        } else {
            disabled_rows.push(row);
        }
    }

    let mut result = Vec::new();
    for (key, value) in pairs {
        if let Some(pos) = updated_enabled.iter().position(|r| r.key == key) {
            let mut row = updated_enabled.remove(pos);
            row.value = value;
            result.push(row);
        } else {
            result.push(KeyValue::new(key, value));
        }
    }
    result.extend(disabled_rows);
    *query_params = result;
}

/// Synchronize query_params table back into URL query string
pub fn sync_query_params_to_url(url: &mut String, query_params: &[KeyValue]) {
    let (without_hash, fragment) = url.split_once('#').unwrap_or((url.as_str(), ""));
    let base = without_hash
        .split_once('?')
        .map(|(b, _)| b)
        .unwrap_or(without_hash);

    let enabled: Vec<_> = query_params
        .iter()
        .filter(|p| p.enabled && (!p.key.is_empty() || !p.value.is_empty()))
        .collect();

    let query_string = if enabled.is_empty() {
        String::new()
    } else {
        let pairs: Vec<String> = enabled
            .iter()
            .map(|p| {
                let k = if p.key.contains("{{") {
                    p.key.clone()
                } else {
                    urlencoding::encode(&p.key).to_string()
                };
                let v = if p.value.contains("{{") {
                    p.value.clone()
                } else {
                    urlencoding::encode(&p.value).to_string()
                };
                if v.is_empty() {
                    k
                } else {
                    format!("{k}={v}")
                }
            })
            .collect();
        format!("?{}", pairs.join("&"))
    };

    let suffix = if url.contains('#') {
        format!("#{fragment}")
    } else {
        String::new()
    };
    *url = format!("{base}{query_string}{suffix}");
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! query_case {
        ($name:ident, $base:expr, $expected:expr) => {
            #[test]
            fn $name() {
                assert_eq!(
                    build_url_with_params($base, &[KeyValue::new("key", "a b")], None),
                    $expected
                );
            }
        };
    }
    query_case!(
        query_on_plain_url,
        "https://test/path",
        "https://test/path?key=a%20b"
    );
    query_case!(
        query_before_fragment,
        "https://test/path#section",
        "https://test/path?key=a%20b#section"
    );
    query_case!(
        query_after_existing_param,
        "https://test/path?first=1",
        "https://test/path?first=1&key=a%20b"
    );
    query_case!(
        query_after_empty_query,
        "https://test/path?",
        "https://test/path?key=a%20b"
    );
    query_case!(
        query_after_trailing_separator,
        "https://test/path?first=1&",
        "https://test/path?first=1&key=a%20b"
    );
    query_case!(
        ampersand_in_path_is_not_a_query,
        "https://test/path&",
        "https://test/path&?key=a%20b"
    );

    #[test]
    fn no_enabled_params_preserve_url_exactly() {
        let base = "https://test/path?existing=1#fragment";
        assert_eq!(build_url_with_params(base, &[], None), base);
        assert_eq!(
            build_url_with_params(
                base,
                &[KeyValue {
                    enabled: false,
                    ..KeyValue::new("key", "value")
                }],
                None
            ),
            base
        );
    }
}

#[cfg(test)]
#[path = "../../tests/unit/http.rs"]
mod request_tests;

#[cfg(test)]
mod configuration_tests {
    use super::*;
    #[test]
    fn client_configuration_failure_becomes_a_transport_error() {
        let r = ApiRequest {
            url: "http://127.0.0.1:1".into(),
            settings: HttpSettings {
                timeout_ms: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(HttpService::default()
            .execute(&r, &Cancellation::default())
            .error
            .unwrap()
            .contains("Timeout must"));
    }
}

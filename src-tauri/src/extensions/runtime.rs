use crate::diagnostics::{log_error, log_info, log_warn};
use crate::extensions::dom::{select_all_json, select_first_json};
use crate::extensions::models::{
    ExtDetail, ExtEpisode, ExtInstalledEntry, ExtPrefEntry, ExtSearchItem, ExtSearchPage,
    ExtSubtitle, ExtVideoSource,
};
use crate::extensions::unpack::{
    b64_decode, b64_encode, decrypt_aes_cbc, decrypt_aes_cryptojs, encrypt_aes_cbc,
    encrypt_aes_cryptojs, hmac_sha256_hex, md5_hex, sha256_hex, unpack_js, url_decode, url_encode,
};
use crate::repo::{sanitize_headers, validate_http_url, validate_public_http_url};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const JS_TIMEOUT_SECS: u64 = 20;
const JS_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;
const JS_MAX_STACK_BYTES: usize = 1024 * 1024;

const BOOTSTRAP_SHIM: &str = r#"
class Element {
  constructor(node) {
    this._node = node && typeof node === "object" ? node : {};
  }
  get text() { return this._node.text || ""; }
  get outerHtml() { return this._node.outerHtml || ""; }
  get innerHtml() { return this._node.innerHtml || ""; }
  get getHref() { return this.attr("href"); }
  get getSrc() { return this.attr("src"); }
  attr(name) {
    if (!this._node.attrs || !name) return "";
    const val = this._node.attrs[String(name)];
    return val === undefined || val === null ? "" : String(val);
  }
  select(css) {
    try {
      const arr = JSON.parse(__ext_dom_select(this.outerHtml, String(css || "")));
      return Array.isArray(arr) ? arr.map((n) => new Element(n)) : [];
    } catch (_) {
      return [];
    }
  }
  selectFirst(css) {
    try {
      const obj = JSON.parse(__ext_dom_select_first(this.outerHtml, String(css || "")));
      return obj ? new Element(obj) : null;
    } catch (_) {
      return null;
    }
  }
}

class Document extends Element {
  constructor(html) {
    const raw = html === undefined || html === null ? "" : String(html);
    super({ outerHtml: raw, innerHtml: raw, text: "", attrs: {} });
  }
}

class Client {
  constructor() {}
  _request(method, url, headers, body) {
    const hdrJson = headers && typeof headers === "object" ? JSON.stringify(headers) : "{}";
    const bodyStr = body === undefined || body === null
      ? ""
      : (typeof body === "string" ? body : JSON.stringify(body));
    const raw = __ext_http(method, String(url || ""), hdrJson, bodyStr);
    const parsed = JSON.parse(raw);
    if (parsed && parsed.__error) {
      throw new Error(parsed.__error);
    }
    return parsed;
  }
  get(url, headers) {
    return this._request("GET", url, headers, "");
  }
  post(url, headers, body) {
    return this._request("POST", url, headers, body);
  }
}

class SharedPreferences {
  constructor() {}
  get(key) {
    const k = String(key || "");
    const raw = __ext_pref_get(k);
    if (raw && raw !== "undefined") {
      try { return JSON.parse(raw); } catch (_) { return raw; }
    }
    const defaults = globalThis.__WINSTREAM_PREF_DEFAULTS__;
    if (defaults && Object.prototype.hasOwnProperty.call(defaults, k)) {
      return defaults[k];
    }
    return null;
  }
  set(key, value) {
    __ext_pref_set(String(key || ""), JSON.stringify(value === undefined ? null : value));
  }
  getString(key) {
    const v = this.get(key);
    return v === null || v === undefined ? "" : String(v);
  }
  setString(key, value) {
    this.set(key, value === undefined || value === null ? "" : String(value));
  }
}

function __wsSeedPrefDefaults(ext) {
  const defaults = {};
  try {
    const prefs = ext && typeof ext.getSourcePreferences === "function"
      ? ext.getSourcePreferences()
      : [];
    if (Array.isArray(prefs)) {
      for (const item of prefs) {
        if (!item || !item.key) continue;
        if (item.editTextPreference) {
          const et = item.editTextPreference;
          defaults[item.key] = et.value !== undefined ? et.value : (et.text !== undefined ? et.text : "");
        } else if (item.switchPreferenceCompat) {
          defaults[item.key] = Boolean(item.switchPreferenceCompat.value);
        } else if (item.listPreference) {
          const lp = item.listPreference;
          const vals = Array.isArray(lp.entryValues) ? lp.entryValues : [];
          const idx = typeof lp.valueIndex === "number" ? lp.valueIndex : 0;
          defaults[item.key] = vals[idx] !== undefined ? vals[idx] : (vals[0] !== undefined ? vals[0] : "");
        } else if (item.multiSelectListPreference) {
          const mp = item.multiSelectListPreference;
          defaults[item.key] = Array.isArray(mp.values) ? mp.values : [];
        }
      }
    }
  } catch (_) {
    // Some extensions throw "getSourcePreferences not implemented"; ignore safely.
  }
  globalThis.__WINSTREAM_PREF_DEFAULTS__ = defaults;
}

class MProvider {
  constructor() {
    this.source = globalThis.__WINSTREAM_SOURCE__ || {};
  }
  get supportsLatest() { return false; }
  async getPopular(_page) { return { list: [], hasNextPage: false }; }
  async getLatestUpdates(_page) { return { list: [], hasNextPage: false }; }
  async search(_query, _page, _filters) { return { list: [], hasNextPage: false }; }
  async getDetail(_url) { return { name: "", imageUrl: "", description: "", genre: [], chapters: [] }; }
  async getVideoList(_url) { return []; }
  getFilterList() { return []; }
  getSourcePreferences() { return []; }
}

const base64 = {
  encode: (s) => __ext_b64_encode(String(s ?? "")),
  decode: (s) => __ext_b64_decode(String(s ?? "")),
};
function btoa(s) { return __ext_b64_encode(String(s ?? "")); }
function atob(s) { return __ext_b64_decode(String(s ?? "")); }
function unpackJs(s) { return __ext_unpack_js(String(s ?? "")); }
function urlEncode(s) { return __ext_url_encode(String(s ?? "")); }
function urlDecode(s) { return __ext_url_decode(String(s ?? "")); }
function decryptAESCryptoJS(data, pass) { return __ext_aes_cj_dec(String(data ?? ""), String(pass ?? "")); }
function encryptAESCryptoJS(data, pass) { return __ext_aes_cj_enc(String(data ?? ""), String(pass ?? "")); }

const Crypto = {
  md5: (s) => __ext_md5(String(s ?? "")),
  sha256: (s) => __ext_sha256(String(s ?? "")),
  hmacSha256: (key, msg) => __ext_hmac_sha256(String(key ?? ""), String(msg ?? "")),
  decryptAESCryptoJS,
  encryptAESCryptoJS,
  decryptAESCBC: (data, key, iv) => __ext_aes_cbc_dec(String(data ?? ""), String(key ?? ""), String(iv ?? "")),
  encryptAESCBC: (data, key, iv) => __ext_aes_cbc_enc(String(data ?? ""), String(key ?? ""), String(iv ?? "")),
};

class URLSearchParams {
  constructor(init) {
    this._pairs = [];
    if (typeof init === "string") {
      const cleaned = init.startsWith("?") ? init.slice(1) : init;
      if (cleaned) {
        for (const part of cleaned.split("&")) {
          if (!part) continue;
          const idx = part.indexOf("=");
          if (idx === -1) {
            this._pairs.push([urlDecode(part), ""]);
          } else {
            this._pairs.push([urlDecode(part.slice(0, idx)), urlDecode(part.slice(idx + 1))]);
          }
        }
      }
    } else if (init && typeof init === "object") {
      for (const k of Object.keys(init)) {
        this._pairs.push([String(k), String(init[k])]);
      }
    }
  }
  get(key) {
    const k = String(key);
    const found = this._pairs.find((p) => p[0] === k);
    return found ? found[1] : null;
  }
  set(key, value) {
    const k = String(key);
    const v = String(value);
    this._pairs = this._pairs.filter((p) => p[0] !== k);
    this._pairs.push([k, v]);
  }
  append(key, value) { this._pairs.push([String(key), String(value)]); }
  has(key) { return this._pairs.some((p) => p[0] === String(key)); }
  toString() {
    return this._pairs.map(([k, v]) => `${urlEncode(k)}=${urlEncode(v)}`).join("&");
  }
}

class URL {
  constructor(input, base) {
    let raw = String(input || "").trim();
    if (base && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(raw)) {
      const b = String(base).trim();
      if (raw.startsWith("/")) {
        const m = /^([a-zA-Z][a-zA-Z0-9+.-]*:\/\/[^/?#]+)/.exec(b);
        raw = (m ? m[1] : b.replace(/\/+$/, "")) + raw;
      } else {
        raw = b.replace(/\/[^/?#]*([?#].*)?$/, "/") + raw;
      }
    }
    const m = /^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/([^/?#]+)(\/[^?#]*)?(\?[^#]*)?(#.*)?$/.exec(raw);
    this.href = raw;
    this.protocol = m ? m[1] : "";
    this.host = m ? m[2] : "";
    this.hostname = this.host.split(":")[0];
    this.origin = m ? `${m[1]}//${m[2]}` : "";
    this.pathname = (m && m[3]) || "/";
    this.search = (m && m[4]) || "";
    this.hash = (m && m[5]) || "";
    this.searchParams = new URLSearchParams(this.search);
  }
  toString() {
    const q = this.searchParams.toString();
    return `${this.origin}${this.pathname}${q ? `?${q}` : ""}${this.hash}`;
  }
}

const console = {
  log: (...args) => __ext_log("info", args.map(String).join(" ")),
  info: (...args) => __ext_log("info", args.map(String).join(" ")),
  warn: (...args) => __ext_log("warn", args.map(String).join(" ")),
  error: (...args) => __ext_log("error", args.map(String).join(" ")),
};

if (!String.prototype.substringBefore) {
  String.prototype.substringBefore = function(delim) {
    const idx = this.indexOf(delim);
    return idx === -1 ? String(this) : this.slice(0, idx);
  };
}
if (!String.prototype.substringAfter) {
  String.prototype.substringAfter = function(delim) {
    const idx = this.indexOf(delim);
    return idx === -1 ? String(this) : this.slice(idx + String(delim).length);
  };
}
if (!String.prototype.substringBetween) {
  String.prototype.substringBetween = function(left, right) {
    const s = this.indexOf(left);
    if (s === -1) return "";
    const after = s + String(left).length;
    const e = this.indexOf(right, after);
    return e === -1 ? "" : this.slice(after, e);
  };
}
"#;

pub fn build_extension_http_client() -> Result<Client, String> {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 8 {
            return attempt.error("Too many redirects");
        }
        if let Err(msg) = validate_public_http_url(attempt.url().as_str(), "redirect url") {
            return attempt.error(msg);
        }
        attempt.follow()
    });
    Client::builder()
        .cookie_store(true)
        .redirect(redirect_policy)
        .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| format!("Failed to build extension HTTP client: {e}"))
}

fn load_prefs(path: &PathBuf) -> HashMap<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<HashMap<String, Value>>(&raw).ok())
        .unwrap_or_default()
}

fn save_prefs(path: &PathBuf, map: &HashMap<String, Value>) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(map) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json.as_bytes()).is_ok() {
            if fs::rename(&tmp, path).is_ok() {
                return;
            }
            let _ = fs::remove_file(&tmp);
        }
        let _ = fs::write(path, json.as_bytes());
    }
}

type CookieJarMap = HashMap<String, HashMap<String, String>>;

struct ExtHttpCtx<'a> {
    handle: &'a tokio::runtime::Handle,
    client: &'a Client,
    override_cookie: Option<&'a str>,
    override_ua: Option<&'a str>,
    cookies_arc: Option<&'a Arc<Mutex<CookieJarMap>>>,
    cookies_path: Option<&'a std::path::Path>,
}

fn derive_cookies_path(prefs_path: &std::path::Path) -> Option<PathBuf> {
    let fname = prefs_path.file_name()?;
    let ext_root = prefs_path.parent()?.parent()?;
    Some(ext_root.join("cookies").join(fname))
}

fn load_cookie_jar(path: &std::path::Path) -> CookieJarMap {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_cookie_jar(path: &std::path::Path, jar: &CookieJarMap) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(jar) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json.as_bytes()).is_ok() && fs::rename(&tmp, path).is_ok() {
            return;
        }
        let _ = fs::remove_file(&tmp);
        let _ = fs::write(path, json.as_bytes());
    }
}

fn format_ext_network_error(host: &str, err: &reqwest::Error) -> String {
    let target = if host.trim().is_empty() {
        "upstream host"
    } else {
        host.trim()
    };
    if err.is_timeout() {
        return format!("Request to {target} timed out");
    }
    if err.is_connect() {
        let lower = err.to_string().to_ascii_lowercase();
        if lower.contains("dns")
            || lower.contains("resolve")
            || lower.contains("no such host")
            || lower.contains("failed to lookup")
        {
            return format!("Could not resolve host {target}");
        }
        return format!("Could not connect to {target}");
    }
    if err.is_redirect() {
        return format!("Redirect blocked for {target}");
    }
    let clean = crate::diagnostics::redact_secrets(&err.to_string());
    let truncated: String = clean.chars().take(180).collect();
    format!("Network error contacting {target}: {truncated}")
}

fn perform_http_sync(
    ctx: &ExtHttpCtx<'_>,
    method: &str,
    url: &str,
    headers_json: &str,
    body: &str,
) -> String {
    let handle = ctx.handle;
    let client = ctx.client;
    let override_cookie = ctx.override_cookie;
    let override_ua = ctx.override_ua;
    let cookies_arc = ctx.cookies_arc;
    let cookies_path = ctx.cookies_path;
    let valid_url = match validate_public_http_url(url, "extension HTTP url") {
        Ok(u) => u,
        Err(e) => return serde_json::json!({ "__error": e }).to_string(),
    };
    let host_key = reqwest::Url::parse(&valid_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
        .unwrap_or_default();
    let parsed_headers: HashMap<String, String> =
        serde_json::from_str(headers_json).unwrap_or_default();
    let mut header_map = HeaderMap::new();
    let mut has_ua = false;
    let mut existing_cookie = String::new();
    if let Ok(clean) = sanitize_headers(&parsed_headers) {
        for (k, v) in clean {
            if k.eq_ignore_ascii_case("user-agent") {
                has_ua = true;
            }
            if k.eq_ignore_ascii_case("cookie") {
                existing_cookie = v.clone();
            }
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(&v),
            ) {
                header_map.insert(name, val);
            }
        }
    }
    if !has_ua {
        if let Some(ua) = override_ua.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(val) = HeaderValue::from_str(ua) {
                header_map.insert(reqwest::header::USER_AGENT, val);
            }
        }
    }
    let mut cookie_parts: Vec<String> = Vec::new();
    if !existing_cookie.is_empty() {
        cookie_parts.push(existing_cookie);
    }
    if let Some(ck) = override_cookie.map(str::trim).filter(|s| !s.is_empty()) {
        cookie_parts.push(ck.to_string());
    }
    if let Some(jar_arc) = cookies_arc {
        if !host_key.is_empty() {
            if let Ok(jar) = jar_arc.lock() {
                if let Some(domain_cookies) = jar.get(&host_key) {
                    for (k, v) in domain_cookies {
                        cookie_parts.push(format!("{k}={v}"));
                    }
                }
            }
        }
    }
    if !cookie_parts.is_empty() {
        if let Ok(val) = HeaderValue::from_str(&cookie_parts.join("; ")) {
            header_map.insert(reqwest::header::COOKIE, val);
        }
    }

    let req = if method.eq_ignore_ascii_case("POST") {
        client
            .post(&valid_url)
            .headers(header_map)
            .timeout(Duration::from_secs(8))
            .body(body.to_string())
    } else {
        client
            .get(&valid_url)
            .headers(header_map)
            .timeout(Duration::from_secs(8))
    };

    let err_host = host_key.clone();
    let result = handle.block_on(async move {
        let resp = req
            .send()
            .await
            .map_err(|e| format_ext_network_error(&err_host, &e))?;
        let status_code = resp.status().as_u16();
        let mut resp_headers = HashMap::new();
        let mut set_cookies: Vec<String> = Vec::new();
        for (k, v) in resp.headers() {
            if let Ok(vs) = v.to_str() {
                if k.as_str().eq_ignore_ascii_case("set-cookie") {
                    set_cookies.push(vs.to_string());
                }
                resp_headers.insert(k.as_str().to_string(), vs.to_string());
            }
        }
        let resp_body = resp
            .text()
            .await
            .map_err(|e| format!("Failed reading response body: {e}"))?;
        Ok::<_, String>((status_code, resp_body, resp_headers, set_cookies))
    });

    match result {
        Ok((status_code, resp_body, resp_headers, set_cookies)) => {
            if !set_cookies.is_empty() && !host_key.is_empty() {
                if let (Some(jar_arc), Some(cpath)) = (cookies_arc, cookies_path) {
                    if let Ok(mut jar) = jar_arc.lock() {
                        let entry = jar.entry(host_key).or_default();
                        let mut changed = false;
                        for sc in set_cookies {
                            if let Some(pair) = sc.split(';').next() {
                                if let Some((ck, cv)) = pair.split_once('=') {
                                    let ck_t = ck.trim();
                                    let cv_t = cv.trim();
                                    if !ck_t.is_empty() && !cv_t.is_empty() && cv_t != "deleted" {
                                        entry.insert(ck_t.to_string(), cv_t.to_string());
                                        changed = true;
                                    }
                                }
                            }
                        }
                        if changed {
                            save_cookie_jar(cpath, &jar);
                        }
                    }
                }
            }
            serde_json::json!({
                "statusCode": status_code,
                "body": resp_body,
                "headers": resp_headers,
            })
            .to_string()
        }
        Err(e) => serde_json::json!({ "__error": e }).to_string(),
    }
}

pub async fn run_extension_call(
    http_client: Client,
    script_source: String,
    manifest: ExtInstalledEntry,
    prefs_path: PathBuf,
    call_expr_js: String,
) -> Result<Value, String> {
    let tokio_handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        execute_in_quickjs(
            &tokio_handle,
            http_client,
            &script_source,
            &manifest,
            &prefs_path,
            &call_expr_js,
        )
    })
    .await
    .map_err(|e| format!("Extension worker panicked: {e}"))?
}

fn execute_in_quickjs(
    tokio_handle: &tokio::runtime::Handle,
    http_client: Client,
    script_source: &str,
    manifest: &ExtInstalledEntry,
    prefs_path: &PathBuf,
    call_expr_js: &str,
) -> Result<Value, String> {
    let prefs_map = Arc::new(Mutex::new(load_prefs(prefs_path)));

    let deadline = Instant::now() + Duration::from_secs(JS_TIMEOUT_SECS);
    let runtime = Runtime::new().map_err(|e| format!("QuickJS init failed: {e}"))?;
    runtime.set_memory_limit(JS_MEMORY_LIMIT_BYTES);
    runtime.set_max_stack_size(JS_MAX_STACK_BYTES);
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));

    let context = Context::full(&runtime).map_err(|e| format!("QuickJS context failed: {e}"))?;

    let source_json = serde_json::json!({
        "id": manifest.id,
        "name": manifest.name,
        "version": manifest.version,
        "lang": manifest.lang,
        "iconUrl": manifest.icon_url,
        "baseUrl": manifest.base_url,
        "sourceCodeUrl": manifest.source_code_url,
        "isNsfw": manifest.is_nsfw,
        "hasCloudflare": manifest.has_cloudflare,
    })
    .to_string();

    let result_json: String = context.with(|ctx| -> Result<String, String> {
        let globals = ctx.globals();

        let http_handle = tokio_handle.clone();
        let http_cli = http_client.clone();
        let http_prefs = prefs_map.clone();
        let cookies_path = derive_cookies_path(prefs_path);
        let cookies_arc = cookies_path
            .as_ref()
            .map(|p| Arc::new(Mutex::new(load_cookie_jar(p))));
        globals
            .set(
                "__ext_http",
                Function::new(
                    ctx.clone(),
                    move |method: String, url: String, hdrs: String, body: String| -> String {
                        let (ov_ck, ov_ua) = http_prefs
                            .lock()
                            .ok()
                            .map(|m| {
                                (
                                    m.get("__ws_cookie").and_then(|v| v.as_str()).map(str::to_string),
                                    m.get("__ws_user_agent").and_then(|v| v.as_str()).map(str::to_string),
                                )
                            })
                            .unwrap_or((None, None));
                        let http_ctx = ExtHttpCtx {
                            handle: &http_handle,
                            client: &http_cli,
                            override_cookie: ov_ck.as_deref(),
                            override_ua: ov_ua.as_deref(),
                            cookies_arc: cookies_arc.as_ref(),
                            cookies_path: cookies_path.as_deref(),
                        };
                        perform_http_sync(&http_ctx, &method, &url, &hdrs, &body)
                    },
                )
                .map_err(|e| format!("Bind __ext_http failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_http failed: {e}"))?;

        globals
            .set(
                "__ext_dom_select",
                Function::new(ctx.clone(), |html: String, css: String| -> String {
                    select_all_json(&html, &css)
                })
                .map_err(|e| format!("Bind __ext_dom_select failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_dom_select failed: {e}"))?;

        globals
            .set(
                "__ext_dom_select_first",
                Function::new(ctx.clone(), |html: String, css: String| -> String {
                    select_first_json(&html, &css)
                })
                .map_err(|e| format!("Bind __ext_dom_select_first failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_dom_select_first failed: {e}"))?;

        let prefs_get_arc = prefs_map.clone();
        globals
            .set(
                "__ext_pref_get",
                Function::new(ctx.clone(), move |key: String| -> String {
                    prefs_get_arc
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&key).cloned())
                        .and_then(|v| serde_json::to_string(&v).ok())
                        .unwrap_or_default()
                })
                .map_err(|e| format!("Bind __ext_pref_get failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_pref_get failed: {e}"))?;

        let prefs_set_arc = prefs_map.clone();
        let prefs_file = prefs_path.clone();
        globals
            .set(
                "__ext_pref_set",
                Function::new(ctx.clone(), move |key: String, raw_val: String| {
                    let parsed = serde_json::from_str::<Value>(&raw_val)
                        .unwrap_or(Value::String(raw_val));
                    if let Ok(mut guard) = prefs_set_arc.lock() {
                        guard.insert(key, parsed);
                        save_prefs(&prefs_file, &guard);
                    }
                })
                .map_err(|e| format!("Bind __ext_pref_set failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_pref_set failed: {e}"))?;

        globals
            .set(
                "__ext_b64_encode",
                Function::new(ctx.clone(), |s: String| b64_encode(&s))
                    .map_err(|e| format!("Bind __ext_b64_encode failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_b64_encode failed: {e}"))?;
        globals
            .set(
                "__ext_b64_decode",
                Function::new(ctx.clone(), |s: String| b64_decode(&s))
                    .map_err(|e| format!("Bind __ext_b64_decode failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_b64_decode failed: {e}"))?;
        globals
            .set(
                "__ext_url_encode",
                Function::new(ctx.clone(), |s: String| url_encode(&s))
                    .map_err(|e| format!("Bind __ext_url_encode failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_url_encode failed: {e}"))?;
        globals
            .set(
                "__ext_url_decode",
                Function::new(ctx.clone(), |s: String| url_decode(&s))
                    .map_err(|e| format!("Bind __ext_url_decode failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_url_decode failed: {e}"))?;
        globals
            .set(
                "__ext_unpack_js",
                Function::new(ctx.clone(), |s: String| unpack_js(&s))
                    .map_err(|e| format!("Bind __ext_unpack_js failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_unpack_js failed: {e}"))?;
        globals
            .set(
                "__ext_md5",
                Function::new(ctx.clone(), |s: String| md5_hex(&s))
                    .map_err(|e| format!("Bind __ext_md5 failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_md5 failed: {e}"))?;
        globals
            .set(
                "__ext_sha256",
                Function::new(ctx.clone(), |s: String| sha256_hex(&s))
                    .map_err(|e| format!("Bind __ext_sha256 failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_sha256 failed: {e}"))?;
        globals
            .set(
                "__ext_hmac_sha256",
                Function::new(ctx.clone(), |k: String, m: String| hmac_sha256_hex(&k, &m))
                    .map_err(|e| format!("Bind __ext_hmac_sha256 failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_hmac_sha256 failed: {e}"))?;
        globals
            .set(
                "__ext_aes_cj_dec",
                Function::new(ctx.clone(), |ct: String, p: String| {
                    decrypt_aes_cryptojs(&ct, &p)
                })
                .map_err(|e| format!("Bind __ext_aes_cj_dec failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_aes_cj_dec failed: {e}"))?;
        globals
            .set(
                "__ext_aes_cj_enc",
                Function::new(ctx.clone(), |pt: String, p: String| {
                    encrypt_aes_cryptojs(&pt, &p)
                })
                .map_err(|e| format!("Bind __ext_aes_cj_enc failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_aes_cj_enc failed: {e}"))?;
        globals
            .set(
                "__ext_aes_cbc_dec",
                Function::new(ctx.clone(), |ct: String, k: String, iv: String| {
                    decrypt_aes_cbc(&ct, &k, &iv)
                })
                .map_err(|e| format!("Bind __ext_aes_cbc_dec failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_aes_cbc_dec failed: {e}"))?;
        globals
            .set(
                "__ext_aes_cbc_enc",
                Function::new(ctx.clone(), |pt: String, k: String, iv: String| {
                    encrypt_aes_cbc(&pt, &k, &iv)
                })
                .map_err(|e| format!("Bind __ext_aes_cbc_enc failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_aes_cbc_enc failed: {e}"))?;

        let ext_label = manifest.name.clone();
        globals
            .set(
                "__ext_log",
                Function::new(ctx.clone(), move |level: String, msg: String| {
                    let line = format!("[{ext_label}] {msg}");
                    match level.as_str() {
                        "error" => log_error("ext", line),
                        "warn" => log_warn("ext", line),
                        _ => log_info("ext", line),
                    }
                })
                .map_err(|e| format!("Bind __ext_log failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_log failed: {e}"))?;

        let init_source = format!("globalThis.__WINSTREAM_SOURCE__ = {source_json};\n");
        ctx.eval::<(), _>(init_source.as_str())
            .catch(&ctx)
            .map_err(|e| format!("Extension source init failed: {e}"))?;

        ctx.eval::<(), _>(BOOTSTRAP_SHIM)
            .catch(&ctx)
            .map_err(|e| format!("Extension shim init failed: {e}"))?;

        ctx.eval::<(), _>(script_source)
            .catch(&ctx)
            .map_err(|e| format!("Extension script failed to load: {e}"))?;

        let wrapper = format!(
            r#"
globalThis.__ws_done = false;
globalThis.__ws_ok = null;
globalThis.__ws_err = null;
globalThis.__ws_err_stack = null;
Promise.resolve()
  .then(() => {{
    if (typeof DefaultExtension === "undefined") {{
      throw new Error("Extension does not define class DefaultExtension");
    }}
    const __manifestSrc = globalThis.__WINSTREAM_SOURCE__ || {{}};
    let __scriptSrc = {{}};
    try {{
      if (typeof mangayomiSources !== "undefined" && Array.isArray(mangayomiSources) && mangayomiSources.length > 0 && mangayomiSources[0] && typeof mangayomiSources[0] === "object") {{
        __scriptSrc = mangayomiSources[0];
      }}
    }} catch (_) {{}}
    const __mergedSource = Object.assign({{}}, __scriptSrc, __manifestSrc);
    if (!__mergedSource.apiUrl && __scriptSrc.apiUrl) {{
      __mergedSource.apiUrl = __scriptSrc.apiUrl;
    }}
    globalThis.__WINSTREAM_SOURCE__ = __mergedSource;
    const __ext = new DefaultExtension();
    __ext.source = Object.assign({{}}, __mergedSource, __ext.source || {{}});
    __wsSeedPrefDefaults(__ext);
    return ({call_expr_js});
  }})
  .then(
    (v) => {{
      globalThis.__ws_ok = JSON.stringify(v === undefined ? null : v);
      globalThis.__ws_done = true;
    }},
    (e) => {{
      const msg = e && typeof e === "object" && e.message ? String(e.message) : String(e);
      const stack = e && typeof e === "object" && e.stack ? String(e.stack) : "";
      globalThis.__ws_err = msg;
      globalThis.__ws_err_stack = stack;
      globalThis.__ws_done = true;
    }}
  );
"#
        );

        ctx.eval::<(), _>(wrapper.as_str())
            .catch(&ctx)
            .map_err(|e| format!("Extension invocation failed: {e}"))?;

        // Drain QuickJS microtask queue until promise settles (interrupt handler guards deadline)
        if let Err(err) = ctx.drain_jobs() {
            return Err(format!("Extension async job failed: {err}"));
        }
        if Instant::now() > deadline {
            return Err(format!(
                "Extension '{}' timed out after {JS_TIMEOUT_SECS}s",
                manifest.name
            ));
        }

        let err_msg: Option<String> = globals.get("__ws_err").ok().flatten();
        if let Some(err) = err_msg {
            let err_stack: Option<String> = globals.get("__ws_err_stack").ok().flatten();
            let stack_suffix = err_stack
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("\n{s}"))
                .unwrap_or_default();
            log_warn("ext", format!("[{}] {err}{stack_suffix}", manifest.name));
            return Err(err);
        }
        let ok_json: Option<String> = globals.get("__ws_ok").ok().flatten();
        ok_json.ok_or_else(|| "Extension did not return a value".to_string())
    })?;

    serde_json::from_str::<Value>(&result_json)
        .map_err(|e| format!("Extension returned invalid JSON payload: {e}"))
}

pub fn normalize_search_page(val: &Value) -> ExtSearchPage {
    let raw_list = val
        .get("list")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array());
    let mut items = Vec::new();
    if let Some(arr) = raw_list {
        for entry in arr {
            let name = entry
                .get("name")
                .or_else(|| entry.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let url = entry
                .get("link")
                .or_else(|| entry.get("url"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let poster_url = entry
                .get("imageUrl")
                .or_else(|| entry.get("posterUrl"))
                .or_else(|| entry.get("poster"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() && !url.is_empty() {
                items.push(ExtSearchItem {
                    name,
                    url,
                    poster_url,
                });
            }
        }
    }
    let has_next_page = val
        .get("hasNextPage")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    ExtSearchPage {
        items,
        has_next_page,
    }
}

pub fn normalize_detail(val: &Value, fallback_url: &str) -> ExtDetail {
    let name = val
        .get("name")
        .or_else(|| val.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let poster_url = val
        .get("imageUrl")
        .or_else(|| val.get("posterUrl"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let genres = val
        .get("genre")
        .or_else(|| val.get("genres"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let status = val.get("status").and_then(|v| v.as_i64());
    let url = val
        .get("link")
        .or_else(|| val.get("url"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_url)
        .to_string();

    let mut episodes = Vec::new();
    if let Some(arr) = val
        .get("chapters")
        .or_else(|| val.get("episodes"))
        .and_then(|v| v.as_array())
    {
        for ch in arr {
            let ep_name = ch
                .get("name")
                .or_else(|| ch.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let ep_url = ch
                .get("url")
                .or_else(|| ch.get("link"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !ep_url.is_empty() {
                episodes.push(ExtEpisode {
                    name: if ep_name.is_empty() {
                        ep_url.clone()
                    } else {
                        ep_name
                    },
                    url: ep_url,
                });
            }
        }
    }

    ExtDetail {
        name,
        poster_url,
        description,
        genres,
        status,
        url,
        episodes,
    }
}

pub fn normalize_video_list(val: &Value) -> Vec<ExtVideoSource> {
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in arr {
        let Some(raw_url) = entry
            .get("url")
            .or_else(|| entry.get("originalUrl"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Ok(url) = validate_http_url(raw_url, "extension video url") else {
            continue;
        };
        let quality = entry
            .get("quality")
            .and_then(|v| v.as_str())
            .unwrap_or("Auto")
            .trim()
            .to_string();

        let mut raw_headers = HashMap::new();
        if let Some(obj) = entry.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in obj {
                if let Some(vs) = v.as_str() {
                    raw_headers.insert(k.clone(), vs.to_string());
                }
            }
        }
        let headers: HashMap<String, String> = sanitize_headers(&raw_headers)
            .unwrap_or_default()
            .into_iter()
            .collect();

        let mut subtitles = Vec::new();
        if let Some(subs) = entry.get("subtitles").and_then(|v| v.as_array()) {
            for s in subs {
                let s_url = s
                    .get("file")
                    .or_else(|| s.get("url"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if validate_http_url(s_url, "subtitle").is_ok() {
                    let label = s
                        .get("label")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Subtitle")
                        .trim()
                        .to_string();
                    let lang = s
                        .get("lang")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    subtitles.push(ExtSubtitle {
                        url: s_url.to_string(),
                        label,
                        lang,
                    });
                }
            }
        }

        out.push(ExtVideoSource {
            url,
            quality: if quality.is_empty() {
                "Auto".to_string()
            } else {
                quality
            },
            headers,
            subtitles,
        });
    }
    out
}

pub fn normalize_preferences(val: &Value, saved: &HashMap<String, Value>) -> Vec<ExtPrefEntry> {
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(key) = item
            .get("key")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        if let Some(sw) = item.get("switchPreferenceCompat") {
            let default_val = sw.get("value").cloned().unwrap_or(Value::Bool(false));
            out.push(ExtPrefEntry {
                key: key.to_string(),
                kind: "switch".to_string(),
                title: sw.get("title").and_then(|v| v.as_str()).unwrap_or(key).to_string(),
                summary: sw.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                value: saved.get(key).cloned().unwrap_or(default_val),
                entries: Vec::new(),
                entry_values: Vec::new(),
            });
        } else if let Some(lp) = item.get("listPreference") {
            let entries: Vec<String> = lp
                .get("entries")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let entry_values: Vec<String> = lp
                .get("entryValues")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let idx = lp.get("valueIndex").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let default_val = entry_values
                .get(idx)
                .cloned()
                .map(Value::String)
                .unwrap_or(Value::String(String::new()));
            out.push(ExtPrefEntry {
                key: key.to_string(),
                kind: "list".to_string(),
                title: lp.get("title").and_then(|v| v.as_str()).unwrap_or(key).to_string(),
                summary: lp.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                value: saved.get(key).cloned().unwrap_or(default_val),
                entries,
                entry_values,
            });
        } else if let Some(mp) = item.get("multiSelectListPreference") {
            let entries: Vec<String> = mp
                .get("entries")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let entry_values: Vec<String> = mp
                .get("entryValues")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let default_val = mp.get("values").cloned().unwrap_or(Value::Array(Vec::new()));
            out.push(ExtPrefEntry {
                key: key.to_string(),
                kind: "multiSelect".to_string(),
                title: mp.get("title").and_then(|v| v.as_str()).unwrap_or(key).to_string(),
                summary: mp.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                value: saved.get(key).cloned().unwrap_or(default_val),
                entries,
                entry_values,
            });
        } else if let Some(et) = item.get("editTextPreference") {
            let default_val = et
                .get("value")
                .or_else(|| et.get("text"))
                .cloned()
                .unwrap_or(Value::String(String::new()));
            out.push(ExtPrefEntry {
                key: key.to_string(),
                kind: "text".to_string(),
                title: et.get("title").and_then(|v| v.as_str()).unwrap_or(key).to_string(),
                summary: et.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                value: saved.get(key).cloned().unwrap_or(default_val),
                entries: Vec::new(),
                entry_values: Vec::new(),
            });
        }
    }
    out
}

pub fn load_prefs_public(path: &PathBuf) -> HashMap<String, Value> {
    load_prefs(path)
}

pub fn save_prefs_public(path: &PathBuf, map: &HashMap<String, Value>) {
    save_prefs(path, map);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_manifest() -> ExtInstalledEntry {
        ExtInstalledEntry {
            id: "918273645".to_string(),
            name: "Test Ext".to_string(),
            version: "0.0.1".to_string(),
            lang: "en".to_string(),
            icon_url: String::new(),
            source_code_url: "https://example.invalid/ext.js".to_string(),
            base_url: "https://example.invalid".to_string(),
            is_nsfw: false,
            has_cloudflare: false,
            repo_url: "https://example.invalid/anime_index.json".to_string(),
            installed_at: 0,
            enabled: true,
            sha256: None,
            has_backup: false,
        }
    }

    #[tokio::test]
    async fn runs_mprovider_dom_prefs_and_helpers_in_sandbox() {
        let script = r#"
class DefaultExtension extends MProvider {
  async search(query, page, filters) {
    const doc = new Document('<div class="item"><a href="/show/1"><span>Hello</span></a></div>');
    const a = doc.selectFirst("div.item a");
    const sp = new SharedPreferences();
    sp.set("lastQuery", query);
    const saved = sp.get("lastQuery");
    const b = base64.decode(base64.encode(saved));
    const u = unpackJs("eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\\\\b'+c.toString(a)+'\\\\b','g'),k[c]);return p}('0',2,1,'ok'.split('|')))");
    return {
      list: [{ name: a.text + ":" + b + ":" + u, link: this.source.baseUrl + a.attr("href"), imageUrl: "" }],
      hasNextPage: false,
    };
  }
}
"#;
        let prefs = std::env::temp_dir().join(format!("ws_ext_prefs_{}.json", uuid::Uuid::new_v4()));
        let res = run_extension_call(
            build_extension_http_client().expect("http"),
            script.to_string(),
            dummy_manifest(),
            prefs.clone(),
            r#"__ext.search("naruto", 1, [])"#.to_string(),
        )
        .await
        .expect("run extension");
        let _ = fs::remove_file(&prefs);

        let page = normalize_search_page(&res);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name, "Hello:naruto:ok");
        assert_eq!(page.items[0].url, "https://example.invalid/show/1");
    }

    #[tokio::test]
    async fn aborts_malformed_script_without_panicking() {
        let prefs = std::env::temp_dir().join(format!("ws_ext_bad_{}.json", uuid::Uuid::new_v4()));
        let err = run_extension_call(
            build_extension_http_client().expect("http"),
            "class Broken { oops(".to_string(),
            dummy_manifest(),
            prefs,
            "__ext.search('a', 1, [])".to_string(),
        )
        .await
        .expect_err("should fail cleanly");
        assert!(err.contains("failed to load") || err.contains("SyntaxError"));
    }

    #[tokio::test]
    async fn merges_mangayomi_sources_api_url_and_pref_defaults_and_returns_clean_error_message() {
        let script = r#"
const mangayomiSources = [
  {
    name: "Test",
    baseUrl: "https://example.invalid",
    apiUrl: "https://api.example.test/v1"
  }
];
class DefaultExtension extends MProvider {
  async search(query, page, filters) {
    const sp = new SharedPreferences();
    return {
      list: [{
        name: [
          this.source.apiUrl,
          sp.get("base_override"),
          sp.get("lang_pref"),
          String(sp.get("ep_thumb")),
          sp.get("servers").join(","),
          sp.get("user_override")
        ].join("|"),
        link: "https://example.invalid/item/1",
        imageUrl: ""
      }],
      hasNextPage: false
    };
  }
  getSourcePreferences() {
    return [
      { key: "base_override", editTextPreference: { title: "Base", value: "https://default.test" } },
      { key: "lang_pref", listPreference: { title: "Lang", valueIndex: 1, entries: ["En", "Ro"], entryValues: ["en", "romaji"] } },
      { key: "ep_thumb", switchPreferenceCompat: { title: "Thumb", value: true } },
      { key: "servers", multiSelectListPreference: { title: "Servers", values: ["pahe", "kite"], entries: ["Pahe", "Kite"], entryValues: ["pahe", "kite"] } },
      { key: "user_override", editTextPreference: { title: "Override", value: "default_val" } }
    ];
  }
}
"#;
        let prefs_path = std::env::temp_dir().join(format!("ws_ext_defaults_{}.json", uuid::Uuid::new_v4()));
        let mut initial = HashMap::new();
        initial.insert("user_override".to_string(), Value::String("custom_val".to_string()));
        save_prefs(&prefs_path, &initial);

        let res = run_extension_call(
            build_extension_http_client().expect("http"),
            script.to_string(),
            dummy_manifest(),
            prefs_path.clone(),
            r#"__ext.search("q", 1, [])"#.to_string(),
        )
        .await
        .expect("run extension");
        let _ = fs::remove_file(&prefs_path);

        let page = normalize_search_page(&res);
        assert_eq!(page.items.len(), 1);
        assert_eq!(
            page.items[0].name,
            "https://api.example.test/v1|https://default.test|romaji|true|pahe,kite|custom_val"
        );

        let prefs_ui = normalize_preferences(
            &serde_json::json!([
                { "key": "base_override", "editTextPreference": { "title": "Base", "value": "https://default.test" } }
            ]),
            &HashMap::new(),
        );
        assert_eq!(prefs_ui[0].value, Value::String("https://default.test".to_string()));

        // Verify QuickJS rejection returns clean message without eval_script stack frames
        let err_script = r#"
class DefaultExtension extends MProvider {
  _request() { throw new Error("Could not resolve host animetsu.bz"); }
  async search() { return this._request(); }
}
"#;
        let err_prefs = std::env::temp_dir().join(format!("ws_ext_err_{}.json", uuid::Uuid::new_v4()));
        let err = run_extension_call(
            build_extension_http_client().expect("http"),
            err_script.to_string(),
            dummy_manifest(),
            err_prefs.clone(),
            r#"__ext.search("q", 1, [])"#.to_string(),
        )
        .await
        .expect_err("should fail with clean error");
        let _ = fs::remove_file(&err_prefs);
        assert_eq!(err, "Could not resolve host animetsu.bz");
        assert!(!err.contains("eval_script"));
        assert!(!err.contains("at _request"));
    }
}

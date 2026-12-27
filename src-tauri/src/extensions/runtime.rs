use crate::diagnostics::{log_error, log_info, log_warn};
use crate::extensions::dom::{parse_dom_tree_json, select_all_json, select_first_json};
use crate::extensions::models::{
    ExtDetail, ExtEpisode, ExtInstalledEntry, ExtPrefEntry, ExtSearchItem, ExtSearchPage,
    ExtSubtitle, ExtVideoSource,
};
use crate::extensions::unpack::{
    b64_decode, b64_encode, decrypt_aes_cbc, decrypt_aes_cryptojs, decrypt_aes_raw_hex,
    encrypt_aes_cbc, encrypt_aes_cryptojs, encrypt_aes_raw_hex, hmac_sha256_hex,
    hmac_sha256_raw_hex, md5_hex, md5_raw_hex, sha256_hex, sha256_raw_hex, unpack_js, url_decode,
    url_encode,
};
use crate::repo::{canonicalize_playback_header, validate_http_url, validate_public_http_url};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const JS_TIMEOUT_SECS: u64 = 25;
const JS_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;
const JS_MAX_STACK_BYTES: usize = 1024 * 1024;
const NUVIO_COMPAT_SHIM: &str = include_str!("nuvio_shim.js");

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
globalThis.btoa = function btoa(s) { return __ext_b64_encode(String(s ?? "")); };
globalThis.atob = function atob(s) { return __ext_b64_decode(String(s ?? "")); };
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

globalThis.URL = class URL {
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
};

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

pub fn build_no_redirect_http_client() -> Result<Client, String> {
    Client::builder()
        .cookie_store(false)
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| format!("Failed to build no-redirect extension HTTP client: {e}"))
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

const MAX_DOMAIN_OVERRIDES: usize = 256;

pub fn normalize_domain_override_key(raw: &str) -> Option<String> {
    let key: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if (2..=64).contains(&key.len()) {
        Some(key)
    } else {
        None
    }
}

fn insert_domain_override_entry(
    out: &mut HashMap<String, String>,
    raw_key: &str,
    raw_url: &str,
) -> Result<(), String> {
    if out.len() >= MAX_DOMAIN_OVERRIDES {
        return Err(format!(
            "Too many domain overrides (maximum {MAX_DOMAIN_OVERRIDES})"
        ));
    }
    let Some(key) = normalize_domain_override_key(raw_key) else {
        return Err(format!("Invalid domain override key '{raw_key}'"));
    };
    let clean_url = raw_url.trim().trim_end_matches('/');
    let valid = validate_public_http_url(clean_url, "domain override")?;
    let parsed = reqwest::Url::parse(&valid)
        .map_err(|e| format!("Invalid domain override URL '{clean_url}': {e}"))?;
    let Some(host) = parsed.host_str() else {
        return Err(format!("Domain override URL '{clean_url}' is missing a host"));
    };
    let origin = if let Some(port) = parsed.port() {
        format!("{}://{}:{port}", parsed.scheme(), host)
    } else {
        format!("{}://{}", parsed.scheme(), host)
    };
    out.insert(key, origin);
    Ok(())
}

fn try_parse_json_object_overrides(trimmed: &str) -> Option<Result<HashMap<String, String>, String>> {
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    let normalized = if let Some(pos) = trimmed.rfind('}') {
        let before = trimmed[..pos].trim_end();
        if let Some(stripped) = before.strip_suffix(',') {
            format!("{stripped}\n}}")
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };
    let val: Value = serde_json::from_str(&normalized).ok()?;
    let Value::Object(obj) = val else {
        return Some(Err("Domain overrides JSON must be an object".to_string()));
    };
    let mut out = HashMap::new();
    for (k, v) in obj {
        if let Some(url_str) = v.as_str() {
            if let Err(e) = insert_domain_override_entry(&mut out, &k, url_str) {
                return Some(Err(e));
            }
        }
    }
    Some(Ok(out))
}

fn split_lenient_override_items(trimmed: &str) -> Vec<&str> {
    let mut items = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l == "{" || l == "}" {
            continue;
        }
        // Also handle multiple `"key": "https://...", "key2": "https://..."` pairs on one line
        let mut start = 0usize;
        let bytes = l.as_bytes();
        let mut in_quotes = false;
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
                in_quotes = !in_quotes;
            } else if b == b',' && !in_quotes {
                let seg = l[start..i].trim();
                if !seg.is_empty() {
                    items.push(seg);
                }
                start = i + 1;
            }
            i += 1;
        }
        let tail = l[start..].trim();
        if !tail.is_empty() {
            items.push(tail);
        }
    }
    items
}

pub fn parse_domain_overrides_input(raw: &str) -> Result<HashMap<String, String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(HashMap::new());
    }
    if let Some(parsed) = try_parse_json_object_overrides(trimmed) {
        return parsed;
    }

    let mut out = HashMap::new();
    for item in split_lenient_override_items(trimmed) {
        let entry = item.trim().trim_end_matches(',').trim();
        if entry.is_empty() || entry == "{" || entry == "}" {
            continue;
        }
        let url_pos = entry
            .find("\"https://")
            .or_else(|| entry.find("\"http://"))
            .or_else(|| entry.find("'https://"))
            .or_else(|| entry.find("'http://"))
            .or_else(|| entry.find("https://"))
            .or_else(|| entry.find("http://"));
        let Some(pos) = url_pos else {
            continue;
        };
        let left = entry[..pos].trim().trim_end_matches(':').trim();
        let right = entry[pos..].trim();
        let key = left.trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
        let url = right.trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c.is_whitespace());
        if key.is_empty() || url.is_empty() {
            continue;
        }
        insert_domain_override_entry(&mut out, key, url)?;
    }

    if out.is_empty() {
        return Err("No valid \"name\": \"https://...\" domain entries found".to_string());
    }
    Ok(out)
}

fn is_protected_override_host(lower_host: &str) -> bool {
    const PROTECTED: &[&str] = &[
        "themoviedb.org",
        "github.com",
        "githubusercontent.com",
        "r2.cloudflarestorage.com",
        "r2.dev",
        "pixeldrain.dev",
        "pixeldrain.com",
        "pixeldrain.net",
        "googleusercontent.com",
        "strem.io",
        "simkl.com",
        "wyzie.ru",
        "wyzie.io",
        "enc-dec.app",
        "cloudflare.com",
        "google.com",
        "wasabisys.com",
        "amazonaws.com",
        "backblazeb2.com",
    ];
    PROTECTED
        .iter()
        .any(|dom| lower_host == *dom || lower_host.ends_with(&format!(".{dom}")))
}

fn is_mirror_subdomain_label(label: &str) -> bool {
    let l = label.to_ascii_lowercase();
    if l == "www" {
        return true;
    }
    if l.bytes().all(|b| b.is_ascii_digit()) && !l.is_empty() {
        return true;
    }
    if let Some(rest) = l.strip_prefix("www") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    if let Some(rest) = l.strip_prefix("ww") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    for prefix in ["new", "hd", "old", "m"] {
        if let Some(rest) = l.strip_prefix(prefix) {
            if rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    for prefix in ["v", "s", "w"] {
        if let Some(rest) = l.strip_prefix(prefix) {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn extract_brand_norm(host: &str) -> Option<String> {
    let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() < 2 {
        return None;
    }
    let norm: String = labels[labels.len() - 2]
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if norm.len() >= 4 {
        Some(norm)
    } else {
        None
    }
}

fn override_brand_matches(brand_norm: &str, key: &str, target_base: &str) -> bool {
    if key.len() < 4 {
        return false;
    }
    if brand_norm == key {
        return true;
    }
    if key.len() >= 5
        && (brand_norm == format!("{key}s")
            || brand_norm == format!("{key}z")
            || key == format!("{brand_norm}s")
            || key == format!("{brand_norm}z")
            || brand_norm.trim_start_matches(|c: char| c.is_ascii_digit()) == key)
    {
        return true;
    }
    if let Ok(target_url) = reqwest::Url::parse(target_base) {
        if let Some(target_host) = target_url.host_str() {
            if let Some(target_brand) = extract_brand_norm(&target_host.to_ascii_lowercase()) {
                if target_brand.len() >= 5 && target_brand == brand_norm {
                    return true;
                }
            }
        }
    }
    false
}

pub fn rewrite_url_with_domain_overrides(
    raw_url: &str,
    overrides: &HashMap<String, String>,
) -> String {
    if overrides.is_empty() {
        return raw_url.to_string();
    }
    let Ok(parsed) = reqwest::Url::parse(raw_url.trim()) else {
        return raw_url.to_string();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return raw_url.to_string();
    }
    let Some(host_raw) = parsed.host_str() else {
        return raw_url.to_string();
    };
    let host = host_raw.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.parse::<std::net::IpAddr>().is_ok() {
        return raw_url.to_string();
    }
    if is_protected_override_host(&host) {
        return raw_url.to_string();
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return raw_url.to_string();
    }
    if labels.len() >= 3
        && !labels[..labels.len() - 2]
            .iter()
            .all(|lbl| is_mirror_subdomain_label(lbl))
    {
        return raw_url.to_string();
    }
    let Some(brand_norm) = extract_brand_norm(&host) else {
        return raw_url.to_string();
    };
    let matched_target = overrides
        .iter()
        .find(|(key, target_base)| override_brand_matches(&brand_norm, key, target_base))
        .map(|(_, target_base)| target_base.as_str());
    let Some(target_base) = matched_target else {
        return raw_url.to_string();
    };
    let Ok(target) = reqwest::Url::parse(target_base) else {
        return raw_url.to_string();
    };
    let Some(target_host) = target.host_str() else {
        return raw_url.to_string();
    };
    let same_host = target_host.eq_ignore_ascii_case(host_raw);
    let same_scheme = target.scheme().eq_ignore_ascii_case(parsed.scheme());
    let same_port = target.port() == parsed.port();
    if same_host && same_scheme && same_port {
        return raw_url.to_string();
    }
    let mut rewritten = parsed.clone();
    if rewritten.set_scheme(target.scheme()).is_err() {
        return raw_url.to_string();
    }
    if rewritten.set_host(Some(target_host)).is_err() {
        return raw_url.to_string();
    }
    if rewritten.set_port(target.port()).is_err() {
        return raw_url.to_string();
    }
    rewritten.to_string()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtHttpTelemetry {
    pub upstream_2xx: u32,
    pub upstream_hard_fail: u32,
    pub last_fail_code: Option<u16>,
}

#[derive(Default)]
struct ExtHttpStatsAtomic {
    upstream_2xx: AtomicU32,
    upstream_hard_fail: AtomicU32,
    last_fail_code: AtomicU16,
}

impl ExtHttpStatsAtomic {
    fn snapshot(&self) -> ExtHttpTelemetry {
        let code = self.last_fail_code.load(Ordering::Relaxed);
        ExtHttpTelemetry {
            upstream_2xx: self.upstream_2xx.load(Ordering::Relaxed),
            upstream_hard_fail: self.upstream_hard_fail.load(Ordering::Relaxed),
            last_fail_code: (code != 0).then_some(code),
        }
    }
}

pub struct NuvioExecReport {
    pub value: Value,
    pub telemetry: ExtHttpTelemetry,
}

fn is_non_upstream_meta_host(host: &str) -> bool {
    const META_HOSTS: &[&str] = &[
        "themoviedb.org",
        "github.com",
        "githubusercontent.com",
        "wyzie.ru",
        "wyzie.io",
        "enc-dec.app",
    ];
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    META_HOSTS
        .iter()
        .any(|dom| lower == *dom || lower.ends_with(&format!(".{dom}")))
}

struct ExtHttpCtx<'a> {
    handle: &'a tokio::runtime::Handle,
    client: &'a Client,
    no_redirect_client: Option<&'a Client>,
    override_cookie: Option<&'a str>,
    override_ua: Option<&'a str>,
    cookies_arc: Option<&'a Arc<Mutex<CookieJarMap>>>,
    cookies_path: Option<&'a std::path::Path>,
    domain_overrides: &'a HashMap<String, String>,
    telemetry: Option<&'a Arc<ExtHttpStatsAtomic>>,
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

fn sanitize_headers_lenient(
    headers: &HashMap<String, String>,
    strip_accept_encoding: bool,
) -> Vec<(String, String)> {
    let mut sanitized = Vec::with_capacity(headers.len());
    for (key, value) in headers {
        if strip_accept_encoding && key.trim().eq_ignore_ascii_case("accept-encoding") {
            continue;
        }
        if let Ok((canonical, clean_val)) = canonicalize_playback_header(key, value) {
            sanitized.push((canonical, clean_val));
        }
    }
    sanitized
}

const MAX_EXT_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_EXT_BODY_CONTENT_LENGTH: u64 = 8 * 1024 * 1024;
const OCTET_STREAM_TEXT_LIMIT: u64 = 256 * 1024;

pub(crate) fn should_skip_ext_response_body(
    method: &reqwest::Method,
    status_code: u16,
    content_type: Option<&str>,
    content_length: Option<u64>,
    final_url: &str,
) -> bool {
    if *method == reqwest::Method::HEAD
        || matches!(status_code, 301 | 302 | 303 | 307 | 308)
        || content_length.is_some_and(|n| n > MAX_EXT_BODY_CONTENT_LENGTH)
    {
        return true;
    }
    let ct = content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if ct.starts_with("video/")
        || ct.starts_with("audio/")
        || ct.starts_with("image/")
        || matches!(
            ct.as_str(),
            "application/x-matroska"
                | "application/zip"
                | "application/x-rar-compressed"
                | "application/x-7z-compressed"
                | "application/pdf"
        )
    {
        return true;
    }
    if matches!(
        ct.as_str(),
        "application/octet-stream"
            | "binary/octet-stream"
            | "application/force-download"
            | "application/download"
    ) {
        let path_lower = final_url
            .split(['?', '#'])
            .next()
            .unwrap_or(final_url)
            .to_ascii_lowercase();
        const TEXT_EXTS: &[&str] = &[".m3u8", ".m3u", ".json", ".txt", ".vtt", ".srt", ".js", ".xml"];
        if TEXT_EXTS.iter().any(|ext| path_lower.ends_with(ext)) {
            return false;
        }
        return content_length.is_none() || content_length.is_some_and(|n| n > OCTET_STREAM_TEXT_LIMIT);
    }
    if matches!(status_code, 200 | 206)
        && !ct.starts_with("text/")
        && ct != "application/json"
        && !ct.contains("mpegurl")
    {
        let path_lower = final_url
            .split(['?', '#'])
            .next()
            .unwrap_or(final_url)
            .to_ascii_lowercase();
        const VIDEO_EXTS: &[&str] = &[".mkv", ".mp4", ".avi", ".webm", ".m4v", ".mov", ".ts", ".flv"];
        if VIDEO_EXTS.iter().any(|ext| path_lower.ends_with(ext)) {
            return true;
        }
    }
    false
}

struct PreparedExtHttp {
    client: Client,
    method: reqwest::Method,
    valid_url: String,
    host_key: String,
    headers: HeaderMap,
    body: String,
    cookies_arc: Option<Arc<Mutex<CookieJarMap>>>,
    cookies_path: Option<PathBuf>,
    telemetry: Option<Arc<ExtHttpStatsAtomic>>,
}

fn prepare_ext_http_request(
    ctx: &ExtHttpCtx<'_>,
    method: &str,
    url: &str,
    headers_json: &str,
    body: &str,
    follow_redirects: bool,
) -> Result<PreparedExtHttp, String> {
    let client = if !follow_redirects {
        ctx.no_redirect_client.unwrap_or(ctx.client).clone()
    } else {
        ctx.client.clone()
    };
    let rewritten_url = rewrite_url_with_domain_overrides(url, ctx.domain_overrides);
    let valid_url = validate_public_http_url(&rewritten_url, "extension HTTP url")?;
    let host_key = reqwest::Url::parse(&valid_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
        .unwrap_or_default();
    let parsed_headers: HashMap<String, String> =
        serde_json::from_str(headers_json).unwrap_or_default();
    let mut header_map = HeaderMap::new();
    let mut has_ua = false;
    let mut existing_cookie = String::new();
    for (k, v) in sanitize_headers_lenient(&parsed_headers, true) {
        let final_v = if k.eq_ignore_ascii_case("referer") {
            rewrite_url_with_domain_overrides(&v, ctx.domain_overrides)
        } else if k.eq_ignore_ascii_case("origin") {
            rewrite_url_with_domain_overrides(&v, ctx.domain_overrides)
                .trim_end_matches('/')
                .to_string()
        } else {
            v
        };
        if k.eq_ignore_ascii_case("user-agent") {
            has_ua = true;
        }
        if k.eq_ignore_ascii_case("cookie") {
            existing_cookie = final_v.clone();
        }
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&final_v),
        ) {
            header_map.insert(name, val);
        }
    }
    if !has_ua {
        if let Some(ua) = ctx.override_ua.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(val) = HeaderValue::from_str(ua) {
                header_map.insert(reqwest::header::USER_AGENT, val);
            }
        }
    }
    let mut cookie_parts: Vec<String> = Vec::new();
    if !existing_cookie.is_empty() {
        cookie_parts.push(existing_cookie);
    }
    if let Some(ck) = ctx.override_cookie.map(str::trim).filter(|s| !s.is_empty()) {
        cookie_parts.push(ck.to_string());
    }
    if let Some(jar_arc) = ctx.cookies_arc {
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

    let upper_method = method.trim().to_ascii_uppercase();
    let req_method = match upper_method.as_str() {
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "DELETE" => reqwest::Method::DELETE,
        "PATCH" => reqwest::Method::PATCH,
        "HEAD" => reqwest::Method::HEAD,
        "OPTIONS" => reqwest::Method::OPTIONS,
        _ => reqwest::Method::GET,
    };

    Ok(PreparedExtHttp {
        client,
        method: req_method,
        valid_url,
        host_key,
        headers: header_map,
        body: body.to_string(),
        cookies_arc: ctx.cookies_arc.cloned(),
        cookies_path: ctx.cookies_path.map(PathBuf::from),
        telemetry: ctx.telemetry.cloned(),
    })
}

async fn execute_ext_http_async(prepared: PreparedExtHttp) -> String {
    let is_upstream =
        !prepared.host_key.is_empty() && !is_non_upstream_meta_host(&prepared.host_key);
    let mut req = prepared
        .client
        .request(prepared.method.clone(), &prepared.valid_url)
        .headers(prepared.headers)
        .timeout(Duration::from_secs(10));
    if !prepared.body.is_empty()
        && !matches!(prepared.method, reqwest::Method::GET | reqwest::Method::HEAD)
    {
        req = req.body(prepared.body);
    }

    let mut resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            if is_upstream && !e.is_timeout() {
                if let Some(stats) = prepared.telemetry.as_ref() {
                    stats.upstream_hard_fail.fetch_add(1, Ordering::Relaxed);
                }
            }
            return serde_json::json!({
                "__error": format_ext_network_error(&prepared.host_key, &e)
            })
            .to_string();
        }
    };

    let status = resp.status();
    let status_code = status.as_u16();
    if is_upstream {
        if let Some(stats) = prepared.telemetry.as_ref() {
            if (200..300).contains(&status_code) {
                stats.upstream_2xx.fetch_add(1, Ordering::Relaxed);
            } else if matches!(status_code, 401 | 403 | 410 | 451 | 500..=599) {
                stats.upstream_hard_fail.fetch_add(1, Ordering::Relaxed);
                stats.last_fail_code.store(status_code, Ordering::Relaxed);
            }
        }
    }
    let status_text = status.canonical_reason().unwrap_or("").to_string();
    let final_url = resp.url().to_string();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let content_length = resp.content_length();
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

    let resp_body = if should_skip_ext_response_body(
        &prepared.method,
        status_code,
        content_type.as_deref(),
        content_length,
        &final_url,
    ) {
        drop(resp);
        String::new()
    } else {
        let mut buf: Vec<u8> = Vec::new();
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let remaining = MAX_EXT_RESPONSE_BYTES.saturating_sub(buf.len());
                    if remaining == 0 {
                        break;
                    }
                    let take = remaining.min(chunk.len());
                    buf.extend_from_slice(&chunk[..take]);
                    if buf.len() >= MAX_EXT_RESPONSE_BYTES {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    if buf.is_empty() {
                        return serde_json::json!({
                            "__error": format!("Failed reading response body: {e}")
                        })
                        .to_string();
                    }
                    break;
                }
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    };

    if !set_cookies.is_empty() && !prepared.host_key.is_empty() {
        if let (Some(jar_arc), Some(cpath)) = (prepared.cookies_arc.as_ref(), prepared.cookies_path.as_deref()) {
            if let Ok(mut jar) = jar_arc.lock() {
                let entry = jar.entry(prepared.host_key).or_default();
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
        "statusText": status_text,
        "url": final_url,
        "body": resp_body,
        "headers": resp_headers,
    })
    .to_string()
}

fn perform_http_sync(
    ctx: &ExtHttpCtx<'_>,
    method: &str,
    url: &str,
    headers_json: &str,
    body: &str,
    follow_redirects: bool,
) -> String {
    match prepare_ext_http_request(ctx, method, url, headers_json, body, follow_redirects) {
        Ok(prepared) => ctx.handle.block_on(execute_ext_http_async(prepared)),
        Err(e) => serde_json::json!({ "__error": e }).to_string(),
    }
}

pub async fn run_extension_call(
    http_client: Client,
    script_source: String,
    manifest: ExtInstalledEntry,
    prefs_path: PathBuf,
    call_expr_js: String,
    domain_overrides: Arc<HashMap<String, String>>,
) -> Result<Value, String> {
    let tokio_handle = tokio::runtime::Handle::current();
    let res = tokio::task::spawn_blocking(move || {
        execute_in_quickjs(
            &tokio_handle,
            http_client,
            &script_source,
            &manifest,
            &prefs_path,
            &call_expr_js,
            false,
            domain_overrides,
        )
    })
    .await
    .map_err(|e| format!("Extension worker panicked: {e}"))??;
    Ok(res.value)
}

#[allow(clippy::too_many_arguments)]
pub async fn run_nuvio_get_streams_with_telemetry(
    http_client: Client,
    script_source: String,
    manifest: ExtInstalledEntry,
    prefs_path: PathBuf,
    tmdb_id: String,
    media_type: String,
    season: Option<u32>,
    episode: Option<u32>,
    domain_overrides: Arc<HashMap<String, String>>,
) -> Result<NuvioExecReport, String> {
    let tokio_handle = tokio::runtime::Handle::current();
    let tmdb_json = serde_json::to_string(&tmdb_id).unwrap_or_else(|_| "\"\"".to_string());
    let media_json = serde_json::to_string(&media_type).unwrap_or_else(|_| "\"movie\"".to_string());
    let season_js = season.map(|s| s.to_string()).unwrap_or_else(|| "null".to_string());
    let episode_js = episode.map(|e| e.to_string()).unwrap_or_else(|| "null".to_string());
    let call_expr = format!("__fn({tmdb_json}, {media_json}, {season_js}, {episode_js})");

    tokio::task::spawn_blocking(move || {
        execute_in_quickjs(
            &tokio_handle,
            http_client,
            &script_source,
            &manifest,
            &prefs_path,
            &call_expr,
            true,
            domain_overrides,
        )
    })
    .await
    .map_err(|e| format!("Nuvio plugin worker panicked: {e}"))?
}

#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(test), allow(dead_code))]
pub async fn run_nuvio_get_streams(
    http_client: Client,
    script_source: String,
    manifest: ExtInstalledEntry,
    prefs_path: PathBuf,
    tmdb_id: String,
    media_type: String,
    season: Option<u32>,
    episode: Option<u32>,
    domain_overrides: Arc<HashMap<String, String>>,
) -> Result<Value, String> {
    run_nuvio_get_streams_with_telemetry(
        http_client,
        script_source,
        manifest,
        prefs_path,
        tmdb_id,
        media_type,
        season,
        episode,
        domain_overrides,
    )
    .await
    .map(|r| r.value)
}

#[allow(clippy::too_many_arguments)]
fn execute_in_quickjs(
    tokio_handle: &tokio::runtime::Handle,
    http_client: Client,
    script_source: &str,
    manifest: &ExtInstalledEntry,
    prefs_path: &PathBuf,
    call_expr_js: &str,
    nuvio_mode: bool,
    domain_overrides: Arc<HashMap<String, String>>,
) -> Result<NuvioExecReport, String> {
    let prefs_map = Arc::new(Mutex::new(load_prefs(prefs_path)));
    let telemetry_arc = Arc::new(ExtHttpStatsAtomic::default());
    let no_redirect_client = if nuvio_mode {
        build_no_redirect_http_client().ok()
    } else {
        None
    };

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
        let http_no_redir = no_redirect_client.clone();
        let http_prefs = prefs_map.clone();
        let cookies_path = derive_cookies_path(prefs_path);
        let cookies_arc = cookies_path
            .as_ref()
            .map(|p| Arc::new(Mutex::new(load_cookie_jar(p))));
        let http_handle_ex = http_handle.clone();
        let http_cli_ex = http_cli.clone();
        let http_no_redir_ex = http_no_redir.clone();
        let http_prefs_ex = http_prefs.clone();
        let cookies_arc_ex = cookies_arc.clone();
        let cookies_path_ex = cookies_path.clone();
        let overrides_http = domain_overrides.clone();
        let overrides_http_ex = domain_overrides.clone();
        let overrides_urls = domain_overrides.clone();
        let telemetry_async = telemetry_arc.clone();
        let telemetry_http = telemetry_arc.clone();
        let telemetry_http_ex = telemetry_arc.clone();
        let async_fetch_state = if nuvio_mode {
            let (tx, rx) = std::sync::mpsc::channel::<(u32, String)>();
            let in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let sem = Arc::new(tokio::sync::Semaphore::new(12));
            let h_async = http_handle.clone();
            let cli_async = http_cli.clone();
            let no_redir_async = http_no_redir.clone();
            let prefs_async = http_prefs.clone();
            let cookies_arc_async = cookies_arc.clone();
            let cookies_path_async = cookies_path.clone();
            let overrides_async = domain_overrides;
            let tx_bind = tx.clone();
            let in_flight_bind = in_flight.clone();
            let sem_bind = sem.clone();
            globals
                .set(
                    "__ext_http_start",
                    Function::new(
                        ctx.clone(),
                        move |req_id: u32,
                              method: String,
                              url: String,
                              hdrs: String,
                              body: String,
                              follow_redirects: bool| {
                            let (ov_ck, ov_ua) = prefs_async
                                .lock()
                                .ok()
                                .map(|m| {
                                    (
                                        m.get("__ws_cookie")
                                            .and_then(|v| v.as_str())
                                            .map(str::to_string),
                                        m.get("__ws_user_agent")
                                            .and_then(|v| v.as_str())
                                            .map(str::to_string),
                                    )
                                })
                                .unwrap_or((None, None));
                            let http_ctx = ExtHttpCtx {
                                handle: &h_async,
                                client: &cli_async,
                                no_redirect_client: no_redir_async.as_ref(),
                                override_cookie: ov_ck.as_deref(),
                                override_ua: ov_ua.as_deref(),
                                cookies_arc: cookies_arc_async.as_ref(),
                                cookies_path: cookies_path_async.as_deref(),
                                domain_overrides: overrides_async.as_ref(),
                                telemetry: Some(&telemetry_async),
                            };
                            in_flight_bind.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            match prepare_ext_http_request(
                                &http_ctx,
                                &method,
                                &url,
                                &hdrs,
                                &body,
                                follow_redirects,
                            ) {
                                Ok(prepared) => {
                                    let tx_job = tx_bind.clone();
                                    let sem_job = sem_bind.clone();
                                    h_async.spawn(async move {
                                        let _permit = sem_job.acquire_owned().await;
                                        let raw = execute_ext_http_async(prepared).await;
                                        let _ = tx_job.send((req_id, raw));
                                    });
                                }
                                Err(e) => {
                                    let _ = tx_bind.send((
                                        req_id,
                                        serde_json::json!({ "__error": e }).to_string(),
                                    ));
                                }
                            }
                        },
                    )
                    .map_err(|e| format!("Bind __ext_http_start failed: {e}"))?,
                )
                .map_err(|e| format!("Register __ext_http_start failed: {e}"))?;
            Some((rx, in_flight))
        } else {
            None
        };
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
                            no_redirect_client: http_no_redir.as_ref(),
                            override_cookie: ov_ck.as_deref(),
                            override_ua: ov_ua.as_deref(),
                            cookies_arc: cookies_arc.as_ref(),
                            cookies_path: cookies_path.as_deref(),
                            domain_overrides: overrides_http.as_ref(),
                            telemetry: Some(&telemetry_http),
                        };
                        perform_http_sync(&http_ctx, &method, &url, &hdrs, &body, true)
                    },
                )
                .map_err(|e| format!("Bind __ext_http failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_http failed: {e}"))?;

        globals
            .set(
                "__ext_http_ex",
                Function::new(
                    ctx.clone(),
                    move |method: String,
                          url: String,
                          hdrs: String,
                          body: String,
                          follow_redirects: bool|
                          -> String {
                        let (ov_ck, ov_ua) = http_prefs_ex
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
                            handle: &http_handle_ex,
                            client: &http_cli_ex,
                            no_redirect_client: http_no_redir_ex.as_ref(),
                            override_cookie: ov_ck.as_deref(),
                            override_ua: ov_ua.as_deref(),
                            cookies_arc: cookies_arc_ex.as_ref(),
                            cookies_path: cookies_path_ex.as_deref(),
                            domain_overrides: overrides_http_ex.as_ref(),
                            telemetry: Some(&telemetry_http_ex),
                        };
                        perform_http_sync(&http_ctx, &method, &url, &hdrs, &body, follow_redirects)
                    },
                )
                .map_err(|e| format!("Bind __ext_http_ex failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_http_ex failed: {e}"))?;

        globals
            .set(
                "__ext_dom_parse_tree",
                Function::new(ctx.clone(), |html: String| -> String {
                    parse_dom_tree_json(&html)
                })
                .map_err(|e| format!("Bind __ext_dom_parse_tree failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_dom_parse_tree failed: {e}"))?;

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
                "__ext_md5_hex",
                Function::new(ctx.clone(), |s: String| md5_raw_hex(&s))
                    .map_err(|e| format!("Bind __ext_md5_hex failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_md5_hex failed: {e}"))?;
        globals
            .set(
                "__ext_sha256_hex",
                Function::new(ctx.clone(), |s: String| sha256_raw_hex(&s))
                    .map_err(|e| format!("Bind __ext_sha256_hex failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_sha256_hex failed: {e}"))?;
        globals
            .set(
                "__ext_hmac_sha256_hex",
                Function::new(ctx.clone(), |k: String, m: String| hmac_sha256_raw_hex(&k, &m))
                    .map_err(|e| format!("Bind __ext_hmac_sha256_hex failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_hmac_sha256_hex failed: {e}"))?;
        globals
            .set(
                "__ext_aes_raw_dec",
                Function::new(
                    ctx.clone(),
                    |ct: String, k: String, iv: String, mode: String, nopad: bool| {
                        decrypt_aes_raw_hex(&ct, &k, &iv, &mode, nopad)
                    },
                )
                .map_err(|e| format!("Bind __ext_aes_raw_dec failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_aes_raw_dec failed: {e}"))?;
        globals
            .set(
                "__ext_aes_raw_enc",
                Function::new(
                    ctx.clone(),
                    |pt: String, k: String, iv: String, mode: String, nopad: bool| {
                        encrypt_aes_raw_hex(&pt, &k, &iv, &mode, nopad)
                    },
                )
                .map_err(|e| format!("Bind __ext_aes_raw_enc failed: {e}"))?,
            )
            .map_err(|e| format!("Register __ext_aes_raw_enc failed: {e}"))?;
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

        if nuvio_mode {
            ctx.eval::<(), _>(NUVIO_COMPAT_SHIM)
                .catch(&ctx)
                .map_err(|e| format!("Nuvio runtime shim init failed: {e}"))?;
            let urls_json =
                serde_json::to_string(overrides_urls.as_ref()).unwrap_or_else(|_| "{}".to_string());
            let urls_init = format!("globalThis.urls = {urls_json};\n");
            ctx.eval::<(), _>(urls_init.as_str())
                .catch(&ctx)
                .map_err(|e| format!("Nuvio domain overrides init failed: {e}"))?;
        }

        ctx.eval::<(), _>(script_source)
            .catch(&ctx)
            .map_err(|e| format!("Extension script failed to load: {e}"))?;

        let wrapper = if nuvio_mode {
            format!(
                r#"
globalThis.__ws_done = false;
globalThis.__ws_ok = null;
globalThis.__ws_err = null;
globalThis.__ws_err_stack = null;
Promise.resolve()
  .then(() => {{
    const __m = (globalThis.module && globalThis.module.exports) || {{}};
    let __fn = null;
    if (__m && typeof __m.getStreams === "function") {{
      __fn = __m.getStreams;
    }} else if (__m && __m.default && typeof __m.default.getStreams === "function") {{
      __fn = __m.default.getStreams;
    }} else if (typeof __m === "function") {{
      __fn = __m;
    }} else if (typeof globalThis.getStreams === "function") {{
      __fn = globalThis.getStreams;
    }} else if (typeof getStreams === "function") {{
      __fn = getStreams;
    }}
    if (!__fn) {{
      throw new Error("Nuvio plugin does not export getStreams");
    }}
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
            )
        } else {
            format!(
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
            )
        };

        ctx.eval::<(), _>(wrapper.as_str())
            .catch(&ctx)
            .map_err(|e| format!("Extension invocation failed: {e}"))?;

        // Drain QuickJS microtask queue until promise settles (interrupt handler guards deadline)
        if let Err(err) = ctx.drain_jobs() {
            return Err(format!("Extension async job failed: {err}"));
        }

        if nuvio_mode {
            for _ in 0..512 {
                let done: bool = globals.get("__ws_done").unwrap_or(false);
                if done || Instant::now() >= deadline {
                    break;
                }
                if let Some((ref rx, ref in_flight)) = async_fetch_state {
                    if in_flight.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                        let wait = deadline
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(200));
                        match rx.recv_timeout(wait) {
                            Ok(first) => {
                                let mut batch = vec![first];
                                in_flight.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                                while let Ok(more) = rx.try_recv() {
                                    in_flight.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                                    batch.push(more);
                                }
                                if let Ok(resolve_fn) =
                                    globals.get::<_, Function>("__ws_resolve_fetch")
                                {
                                    for (req_id, raw) in batch {
                                        let _ = resolve_fn.call::<_, ()>((req_id, raw));
                                    }
                                }
                                if let Err(err) = ctx.drain_jobs() {
                                    return Err(format!("Extension async job failed: {err}"));
                                }
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                        continue;
                    }
                }
                let has_timers: bool = ctx
                    .eval::<bool, _>("globalThis.__ws_has_pending_timers()")
                    .unwrap_or(false);
                if !has_timers {
                    break;
                }
                let next_delay: f64 = ctx
                    .eval::<f64, _>("globalThis.__ws_next_timer_delay()")
                    .unwrap_or(-1.0);
                // Do not prematurely trigger long AbortController timeouts (> 2s)
                if next_delay < 0.0 || next_delay > 2000.0 {
                    break;
                }
                if next_delay > 0.0 {
                    let sleep_ms = (next_delay as u64).min(200);
                    let remaining_ms = deadline.saturating_duration_since(Instant::now()).as_millis() as u64;
                    if sleep_ms < remaining_ms {
                        std::thread::sleep(Duration::from_millis(sleep_ms));
                    }
                }
                let _ = ctx.eval::<f64, _>("globalThis.__ws_flush_next_timer()");
                if let Err(err) = ctx.drain_jobs() {
                    return Err(format!("Extension async job failed: {err}"));
                }
            }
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

    let value = serde_json::from_str::<Value>(&result_json)
        .map_err(|e| format!("Extension returned invalid JSON payload: {e}"))?;
    Ok(NuvioExecReport {
        value,
        telemetry: telemetry_arc.snapshot(),
    })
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
        let headers: HashMap<String, String> = sanitize_headers_lenient(&raw_headers, false)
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

pub fn count_non_http_nuvio_entries(val: &Value) -> usize {
    let Some(arr) = val
        .as_array()
        .or_else(|| val.get("streams").and_then(Value::as_array))
    else {
        return 0;
    };
    let mut count = 0usize;
    for entry in arr {
        let url_opt = entry
            .get("url")
            .or_else(|| entry.get("originalUrl"))
            .or_else(|| entry.get("streamUrl"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(raw_url) = url_opt {
            if validate_http_url(raw_url, "nuvio stream url").is_err() {
                count += 1;
            }
            continue;
        }
        let has_info_hash = entry
            .get("infoHash")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        if has_info_hash {
            count += 1;
        }
    }
    count
}

pub fn normalize_nuvio_streams(val: &Value) -> Vec<ExtVideoSource> {
    let Some(arr) = val
        .as_array()
        .or_else(|| val.get("streams").and_then(Value::as_array))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in arr {
        let Some(raw_url) = entry
            .get("url")
            .or_else(|| entry.get("originalUrl"))
            .or_else(|| entry.get("streamUrl"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Ok(url) = validate_http_url(raw_url, "nuvio stream url") else {
            continue;
        };

        let mut parts: Vec<String> = Vec::new();
        let mut push_part = |raw: &str| {
            let clean = raw.trim();
            if clean.is_empty() {
                return;
            }
            let lower = clean.to_ascii_lowercase();
            if !parts.iter().any(|p| p.to_ascii_lowercase() == lower) {
                parts.push(clean.to_string());
            }
        };

        match entry.get("quality") {
            Some(Value::String(s)) => push_part(s),
            Some(Value::Number(n)) => {
                if let Some(q) = n.as_u64() {
                    if (240..=4320).contains(&q) {
                        push_part(&format!("{q}p"));
                    } else {
                        push_part(&q.to_string());
                    }
                }
            }
            _ => {}
        }
        if let Some(name) = entry.get("name").and_then(Value::as_str) {
            if let Some(first_line) = name.lines().next() {
                push_part(first_line);
            }
        }
        if let Some(title) = entry.get("title").and_then(Value::as_str) {
            if let Some(first_line) = title.lines().next() {
                push_part(first_line);
            }
        }
        if let Some(size) = entry.get("size").and_then(Value::as_str) {
            push_part(size);
        }
        let mut label = if parts.is_empty() {
            "Auto".to_string()
        } else {
            parts.join(" · ")
        };
        if label.chars().count() > 96 {
            label = label.chars().take(96).collect();
        }

        let mut raw_headers = HashMap::new();
        if let Some(obj) = entry.get("headers").and_then(Value::as_object) {
            for (k, v) in obj {
                if let Some(vs) = v.as_str() {
                    raw_headers.insert(k.clone(), vs.to_string());
                }
            }
        }
        if !raw_headers.keys().any(|k| k.eq_ignore_ascii_case("referer")) {
            if let Some(r) = entry.get("referer").and_then(Value::as_str).map(str::trim) {
                if !r.is_empty() {
                    raw_headers.insert("Referer".to_string(), r.to_string());
                }
            }
        }
        if !raw_headers.keys().any(|k| k.eq_ignore_ascii_case("user-agent")) {
            if let Some(ua) = entry
                .get("userAgent")
                .or_else(|| entry.get("user_agent"))
                .and_then(Value::as_str)
                .map(str::trim)
            {
                if !ua.is_empty() {
                    raw_headers.insert("User-Agent".to_string(), ua.to_string());
                }
            }
        }
        let headers: HashMap<String, String> = sanitize_headers_lenient(&raw_headers, false)
            .into_iter()
            .collect();

        let mut subtitles = Vec::new();
        if let Some(subs) = entry.get("subtitles").and_then(Value::as_array) {
            for s in subs {
                let s_url = s
                    .get("url")
                    .or_else(|| s.get("file"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if validate_http_url(s_url, "nuvio subtitle").is_ok() {
                    let sub_label = s
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or("Subtitle")
                        .trim()
                        .to_string();
                    let lang = s
                        .get("lang")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    subtitles.push(ExtSubtitle {
                        url: s_url.to_string(),
                        label: if sub_label.is_empty() {
                            "Subtitle".to_string()
                        } else {
                            sub_label
                        },
                        lang,
                    });
                }
            }
        }

        out.push(ExtVideoSource {
            url,
            quality: label,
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
            kind: "mangayomi".to_string(),
            description: String::new(),
            supported_types: Vec::new(),
        }
    }

    fn dummy_nuvio_manifest() -> ExtInstalledEntry {
        ExtInstalledEntry {
            id: "nuvio-test".to_string(),
            name: "Nuvio Test".to_string(),
            version: "1.0.0".to_string(),
            lang: "en".to_string(),
            icon_url: String::new(),
            source_code_url: "https://example.invalid/nuvio.js".to_string(),
            base_url: String::new(),
            is_nsfw: false,
            has_cloudflare: false,
            repo_url: "https://example.invalid/manifest.json".to_string(),
            installed_at: 0,
            enabled: true,
            sha256: None,
            has_backup: false,
            kind: "nuvio".to_string(),
            description: String::new(),
            supported_types: vec!["movie".to_string(), "tv".to_string()],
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
            Arc::new(HashMap::new()),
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
            Arc::new(HashMap::new()),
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
            Arc::new(HashMap::new()),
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
            Arc::new(HashMap::new()),
        )
        .await
        .expect_err("should fail with clean error");
        let _ = fs::remove_file(&err_prefs);
        assert_eq!(err, "Could not resolve host animetsu.bz");
        assert!(!err.contains("eval_script"));
        assert!(!err.contains("at _request"));
    }

    #[tokio::test]
    async fn runs_nuvio_plugin_with_cheerio_buffer_crypto_and_timers() {
        let script = r#"
const cheerio = require("cheerio-without-node-native");
const CryptoJS = require("crypto-js");

async function getStreams(tmdbId, mediaType, season, episode) {
  const ctrl = new AbortController();
  const abortTimer = setTimeout(() => ctrl.abort(), 10000);
  await new Promise((r) => setTimeout(r, 5));
  clearTimeout(abortTimer);

  const html = `
    <div class="list">
      <p><strong>Server A</strong></p>
      <div class="item">
        <span class="badge">1080p</span>
        <a href="https://cdn.example.com/${tmdbId}.m3u8" data-info="ok">Download Now</a>
        <span class="junk">ad</span>
      </div>
    </div>
  `;
  const $ = cheerio.load(html);
  $(".junk").remove();
  const links = $('a:contains("Download")').map((i, el) => {
    const parent = $(el).parent();
    const prevTag = parent[0].previousSibling && parent[0].previousSibling.previousSibling;
    const label = prevTag ? $(prevTag).text().trim() : "";
    const q = parent.find(".badge").text().trim();
    const b64 = Buffer.from(`${mediaType}:${season}:${episode}:${$(el).data("info")}`).toString("base64");
    const decoded = Buffer.from(b64, "base64").toString("utf8");
    const hash = CryptoJS.MD5(label).toString();
    return {
      url: $(el).attr("href"),
      quality: q,
      name: `${label}|${decoded}|${hash.length}`,
      headers: { Referer: "https://site.example/" },
      subtitles: [{ url: "https://cdn.example.com/en.vtt", label: "English", lang: "en" }]
    };
  }).get();
  return links;
}

module.exports = { getStreams };
"#;
        let prefs = std::env::temp_dir().join(format!("ws_nuvio_test_{}.json", uuid::Uuid::new_v4()));
        let res = run_nuvio_get_streams(
            build_extension_http_client().expect("http"),
            script.to_string(),
            dummy_nuvio_manifest(),
            prefs.clone(),
            "27205".to_string(),
            "tv".to_string(),
            Some(1),
            Some(2),
            Arc::new(HashMap::new()),
        )
        .await
        .expect("run nuvio plugin");
        let _ = fs::remove_file(&prefs);

        let streams = normalize_nuvio_streams(&res);
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.example.com/27205.m3u8");
        assert!(streams[0].quality.contains("1080p"));
        assert!(streams[0].quality.contains("tv:1:2:ok|32"));
        assert_eq!(
            streams[0].headers.get("Referer").map(String::as_str),
            Some("https://site.example/")
        );
        assert_eq!(streams[0].subtitles.len(), 1);
    }

    #[test]
    fn normalize_nuvio_streams_filters_invalid_and_formats_labels() {
        let raw = serde_json::json!([
            { "url": "magnet:?xt=urn:btih:abc", "quality": "1080p" },
            {
                "originalUrl": "https://cdn.example.com/movie.mp4",
                "quality": 720,
                "name": "FastCDN\nExtra line",
                "title": "720p WEB-DL",
                "size": "1.2 GB",
                "referer": "https://ref.example/"
            }
        ]);
        let parsed = normalize_nuvio_streams(&raw);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].url, "https://cdn.example.com/movie.mp4");
        assert_eq!(parsed[0].quality, "720p · FastCDN · 720p WEB-DL · 1.2 GB");
        assert_eq!(
            parsed[0].headers.get("Referer").map(String::as_str),
            Some("https://ref.example/")
        );
    }

    #[test]
    fn sanitize_headers_lenient_drops_only_forbidden_and_accept_encoding() {
        let mut raw = HashMap::new();
        raw.insert("User-Agent".to_string(), "Mozilla/5.0".to_string());
        raw.insert("Referer".to_string(), "https://example.com/".to_string());
        raw.insert("Accept".to_string(), "application/json".to_string());
        raw.insert("Connection".to_string(), "keep-alive".to_string());
        raw.insert("Host".to_string(), "evil.example".to_string());
        raw.insert("Accept-Encoding".to_string(), "gzip, deflate, br".to_string());
        raw.insert("X-Empty".to_string(), "   ".to_string());

        let clean: HashMap<String, String> =
            sanitize_headers_lenient(&raw, true).into_iter().collect();
        assert_eq!(clean.get("User-Agent").map(String::as_str), Some("Mozilla/5.0"));
        assert_eq!(clean.get("Referer").map(String::as_str), Some("https://example.com/"));
        assert_eq!(clean.get("Accept").map(String::as_str), Some("application/json"));
        assert!(!clean.contains_key("Connection"));
        assert!(!clean.contains_key("Host"));
        assert!(!clean.contains_key("Accept-Encoding"));
        assert!(!clean.contains_key("X-Empty"));

        let clean_stream: HashMap<String, String> =
            sanitize_headers_lenient(&raw, false).into_iter().collect();
        assert_eq!(
            clean_stream.get("Accept-Encoding").map(String::as_str),
            Some("gzip, deflate, br")
        );
    }

    #[tokio::test]
    async fn nuvio_shim_preserves_binary_base64_and_live_url_getters() {
        let script = r#"
const util = require("util");
async function getStreams() {
  const bytes = String.fromCharCode(0, 128, 255);
  const enc = btoa(bytes);
  const dec = atob(enc);
  const roundTrip = [dec.charCodeAt(0), dec.charCodeAt(1), dec.charCodeAt(2)].join(",");
  const u = new URL("https://cdn.example.com:8443/path?a=1#frag");
  u.searchParams.set("b", "2");
  const ok = typeof util === "object" && util.types !== undefined;
  return [{
    url: u.href,
    quality: "1080p",
    name: `${roundTrip}|${u.port}|${ok}`
  }];
}
module.exports = { getStreams };
"#;
        let prefs = std::env::temp_dir().join(format!("ws_nuvio_bin_{}.json", uuid::Uuid::new_v4()));
        let res = run_nuvio_get_streams(
            build_extension_http_client().expect("http"),
            script.to_string(),
            dummy_nuvio_manifest(),
            prefs.clone(),
            "27205".to_string(),
            "movie".to_string(),
            None,
            None,
            Arc::new(HashMap::new()),
        )
        .await
        .expect("run nuvio binary test");
        let _ = fs::remove_file(&prefs);

        let streams = normalize_nuvio_streams(&res);
        assert_eq!(streams.len(), 1);
        assert_eq!(
            streams[0].url,
            "https://cdn.example.com:8443/path?a=1&b=2#frag"
        );
        assert!(streams[0].quality.contains("0,128,255|8443|true"));
    }

    #[test]
    fn parses_full_json_and_bare_key_value_domain_overrides_and_rejects_ssrf() {
        let json_input = r#"{
            "sitealpha": "https://mirror1.sitealpha.example/",
            "Site-Beta": "https://new2.sitebeta.example",
        }"#;
        let parsed_json = parse_domain_overrides_input(json_input).expect("json parse");
        assert_eq!(
            parsed_json.get("sitealpha").map(String::as_str),
            Some("https://mirror1.sitealpha.example")
        );
        assert_eq!(
            parsed_json.get("sitebeta").map(String::as_str),
            Some("https://new2.sitebeta.example")
        );

        let bare_input = "sitegamma\": \"https://new7.sitegamma.example\",\n\"sitedelta\": \"https://sitedelta.example/\",";
        let parsed_bare = parse_domain_overrides_input(bare_input).expect("bare parse");
        assert_eq!(
            parsed_bare.get("sitegamma").map(String::as_str),
            Some("https://new7.sitegamma.example")
        );
        assert_eq!(
            parsed_bare.get("sitedelta").map(String::as_str),
            Some("https://sitedelta.example")
        );

        let ssrf_input = r#"{"evil": "http://127.0.0.1:8080"}"#;
        assert!(parse_domain_overrides_input(ssrf_input).is_err());
    }

    #[test]
    fn rewrites_extension_domains_while_preserving_api_subdomains_and_cdns() {
        let overrides = HashMap::from([
            ("alphaone".to_string(), "https://alphaone.example".to_string()),
            ("betahub".to_string(), "https://new19.betahub.example".to_string()),
            ("gammadrive".to_string(), "https://new7.gammadrive.example".to_string()),
            ("deltavids".to_string(), "https://www.deltavids.example".to_string()),
            ("mirrorbox".to_string(), "https://mirrorbox.example".to_string()),
        ]);

        assert_eq!(
            rewrite_url_with_domain_overrides("https://alphaone.test/?s=dune", &overrides),
            "https://alphaone.example/?s=dune"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides("https://new2.betahub.test/watch/1?a=2#t", &overrides),
            "https://new19.betahub.example/watch/1?a=2#t"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides("https://new3.gammadrives.test/movie", &overrides),
            "https://new7.gammadrive.example/movie"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides("https://www.1deltavids.test/list", &overrides),
            "https://www.deltavids.example/list"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides("https://mirrorbox.old/file/123", &overrides),
            "https://mirrorbox.example/file/123"
        );

        // API/utility subdomains and protected infrastructure hosts must stay unchanged
        assert_eq!(
            rewrite_url_with_domain_overrides("https://search.betahub.test/q", &overrides),
            "https://search.betahub.test/q"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides("https://api.themoviedb.org/3/movie/1", &overrides),
            "https://api.themoviedb.org/3/movie/1"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides("https://raw.githubusercontent.com/a/b", &overrides),
            "https://raw.githubusercontent.com/a/b"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides(
                "https://dd2c5fa7.r2.cloudflarestorage.com/hub/file.mkv",
                &overrides
            ),
            "https://dd2c5fa7.r2.cloudflarestorage.com/hub/file.mkv"
        );
    }

    #[test]
    fn skips_large_or_media_bodies_without_downloading_video_streams() {
        let get = reqwest::Method::GET;
        let head = reqwest::Method::HEAD;

        assert!(should_skip_ext_response_body(&head, 200, Some("text/html"), Some(100), "https://a.test/"));
        assert!(should_skip_ext_response_body(&get, 302, Some("text/html"), Some(100), "https://a.test/"));
        assert!(should_skip_ext_response_body(
            &get,
            200,
            Some("video/x-matroska"),
            Some(1024),
            "https://a.test/movie.mkv"
        ));
        assert!(should_skip_ext_response_body(
            &get,
            200,
            Some("application/octet-stream"),
            None,
            "https://a.test/movie.mkv"
        ));
        assert!(should_skip_ext_response_body(
            &get,
            200,
            Some("application/octet-stream"),
            Some(512 * 1024),
            "https://a.test/file.bin"
        ));
        assert!(!should_skip_ext_response_body(
            &get,
            200,
            Some("application/octet-stream"),
            None,
            "https://a.test/master.m3u8?token=1"
        ));
        assert!(!should_skip_ext_response_body(
            &get,
            200,
            Some("text/html; charset=utf-8"),
            Some(50_000),
            "https://a.test/page"
        ));
        assert!(should_skip_ext_response_body(
            &get,
            200,
            Some("text/html"),
            Some(10 * 1024 * 1024),
            "https://a.test/huge"
        ));
    }

    #[tokio::test]
    async fn nuvio_async_fetch_resolves_concurrent_promise_all_and_ssrf_errors() {
        let script = r#"
async function getStreams() {
  const results = await Promise.all([
    fetch("http://127.0.0.1/a").then(() => "ok").catch((e) => e.message),
    fetch("http://127.0.0.1/b").then(() => "ok").catch((e) => e.message),
  ]);
  return [{
    url: "https://cdn.example.com/ok.m3u8",
    quality: "1080p",
    name: results.join("|")
  }];
}
module.exports = { getStreams };
"#;
        let prefs = std::env::temp_dir().join(format!("ws_nuvio_async_{}.json", uuid::Uuid::new_v4()));
        let res = run_nuvio_get_streams(
            build_extension_http_client().expect("http"),
            script.to_string(),
            dummy_nuvio_manifest(),
            prefs.clone(),
            "27205".to_string(),
            "movie".to_string(),
            None,
            None,
            Arc::new(HashMap::new()),
        )
        .await
        .expect("run async fetch test");
        let _ = fs::remove_file(&prefs);

        let streams = normalize_nuvio_streams(&res);
        assert_eq!(streams.len(), 1);
        assert!(streams[0].quality.contains("private/loopback"));
    }

    #[tokio::test]
    async fn nuvio_cryptojs_wordarray_binary_aes_formdata_xhr_and_urls_work() {
        let script = r#"
const CryptoJS = require("crypto-js");
const cheerio = require("cheerio-without-node-native");

async function getStreams() {
  // Binary key bytes containing >= 0x80 that would break under UTF-8 string conversion
  const part1 = CryptoJS.enc.Base64.parse("/+8=");
  const part2 = CryptoJS.enc.Hex.parse("808182838485868788898a8b8c");
  const keyWa = part1.clone().concat(part2);
  keyWa.clamp();
  const ivWa = CryptoJS.enc.Hex.parse("f0e1d2c3b4a5968778695a4b3c2d1e0f");
  const msg = JSON.stringify({ url: "https://cdn.example.com/decrypted.m3u8" });

  const encCbc = CryptoJS.AES.encrypt(msg, keyWa, {
    iv: ivWa,
    mode: CryptoJS.mode.CBC,
    padding: CryptoJS.pad.Pkcs7,
  });
  const decCbc = CryptoJS.AES.decrypt(encCbc.toString(), keyWa, {
    iv: ivWa,
    mode: CryptoJS.mode.CBC,
    padding: CryptoJS.pad.Pkcs7,
  }).toString(CryptoJS.enc.Utf8);
  const parsed = JSON.parse(decCbc);

  const encEcb = CryptoJS.AES.encrypt("hello-ecb", CryptoJS.enc.Hex.parse("00112233445566778899aabbccddeeff"), {
    mode: CryptoJS.mode.ECB,
    padding: CryptoJS.pad.Pkcs7,
  });
  const decEcb = CryptoJS.AES.decrypt(encEcb.toString(), CryptoJS.enc.Hex.parse("00112233445566778899aabbccddeeff"), {
    mode: CryptoJS.mode.ECB,
    padding: CryptoJS.pad.Pkcs7,
  }).toString(CryptoJS.enc.Utf8);

  const fd = new FormData();
  fd.append("action", "cloud");
  const cheerioOk = cheerio.default === cheerio;
  const xhrOk = typeof XMLHttpRequest === "function";
  const urlOverride = global.urls && global.urls.samplehost;
  const eventsMod = require("events");
  const assertMod = require("assert");
  assertMod.strictEqual(decEcb, "hello-ecb");
  const ee = new eventsMod.EventEmitter();
  let evFired = false;
  ee.on("ok", () => { evFired = true; });
  ee.emit("ok");

  return [{
    url: parsed.url,
    quality: "1080p",
    name: `${decEcb}|${fd.get("action")}|${cheerioOk}|${xhrOk}|${urlOverride}|${evFired}`
  }];
}
module.exports = { getStreams };
"#;
        let overrides = Arc::new(HashMap::from([(
            "samplehost".to_string(),
            "https://samplehost.example".to_string(),
        )]));
        let prefs = std::env::temp_dir().join(format!("ws_nuvio_cj_{}.json", uuid::Uuid::new_v4()));
        let report = run_nuvio_get_streams_with_telemetry(
            build_extension_http_client().expect("http"),
            script.to_string(),
            dummy_nuvio_manifest(),
            prefs.clone(),
            "27205".to_string(),
            "movie".to_string(),
            None,
            None,
            overrides,
        )
        .await
        .expect("run cryptojs test");
        let _ = fs::remove_file(&prefs);

        let streams = normalize_nuvio_streams(&report.value);
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.example.com/decrypted.m3u8");
        assert!(streams[0]
            .quality
            .contains("hello-ecb|cloud|true|true|https://samplehost.example|true"));
    }

    #[test]
    fn domain_override_matches_www_digits_and_skips_video_ext_bodies() {
        let overrides = HashMap::from([(
            "mfourfree".to_string(),
            "https://ww5.mfourfree.example".to_string(),
        )]);
        assert_eq!(
            rewrite_url_with_domain_overrides("https://www2.mfourfree.old/watch", &overrides),
            "https://ww5.mfourfree.example/watch"
        );
        assert_eq!(
            rewrite_url_with_domain_overrides("https://w3.mfourfree.old/watch", &overrides),
            "https://ww5.mfourfree.example/watch"
        );

        let get = reqwest::Method::GET;
        assert!(should_skip_ext_response_body(
            &get,
            200,
            Some("binary/octet-stream"),
            None,
            "https://cdn.example/file"
        ));
        assert!(should_skip_ext_response_body(
            &get,
            200,
            None,
            None,
            "https://cdn.example/movie.mkv?token=1"
        ));
        assert!(!should_skip_ext_response_body(
            &get,
            200,
            Some("application/vnd.apple.mpegurl"),
            None,
            "https://cdn.example/master.m3u8"
        ));
    }

    #[test]
    fn count_non_http_nuvio_entries_detects_magnets_and_info_hashes() {
        let raw = serde_json::json!([
            { "url": "magnet:?xt=urn:btih:abc", "quality": "1080p" },
            { "infoHash": "deadbeef1234", "quality": "2160p" },
            { "url": "https://cdn.example.com/ok.mp4", "quality": "720p" }
        ]);
        assert_eq!(count_non_http_nuvio_entries(&raw), 2);
    }
}

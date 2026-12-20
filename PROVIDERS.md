# WinStream Native Providers (`providers.json`)

WinStream includes a pure-Rust, cross-platform (`Windows x86_64` + `Android aarch64`) provider engine with:
- Zero external sidecars, Python scripts, or OpenSSL (`rustls-tls` only).
- Automatic **multi-host failover** across an ordered `hosts` array.
- Configurable **GET and POST** endpoints (with optional JSON `body_template`).
- Arbitrary JSON response mapping via **dot-path `field_mappings`**.
- Optional **HMAC request signing** (`hmac-md5` or `hmac-sha256`, `hex` or `base64`).
- On-demand stream resolution (final `.m3u8`/`.mp4` URLs are never cached in SQLite).

---

## Where `providers.json` Is Stored

| Platform | Location |
| --- | --- |
| **Windows** | `%APPDATA%\com.winstream.desktop\providers.json` |
| **Android** | App private data directory (`app_data_dir/providers.json`) |

You don't need ADB on Android — open **Plugins / Repos → Native Rust Providers → Edit JSON** to paste, validate, save, and live-reload `providers.json` directly inside the app.

---

## Full Schema Example

```json
{
  "version": 1,
  "providers": [
    {
      "id": "public-demo",
      "name": "Public Demo HLS",
      "enabled": true,
      "kind": "demo"
    },
    {
      "id": "my-rest-api",
      "name": "My Self-Hosted API",
      "enabled": true,
      "kind": "json_rest",
      "hosts": [
        "https://api-primary.example.com",
        "https://api-backup.example.com"
      ],
      "endpoints": {
        "search": {
          "path": "/api/search",
          "method": "POST",
          "body_template": "{\"keyword\":\"{query}\",\"page\":1}"
        },
        "details": "/api/detail?id={id}",
        "streams": "/api/play?id={id}&episode={episode_id}"
      },
      "headers": {
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        "Referer": "https://example.com/",
        "Accept": "application/json"
      },
      "field_mappings": {
        "search_items": "data.items",
        "id": "id",
        "title": "title",
        "poster": "posterUrl",
        "media_type": "type",
        "year": "year",
        "description": "overview",
        "episodes": "episodes",
        "episode_id": "id",
        "season": "season",
        "episode": "number",
        "episode_title": "title",
        "streams": "data.streams",
        "stream_url": "url",
        "quality": "quality",
        "referer": "referer",
        "user_agent": "userAgent",
        "subtitles": "subtitles",
        "subtitle_url": "url",
        "subtitle_lang": "lang"
      },
      "signing": {
        "algorithm": "hmac-sha256",
        "encoding": "hex",
        "header_name": "X-Signature",
        "timestamp_header": "X-Timestamp",
        "secret_key": "replace-with-your-api-secret",
        "format": "{method}:{path}:{timestamp}:{body}"
      }
    }
  ]
}
```

---

## Endpoint Templates

Each entry under `endpoints` (`search`, `details`, `streams`) accepts either:
- **Shorthand GET string:** `"/api/detail?id={id}"`
- **Object form (GET or POST):**
  ```json
  {
    "path": "/api/search",
    "method": "POST",
    "body_template": "{\"q\":\"{query}\"}"
  }
  ```

Supported placeholders: `{query}`, `{id}`, `{episode_id}`.

---

## Multi-Host Failover, Dynamic Headers, Auth & Request Signing

- **Failover:** WinStream tries `hosts` in order. On timeout, DNS/TLS/connect error, `HTTP 403`, or `HTTP 5xx`, it automatically retries the next host and returns a combined error only if all hosts fail.
- **Dynamic Header Templates:** All header values (on both `auth` calls and `search`/`details`/`streams` calls) resolve these pure-Rust placeholders before every request:
  - `{timestamp}` — current Unix timestamp in seconds (e.g. `1734740000`)
  - `{timestamp_ms}` — current Unix timestamp in milliseconds (e.g. `1734740000123`)
  - `{md5_timestamp}` — lowercase hex MD5 of `{timestamp_ms}`
  - `{md5_reversed_timestamp}` — lowercase hex MD5 of the reversed `{timestamp_ms}` string
  ```json
  "headers": {
    "X-Client-Token": "{timestamp_ms},{md5_reversed_timestamp}"
  }
  ```
- **Optional Pre-Flight `auth` Block:** Fetches and caches a session/guest token before API requests, automatically invalidating and refreshing **once** on HTTP `401` or `441`:
  ```json
  "auth": {
    "method": "POST",
    "path": "/api/v1/guest-login",
    "body_template": "{}",
    "headers": {
      "X-Client-Token": "{timestamp_ms},{md5_reversed_timestamp}"
    },
    "token_json_path": "data.token",
    "inject_header": "Authorization",
    "token_prefix": "Bearer ",
    "ttl_seconds": 1800
  }
  ```
  - `method`: `"GET"` or `"POST"` (default `"POST"`)
  - `ttl_seconds`: in-memory cache lifetime in seconds (default `1800`)
  - `token_prefix`: optional prefix prepended to the extracted token (default `""`)
- **Optional `signing`:**
  - `mode`: `"template"` (default) or `"canonical_v2"` (7-line canonical request string: `METHOD`, `Accept`, `Content-Type`, body byte length, `timestamp_ms`, MD5 of first `body_hash_max_bytes`, and `path` with sorted query params)
  - `algorithm`: `"hmac-md5"` or `"hmac-sha256"`
  - `encoding`: `"hex"` (default) or `"base64"`
  - `secret_key_encoding`: `"utf8"` (default) or `"base64"` (supports padded or unpadded Base64 keys)
  - `header_name`: header receiving the computed signature
  - `header_format`: final header format (default `"{signature}"`; supports `{timestamp_ms}`, `{timestamp}`, `{signature}`)
  - `body_hash_max_bytes`: max body bytes MD5-hashed in `canonical_v2` mode (default `102400`)
  - `timestamp_header`: optional header receiving the Unix epoch seconds
  - `format`: template payload string (used in `"template"` mode; placeholders: `{timestamp}`, `{timestamp_ms}`, `{path}`, `{query}`, `{method}`, `{body}`)
  ```json
  "signing": {
    "mode": "canonical_v2",
    "algorithm": "hmac-md5",
    "encoding": "base64",
    "secret_key_encoding": "base64",
    "secret_key": "BASE64_SECRET_KEY",
    "header_name": "X-Tr-Signature",
    "header_format": "{timestamp_ms}|2|{signature}"
  }
  ```

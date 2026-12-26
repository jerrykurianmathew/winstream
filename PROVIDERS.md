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

---

## Built-in Native Providers

In addition to configurable `json_rest` entries in `providers.json`, WinStream ships five compiled Rust native providers toggled under **Plugins / Repos → Built-in Native Providers** (persisted in `native_providers.json`).

| Provider ID | Default Enabled | Environment Variables | Notes |
| --- | --- | --- | --- |
| `moviebox` | No | `WINSTREAM_MOVIEBOX_HOSTS`, `WINSTREAM_MOVIEBOX_SECRET`, `WINSTREAM_MOVIEBOX_SECRET_ENCODING`, `WINSTREAM_MOVIEBOX_USER_AGENT`, `WINSTREAM_MOVIEBOX_REFERER` | **MovieBox-Compatible API (Custom)** — requires an authorized compatible API endpoint and signing key; **not** automatically connected to the public MovieBox service. Configure in-app via **Configure** (stored in `SecretStore`). |
| `fourkhdhub` | Yes | `WINSTREAM_FOURKHDHUB_URL` (fallback alias: `MOVIEBOX_FOURKHDHUB_URL`) | Optional base URL override (default `https://4khdhub.one/`). Configure live in-app via **Configure** or via env var; must be a public HTTPS URL. |
| `dramachi` | Yes | `WINSTREAM_DRAMACHI_URL` | Optional base URL override (default `https://api.nodeobjects.com/`). Configure live in-app via **Configure** or via env var; must be a public HTTPS URL. |
| `bdix-circleftp` | No | `WINSTREAM_CIRCLEFTP_URL` | Optional base URL override (default `http://new.circleftp.net:5000`). Configure live in-app via **Configure** or via env var. Reachable on Bangladesh BDIX ISP networks. |
| `bdix-dhakaflix` | No | `WINSTREAM_DHAKAFLIX_URL` | Optional override for default BDIX servers (`http://172.16.50.7`, `172.16.50.14`, `172.16.50.12`, `172.16.50.9`). Configure live in-app via **Configure** (comma/newline separated) or via env var. |

### Restart Behavior & Precedence

- **Environment variables:** Read when WinStream initializes providers at startup. Changing any `WINSTREAM_*` or `MOVIEBOX_FOURKHDHUB_URL` environment variable **requires restarting WinStream** to take effect.
- **In-app endpoint overrides (`Configure` on `fourkhdhub`, `dramachi`, `bdix-circleftp`, `bdix-dhakaflix`):** Saved under `endpoints` in `native_providers.json` (and included in Full Backup v2), validated against the same SSRF / origin-lock rules, and applied immediately with **no restart required** — including on Android where environment variables are unavailable. Precedence is **UI override → environment variable → built-in default**; clicking **Reset to Default** clears the UI override.
- **In-app MovieBox-Compatible API (Custom) configuration (`Configure`):** Saved immediately into `SecretStore` (OS Credential Manager / Keychain on Windows & macOS; AES-256-CBC + HMAC-SHA256 `secrets.json` with a sibling plaintext `.secrets.key` in `app_data_dir()` on Android/Linux) plus non-secret settings in `native_providers.json`, then applied live with **no restart required**. The main dialog area shows only **API Host URL(s)** and **Signing Secret**; **Secret Encoding**, **User-Agent**, and **Stream Referer** are grouped under a collapsible **Advanced Options** section.
  > **Security note (non-Windows/macOS):** On platforms without an OS keyring, `.secrets.key` (32 random bytes from two `Uuid::new_v4()` values, domain-separated via SHA-256 into encryption and HMAC subkeys) is stored unencrypted alongside `secrets.json` inside `app_data_dir()` (`0o600` on Unix). This prevents casual plaintext grepping and detects tampering, **not** compromise by an attacker who can read `app_data_dir()` (e.g. unencrypted backups, malware, or root access).
- **Precedence for MovieBox-Compatible API (Custom):** Non-empty values saved via **Configure** / `SecretStore` take precedence over environment variables. Clearing saved configuration falls back to environment variables if set.

### MovieBox-Compatible API (Custom) Requirements (`WINSTREAM_MOVIEBOX_HOSTS` & `WINSTREAM_MOVIEBOX_SECRET`)

This adapter is **not** automatically connected to the public MovieBox service, and these values are **not** obtained automatically from MovieBox. WinStream does not embed, extract, or hardcode third-party APK signing material, default secrets, or spoofed device/IP headers. You must supply values for an authorized compatible API endpoint you own or have permission to access:

- **`WINSTREAM_MOVIEBOX_HOSTS`** (required): Comma-separated (or newline-separated in the UI) public `http://` or `https://` base URLs without embedded credentials (`user:pass@`), loopback, link-local, or private RFC1918 addresses.
- **`WINSTREAM_MOVIEBOX_SECRET`** (required): Signing secret used by the shared `canonical_v2` HMAC-MD5 Base64 signing helper (`src-tauri/src/providers/configurable.rs`).
- **`WINSTREAM_MOVIEBOX_SECRET_ENCODING`** (optional, under **Advanced Options**): `utf8` (default) or `base64`.
- **`WINSTREAM_MOVIEBOX_USER_AGENT`** (optional, under **Advanced Options**): Custom `User-Agent` header (defaults to `WinStream/<version>`).
- **`WINSTREAM_MOVIEBOX_REFERER`** (optional, under **Advanced Options**): Public HTTP(S) `Referer` header attached to resolved streams.

If either required value is missing or invalid, **MovieBox-Compatible API (Custom)** stays visibly marked as **Needs config** (or **Waiting for config** when toggled on) and is not queried in Search until configured. All outbound requests validate public DNS/IP targets and disable HTTP redirects (`Policy::none()`) to prevent Bearer token leakage or signature invalidation.

### BDIX Network Access & SSRF Protections

- **Public providers (`moviebox`, `fourkhdhub`, `dramachi`):** Validate initial configured URLs, resolver URLs, and every DNS answer **at connect time** via a custom `reqwest::dns::Resolve` (`SsrfSafeDnsResolver`) — eliminating DNS-rebinding TOCTOU gaps between validation and TCP connect. Blocks loopback, link-local/metadata (`169.254.0.0/16`, `fe80::/10`), unspecified, multicast, and private RFC1918 ranges. Dramachi also validates `hostInfo.host` before constructing CDN URLs.
- **BDIX providers (`bdix-circleftp`, `bdix-dhakaflix`):** Intentionally permit RFC1918 LAN addresses required by BDIX ISP servers (`172.16.50.x`, `new.circleftp.net:5000`), while still blocking loopback (`127.0.0.0/8`, `::1`, IPv4-mapped IPv6), link-local/cloud metadata (`169.254.0.0/16`, `fe80::/10`), unspecified (`0.0.0.0`, `::`), multicast/broadcast, `.local`/`.internal`/`localhost`, embedded credentials, and path traversal (`..`, `\`, single/double percent-encoded). DNS answers are validated at connect time via `Bdix` mode of `SsrfSafeDnsResolver`, HTTP redirects are locked to configured server origin(s), and DhakaFlix `media_id` values must match a configured server origin and share prefix.
- **Built-in `StreamProxy`:** Global public-only validation in `register_stream_with_bdix_allowlist()` (and the `#[cfg(test)]` `register_stream()` wrapper) strictly enforces public-only SSRF protection (including `/s/<token>` initial targets, `/stream?url=...`, redirects, and connect-time DNS). When an enabled BDIX provider (`bdix-dhakaflix` or `bdix-circleftp`) is active, `create_stream_proxy` permits a narrowly scoped, single-origin-locked (and share-prefix-locked for DhakaFlix) proxy session that still blocks loopback, metadata, unconfigured LAN IPs, cross-origin redirects, HTTPS downgrades, and traversal. Note: container/codec playback of `.mkv` inside the built-in player depends on WebView2 codec support; `mpv` remains available as a 1-click fallback.

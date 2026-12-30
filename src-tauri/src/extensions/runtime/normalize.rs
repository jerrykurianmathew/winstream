use super::*;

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


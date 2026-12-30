use super::*;

pub fn normalize_audio_language_token(raw: &str) -> Option<String> {
    let mut cleaned = raw.trim();
    if cleaned.is_empty() {
        return None;
    }

    let lower_orig = cleaned.to_ascii_lowercase();
    if lower_orig == "sub"
        || lower_orig == "subs"
        || lower_orig == "subbed"
        || lower_orig == "subtitle"
        || lower_orig == "subtitles"
        || lower_orig.ends_with(" sub")
        || lower_orig.ends_with(" subs")
        || lower_orig.ends_with("-sub")
        || lower_orig.ends_with("-subs")
        || lower_orig.ends_with(" subbed")
    {
        return None;
    }

    match lower_orig.as_str() {
        "dual audio" | "dual-audio" | "dual" => return Some("Dual Audio".to_string()),
        "multi audio" | "multi-audio" => return Some("Multi Audio".to_string()),
        _ => {}
    }

    for suffix in [" dubbed", " dub", " audio", " org"] {
        if lower_orig.ends_with(suffix) && cleaned.len() > suffix.len() {
            cleaned = cleaned[..cleaned.len() - suffix.len()].trim();
            break;
        }
    }

    match cleaned.to_ascii_lowercase().as_str() {
        "en" | "eng" | "english" => Some("English".to_string()),
        "hi" | "hin" | "hindi" => Some("Hindi".to_string()),
        "ko" | "kor" | "korean" => Some("Korean".to_string()),
        "ja" | "jp" | "jpn" | "japanese" => Some("Japanese".to_string()),
        "ta" | "tam" | "tamil" => Some("Tamil".to_string()),
        "te" | "tel" | "telugu" => Some("Telugu".to_string()),
        "ml" | "mal" | "malayalam" => Some("Malayalam".to_string()),
        "kn" | "kan" | "kannada" => Some("Kannada".to_string()),
        "bn" | "ben" | "bengali" | "bangla" => Some("Bengali".to_string()),
        "pa" | "pan" | "punjabi" => Some("Punjabi".to_string()),
        "mr" | "mar" | "marathi" => Some("Marathi".to_string()),
        "gu" | "guj" | "gujarati" => Some("Gujarati".to_string()),
        "ur" | "urd" | "urdu" => Some("Urdu".to_string()),
        "es" | "spa" | "spanish" => Some("Spanish".to_string()),
        "fr" | "fra" | "fre" | "french" => Some("French".to_string()),
        "de" | "deu" | "ger" | "german" => Some("German".to_string()),
        "zh" | "zho" | "chi" | "chinese" => Some("Chinese".to_string()),
        "cmn" | "mandarin" => Some("Mandarin".to_string()),
        "yue" | "cantonese" => Some("Cantonese".to_string()),
        "pt" | "por" | "portuguese" => Some("Portuguese".to_string()),
        "pob" | "pb" | "pt-br" => Some("Portuguese (Brazil)".to_string()),
        "ru" | "rus" | "russian" => Some("Russian".to_string()),
        "it" | "ita" | "italian" => Some("Italian".to_string()),
        "ar" | "ara" | "arabic" => Some("Arabic".to_string()),
        "tr" | "tur" | "turkish" => Some("Turkish".to_string()),
        "th" | "tha" | "thai" => Some("Thai".to_string()),
        "id" | "ind" | "indonesian" => Some("Indonesian".to_string()),
        "vi" | "vie" | "vietnamese" => Some("Vietnamese".to_string()),
        "ms" | "msa" | "may" | "malay" => Some("Malay".to_string()),
        "fil" | "tl" | "tgl" | "filipino" | "tagalog" => Some("Filipino".to_string()),
        "pl" | "pol" | "polish" => Some("Polish".to_string()),
        "nl" | "nld" | "dut" | "dutch" => Some("Dutch".to_string()),
        "sv" | "swe" | "swedish" => Some("Swedish".to_string()),
        "no" | "nor" | "norwegian" => Some("Norwegian".to_string()),
        "da" | "dan" | "danish" => Some("Danish".to_string()),
        "fi" | "fin" | "finnish" => Some("Finnish".to_string()),
        "uk" | "ukr" | "ukrainian" => Some("Ukrainian".to_string()),
        "fa" | "fas" | "per" | "persian" => Some("Persian".to_string()),
        _ => None,
    }
}

pub(super) fn push_unique_audio_lang(out: &mut Vec<String>, candidate: String) {
    if out.len() >= 8 || candidate.trim().is_empty() {
        return;
    }
    if !out.iter().any(|existing| existing.eq_ignore_ascii_case(&candidate)) {
        out.push(candidate);
    }
}

fn extract_bracketed_segments(text: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let close_char = match bytes[i] {
            b'[' => b']',
            b'(' => b')',
            _ => {
                i += 1;
                continue;
            }
        };
        if let Some(rel_end) = text[i + 1..].find(|c: char| c as u8 == close_char) {
            let inner = text[i + 1..i + 1 + rel_end].trim();
            if !inner.is_empty() {
                segments.push(inner);
            }
            i = i + 2 + rel_end;
        } else {
            i += 1;
        }
    }
    segments
}

pub fn extract_audio_languages_from_title_or_label(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower_full = text.to_ascii_lowercase();
    if lower_full.contains("dual audio") || lower_full.contains("dual-audio") {
        push_unique_audio_lang(&mut out, "Dual Audio".to_string());
    }
    if lower_full.contains("multi audio") || lower_full.contains("multi-audio") {
        push_unique_audio_lang(&mut out, "Multi Audio".to_string());
    }

    for seg in extract_bracketed_segments(text) {
        let seg_lower = seg.to_ascii_lowercase();
        if seg_lower.contains("sub") && !seg_lower.contains("dub") && !seg_lower.contains("audio") {
            continue;
        }
        for part in seg.split([',', '/', '|', '&', '+', '·', '-']) {
            if let Some(norm) = normalize_audio_language_token(part) {
                push_unique_audio_lang(&mut out, norm);
            }
        }
    }
    out
}

pub fn extract_audio_languages_from_source_label(label: &str) -> Vec<String> {
    let mut out = extract_audio_languages_from_title_or_label(label);
    for part in label.split([',', '/', '|', '&', '+', '·', '—', '–', '[', ']', '(', ')', ' ']) {
        let trimmed = part.trim();
        if trimmed.len() <= 3 {
            // Only treat short 2-3 letter tokens in free-form source labels as language codes if uppercase
            if !trimmed.chars().all(|c| c.is_ascii_uppercase()) {
                continue;
            }
        }
        if let Some(norm) = normalize_audio_language_token(trimmed) {
            push_unique_audio_lang(&mut out, norm);
        }
    }
    out
}

pub fn country_to_primary_language(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "united states" | "usa" | "u.s.a." | "u.s." | "us" | "united kingdom" | "uk" | "u.k."
        | "great britain" | "england" | "australia" | "new zealand" | "ireland" | "canada" => {
            Some("English".to_string())
        }
        "south korea" | "korea" | "republic of korea" => Some("Korean".to_string()),
        "japan" => Some("Japanese".to_string()),
        "france" => Some("French".to_string()),
        "germany" | "austria" => Some("German".to_string()),
        "spain" | "mexico" | "argentina" | "colombia" | "chile" | "peru" => {
            Some("Spanish".to_string())
        }
        "italy" => Some("Italian".to_string()),
        "brazil" | "portugal" => Some("Portuguese".to_string()),
        "russia" => Some("Russian".to_string()),
        "turkey" => Some("Turkish".to_string()),
        "thailand" => Some("Thai".to_string()),
        "indonesia" => Some("Indonesian".to_string()),
        "vietnam" => Some("Vietnamese".to_string()),
        "poland" => Some("Polish".to_string()),
        "netherlands" => Some("Dutch".to_string()),
        "sweden" => Some("Swedish".to_string()),
        "norway" => Some("Norwegian".to_string()),
        "denmark" => Some("Danish".to_string()),
        "finland" => Some("Finnish".to_string()),
        "china" | "taiwan" | "hong kong" => Some("Chinese".to_string()),
        "philippines" => Some("Filipino".to_string()),
        "egypt" | "saudi arabia" | "united arab emirates" | "uae" | "lebanon" | "jordan" => {
            Some("Arabic".to_string())
        }
        "iran" => Some("Persian".to_string()),
        "ukraine" => Some("Ukrainian".to_string()),
        _ => None,
    }
}

pub fn infer_languages_from_genres_and_section(
    genres: &[String],
    section: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut tags: Vec<&str> = genres.iter().map(String::as_str).collect();
    if let Some(sec) = section {
        if !sec.trim().is_empty() {
            tags.push(sec);
        }
    }

    for tag in tags {
        let lower = tag.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if lower.contains("k-drama") || lower.contains("k drama") || lower.contains("kdrama") {
            push_unique_audio_lang(&mut out, "Korean".to_string());
        }
        if lower.contains("bollywood") {
            push_unique_audio_lang(&mut out, "Hindi".to_string());
        }
        if lower.contains("hollywood") {
            push_unique_audio_lang(&mut out, "English".to_string());
        }
        for part in tag.split([',', '/', '|', '&', '+', '·', '—', '–', '[', ']', '(', ')', ' ', '-']) {
            let trimmed = part.trim();
            if trimmed.len() <= 3 && !trimmed.chars().all(|c| c.is_ascii_uppercase()) {
                continue;
            }
            if let Some(norm) = normalize_audio_language_token(trimmed) {
                push_unique_audio_lang(&mut out, norm);
            }
        }
    }

    out
}

pub(super) fn strip_bracket_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            _ if paren_depth == 0 && bracket_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn normalize_match_title(raw: &str) -> String {
    let stripped = strip_bracket_tags(raw);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_space = true;
    for ch in stripped.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

pub(super) fn extract_meta_audio_languages(meta: &Value, title: &str) -> Vec<String> {
    let mut out = Vec::new();

    for key in ["language", "languages", "audioLanguages", "audio"] {
        let Some(val) = meta.get(key) else {
            continue;
        };
        match val {
            Value::String(s) => {
                for part in s.split([',', '/', '|', '&']) {
                    if let Some(norm) = normalize_audio_language_token(part) {
                        push_unique_audio_lang(&mut out, norm);
                    }
                }
            }
            Value::Array(arr) => {
                for entry in arr.iter().filter_map(Value::as_str) {
                    for part in entry.split([',', '/', '|', '&']) {
                        if let Some(norm) = normalize_audio_language_token(part) {
                            push_unique_audio_lang(&mut out, norm);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(links) = meta.get("links").and_then(Value::as_array) {
        for link in links {
            let cat = link.get("category").and_then(Value::as_str).unwrap_or("");
            if cat.eq_ignore_ascii_case("language") {
                if let Some(name) = link.get("name").and_then(Value::as_str) {
                    if let Some(norm) = normalize_audio_language_token(name) {
                        push_unique_audio_lang(&mut out, norm);
                    }
                }
            }
        }
    }

    for lang in extract_audio_languages_from_title_or_label(title) {
        push_unique_audio_lang(&mut out, lang);
    }

    if out.is_empty() {
        if let Some(country_val) = meta.get("country") {
            match country_val {
                Value::String(s) => {
                    for part in s.split([',', '/']) {
                        if let Some(lang) = country_to_primary_language(part) {
                            push_unique_audio_lang(&mut out, lang);
                        }
                    }
                }
                Value::Array(arr) => {
                    for entry in arr.iter().filter_map(Value::as_str) {
                        for part in entry.split([',', '/']) {
                            if let Some(lang) = country_to_primary_language(part) {
                                push_unique_audio_lang(&mut out, lang);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(links) = meta.get("links").and_then(Value::as_array) {
            for link in links {
                let cat = link.get("category").and_then(Value::as_str).unwrap_or("");
                if cat.eq_ignore_ascii_case("country") {
                    if let Some(name) = link.get("name").and_then(Value::as_str) {
                        if let Some(lang) = country_to_primary_language(name) {
                            push_unique_audio_lang(&mut out, lang);
                        }
                    }
                }
            }
        }
    }

    out
}

async fn fetch_cinemeta_meta_languages(
    http: &Client,
    stremio_type: &str,
    imdb_id: &str,
    title: &str,
) -> Vec<String> {
    let url = format!(
        "https://v3-cinemeta.strem.io/meta/{}/{}.json",
        encode_path_segment(stremio_type),
        encode_path_segment(imdb_id)
    );
    let Ok(resp) = http.get(&url).send().await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = resp.json::<Value>().await else {
        return Vec::new();
    };
    let Some(meta) = body.get("meta") else {
        return Vec::new();
    };
    extract_meta_audio_languages(meta, title)
}

pub async fn enrich_item_language_from_metadata(
    http: &Client,
    addons: &[(String, String, String)],
    item: &CatalogItem,
) -> (Vec<String>, Option<String>) {
    let mut local = extract_audio_languages_from_title_or_label(&item.title);
    for lang in infer_languages_from_genres_and_section(&item.genres, item.section.as_deref()) {
        push_unique_audio_lang(&mut local, lang);
    }
    if !local.is_empty() {
        return (local, None);
    }

    let cinemeta_primary = map_category_to_stremio_type(item.category);
    let cinemeta_alt = if cinemeta_primary == "series" {
        "movie"
    } else {
        "series"
    };

    if let Some(tt_id) = item
        .external_ids
        .imdb_id
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("tt"))
    {
        for cand_type in [cinemeta_primary, cinemeta_alt] {
            let langs = fetch_cinemeta_meta_languages(http, cand_type, tt_id, &item.title).await;
            if !langs.is_empty() {
                return (langs, None);
            }
        }
    }

    // Query the owning addon's /meta endpoint for direct language metadata or linked IMDb ID
    if let Some((_, source_url, raw_manifest)) =
        addons.iter().find(|(repo_id, _, _)| repo_id == &item.plugin_id)
    {
        if let Ok(manifest) = serde_json::from_str::<Value>(raw_manifest) {
            let base_url = strip_manifest_base(source_url);
            let preferred_type = item
                .stremio_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(cinemeta_primary);
            for cand_type in build_candidate_stremio_types(preferred_type, &manifest, "meta", &item.item_id) {
                let url = format!(
                    "{base_url}/meta/{}/{}.json",
                    encode_path_segment(&cand_type),
                    encode_path_segment(&item.item_id)
                );
                let Ok(resp) = http.get(&url).send().await else {
                    continue;
                };
                if !resp.status().is_success() {
                    continue;
                }
                let Ok(body) = resp.json::<Value>().await else {
                    continue;
                };
                let Some(meta) = body
                    .get("meta")
                    .filter(|m| m.as_object().is_some_and(|obj| !obj.is_empty()))
                else {
                    continue;
                };
                let found_imdb = meta
                    .get("imdb_id")
                    .or_else(|| meta.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.starts_with("tt"))
                    .map(ToString::to_string);

                let langs = extract_meta_audio_languages(meta, &item.title);
                if !langs.is_empty() {
                    return (langs, found_imdb);
                }
                if let Some(ref tt) = found_imdb {
                    let cm_types = if cand_type.eq_ignore_ascii_case("series") {
                        ["series", "movie"]
                    } else if cand_type.eq_ignore_ascii_case("movie") {
                        ["movie", "series"]
                    } else {
                        [cinemeta_primary, cinemeta_alt]
                    };
                    for cm_type in cm_types {
                        let cm_langs =
                            fetch_cinemeta_meta_languages(http, cm_type, tt, &item.title).await;
                        if !cm_langs.is_empty() {
                            return (cm_langs, Some(tt.clone()));
                        }
                    }
                }
                if is_meaningful_stremio_meta(meta) {
                    break;
                }
            }
        }
    }

    // Final fallback: exact-title Cinemeta search match
    let clean_title = strip_bracket_tags(&item.title);
    let target_norm = normalize_match_title(&clean_title);
    if target_norm.len() >= 2 {
        for cand_type in [cinemeta_primary, cinemeta_alt] {
            let search_url = format!(
                "https://v3-cinemeta.strem.io/catalog/{}/top/search={}.json",
                encode_path_segment(cand_type),
                encode_path_segment(&clean_title)
            );
            let Ok(resp) = http.get(&search_url).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(body) = resp.json::<Value>().await else {
                continue;
            };
            let Some(metas) = body.get("metas").and_then(Value::as_array) else {
                continue;
            };

            let matched = metas.iter().find(|m| {
                let candidate_name = m
                    .get("name")
                    .or_else(|| m.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if normalize_match_title(candidate_name) != target_norm {
                    return false;
                }
                if let (Some(item_yr), Some(meta_yr)) = (
                    item.year,
                    m.get("releaseInfo")
                        .and_then(Value::as_str)
                        .and_then(parse_year_prefix),
                ) {
                    (meta_yr - item_yr).abs() <= 1
                } else {
                    true
                }
            });

            if let Some(m) = matched {
                let matched_id = m.get("id").and_then(Value::as_str).map(str::trim);
                let direct_langs = extract_meta_audio_languages(m, &item.title);
                if !direct_langs.is_empty() {
                    let tt_opt = matched_id
                        .filter(|id| id.starts_with("tt"))
                        .map(ToString::to_string);
                    return (direct_langs, tt_opt);
                }
                if let Some(id) = matched_id {
                    let cm_langs =
                        fetch_cinemeta_meta_languages(http, cand_type, id, &item.title).await;
                    if !cm_langs.is_empty() {
                        let tt_opt = id.starts_with("tt").then(|| id.to_string());
                        return (cm_langs, tt_opt);
                    }
                }
            }
        }
    }

    (Vec::new(), None)
}


use crate::error::AppError;
use crate::models::{
    AspectRatio, MediaCategory, MediaItem, PluginRepository, QualityBadge, StreamType,
};
use crate::repo::validate_http_url;
use chrono::Utc;
use url::Url;

pub fn is_m3u_content(raw: &str) -> bool {
    let trimmed = raw.trim_start_matches('\u{feff}').trim_start();
    trimmed
        .lines()
        .take(5)
        .any(|line| {
            let upper = line.trim().to_ascii_uppercase();
            upper.starts_with("#EXTM3U") || upper.starts_with("#EXTINF:")
        })
}

pub fn parse_m3u_to_repository(
    raw: &str,
    source_url: Option<&str>,
    fallback_name: Option<&str>,
) -> Result<PluginRepository, AppError> {
    if !is_m3u_content(raw) {
        return Err(AppError::RepoValidationFailed {
            message: "Content is not a valid M3U/M3U8 playlist (#EXTM3U or #EXTINF missing)"
                .to_string(),
        });
    }

    let normalized = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut items: Vec<MediaItem> = Vec::new();
    let mut pending_meta: Option<(String, Option<String>, Option<String>)> = None;

    for raw_line in normalized.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if line.to_ascii_uppercase().starts_with("#EXTINF:") {
            let after_colon = &line[8..];
            let (attrs_part, display_title) = split_extinf_title(after_colon);
            let tvg_name = extract_attr(attrs_part, "tvg-name");
            let tvg_logo = extract_attr(attrs_part, "tvg-logo");
            let group_title = extract_attr(attrs_part, "group-title");

            let title = if !display_title.trim().is_empty() {
                display_title.trim().to_string()
            } else if let Some(n) = tvg_name.filter(|s| !s.trim().is_empty()) {
                n.trim().to_string()
            } else {
                format!("Stream {}", items.len() + 1)
            };

            let valid_logo = tvg_logo
                .as_deref()
                .and_then(|u| validate_http_url(u, "tvg-logo").ok());

            pending_meta = Some((title, valid_logo, group_title));
            continue;
        }

        if line.starts_with('#') {
            continue;
        }

        let Ok(valid_url) = validate_http_url(line, "m3u.streamUrl") else {
            pending_meta = None;
            continue;
        };

        let (title, poster_url, group_title) = pending_meta.take().unwrap_or_else(|| {
            (format!("Stream {}", items.len() + 1), None, None)
        });

        let category = infer_category(group_title.as_deref());
        let stream_type = infer_stream_type(&valid_url);
        let quality = infer_quality(&title, &valid_url, stream_type);
        let idx = items.len() + 1;
        let item_id = format!("m3u-{idx}-{}", slugify(&title, 28));

        let section = group_title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(80).collect::<String>());

        items.push(MediaItem {
            id: item_id,
            title,
            category,
            stream_url: Some(valid_url),
            stream_type: Some(stream_type),
            quality,
            sources: None,
            seasons: None,
            poster_url,
            aspect_ratio: AspectRatio::Landscape,
            description: group_title.map(|g| format!("Group: {g}")),
            year: None,
            duration_label: if category == MediaCategory::Live {
                Some("LIVE".to_string())
            } else {
                None
            },
            external_ids: None,
            section,
            backdrop_url: None,
            rating: None,
            genres: Vec::new(),
            audio_languages: Vec::new(),
            stremio_type: None,
        });
    }

    if items.is_empty() {
        return Err(AppError::RepoValidationFailed {
            message: "M3U playlist contained no playable http:// or https:// stream URLs"
                .to_string(),
        });
    }

    let (repo_id, repo_name) = derive_repo_identity(source_url, fallback_name, &items);

    Ok(PluginRepository {
        repo_version: 1,
        id: repo_id,
        name: repo_name,
        description: format!("Imported M3U playlist ({} entries)", items.len()),
        author: Some("M3U Import".to_string()),
        updated_at: Some(Utc::now().format("%Y-%m-%d").to_string()),
        items,
    })
}

fn split_extinf_title(meta: &str) -> (&str, &str) {
    let mut in_quotes = false;
    let mut split_idx: Option<usize> = None;
    for (idx, ch) in meta.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                split_idx = Some(idx);
            }
            _ => {}
        }
    }
    match split_idx {
        Some(idx) => (&meta[..idx], &meta[idx + 1..]),
        None => (meta, ""),
    }
}

fn extract_attr(attrs: &str, key: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let needle = format!("{key}=\"");
    let start = lower.find(&needle)? + needle.len();
    let rest = &attrs[start..];
    let end = rest.find('"')?;
    let val = rest[..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn infer_category(group_title: Option<&str>) -> MediaCategory {
    let Some(g) = group_title else {
        return MediaCategory::Live;
    };
    let lower = g.to_ascii_lowercase();
    if lower.contains("movie") || lower.contains("film") || lower.contains("cinema") || lower.contains("vod") {
        MediaCategory::Movies
    } else {
        MediaCategory::Live
    }
}

fn infer_stream_type(url: &str) -> StreamType {
    let lower = url.to_ascii_lowercase();
    if lower.contains(".mp4") || lower.contains(".mkv") || lower.contains(".webm") {
        StreamType::Mp4
    } else {
        StreamType::Hls
    }
}

fn infer_quality(title: &str, url: &str, stream_type: StreamType) -> QualityBadge {
    let combined = format!("{title} {url}").to_ascii_lowercase();
    if combined.contains("4k") || combined.contains("2160p") || combined.contains("uhd") {
        QualityBadge::Uhd4k
    } else if combined.contains("1080p") || combined.contains("fhd") {
        QualityBadge::Fhd1080p
    } else if combined.contains("720p") || combined.contains("hd") {
        QualityBadge::Hd720p
    } else if stream_type == StreamType::Hls {
        QualityBadge::Hls
    } else {
        QualityBadge::Sd
    }
}

fn derive_repo_identity(
    source_url: Option<&str>,
    fallback_name: Option<&str>,
    items: &[MediaItem],
) -> (String, String) {
    if let Some(raw_url) = source_url {
        if let Ok(parsed) = Url::parse(raw_url) {
            let host = parsed.host_str().unwrap_or("playlist");
            let last_seg = parsed
                .path_segments()
                .and_then(|mut segs| segs.next_back())
                .unwrap_or("playlist")
                .trim_end_matches(".m3u8")
                .trim_end_matches(".m3u");
            let name = if !last_seg.is_empty() && last_seg != "/" {
                format!("{host} — {last_seg}")
            } else {
                host.to_string()
            };
            let slug = slugify(&format!("m3u-{host}-{last_seg}"), 56);
            return (slug, name);
        }
    }

    if let Some(name) = fallback_name.filter(|s| !s.trim().is_empty()) {
        return (slugify(&format!("m3u-{name}"), 56), name.trim().to_string());
    }

    let first_title = items.first().map(|i| i.title.as_str()).unwrap_or("playlist");
    let hash = Utc::now().timestamp() % 10_000;
    (
        slugify(&format!("m3u-{first_title}-{hash}"), 56),
        "Imported M3U Playlist".to_string(),
    )
}

pub fn slugify(input: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= max_len {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.len() < 2 {
        "m3u-playlist".to_string()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_m3u_entries_and_skips_unsafe_urls() {
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-name=\"Big Buck, Bunny\" tvg-logo=\"https://example.com/bbb.jpg\" group-title=\"Open Movies\",Big Buck Bunny 1080p\n",
            "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8\n",
            "#EXTINF:-1 group-title=\"News\",Blocked Local\n",
            "file:///C:/secret.mp4\n",
            "#EXTINF:-1 group-title=\"Live TV\",BipBop Live\n",
            "https://devstreaming-cdn.apple.com/videos/streaming/examples/img_bipbop_adv_example_fmp4/master.m3u8\n"
        );

        let repo = parse_m3u_to_repository(playlist, Some("https://example.com/tv.m3u"), None)
            .expect("parses m3u");
        assert_eq!(repo.items.len(), 2);
        assert_eq!(repo.items[0].title, "Big Buck Bunny 1080p");
        assert_eq!(repo.items[0].category, MediaCategory::Movies);
        assert_eq!(repo.items[0].quality, QualityBadge::Fhd1080p);
        assert_eq!(
            repo.items[0].poster_url.as_deref(),
            Some("https://example.com/bbb.jpg")
        );
        assert_eq!(repo.items[1].category, MediaCategory::Live);
    }
}

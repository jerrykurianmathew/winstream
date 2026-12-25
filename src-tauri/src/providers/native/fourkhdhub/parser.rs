use crate::providers::native::{
    detect_codec, extract_4digit_year, parse_resolution, parse_season_episode, parse_size_bytes,
    resolution_label,
};
use crate::providers::{ProviderEpisode, ProviderMediaDetails, ProviderMediaItem};
use scraper::{ElementRef, Html, Selector};
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;
use url::Url;

static SEL_CARD: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a.movie-card").unwrap());
static SEL_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".movie-card-title").unwrap());
static SEL_META: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".movie-card-meta").unwrap());
static SEL_IMG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("img").unwrap());
static SEL_H1: LazyLock<Selector> = LazyLock::new(|| Selector::parse("h1").unwrap());
static SEL_CONTENT_DESC: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".content-section p.mt-4").unwrap());
static SEL_METADATA_ITEM: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".metadata-item").unwrap());
static SEL_METADATA_LABEL: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".metadata-label").unwrap());
static SEL_METADATA_VALUE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".metadata-value").unwrap());
static SEL_EPISODE_ITEM: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("#episodes .episode-download-item").unwrap());
static SEL_DOWNLOAD_ITEM: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".download-item").unwrap());
static SEL_EPISODE_FILE_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".episode-file-title").unwrap());
static SEL_FILE_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".file-title").unwrap());
static SEL_LINK_HREF: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());
static SEL_BADGE_SIZE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".badge-size, .badge").unwrap());
static SEL_OG_IMAGE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[property=\"og:image\"]").unwrap());
static SEL_OG_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[property=\"og:title\"]").unwrap());
static SEL_META_DESC: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[name=\"description\"]").unwrap());

#[derive(Debug, Clone)]
pub struct ParsedMirror {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct ParsedRelease {
    pub filename: String,
    pub quality: Option<String>,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub size_bytes: Option<u64>,
    pub resolution_u32: u32,
    pub mirrors: Vec<ParsedMirror>,
}

pub fn parse_search(base: &Url, html: &str) -> Vec<ProviderMediaItem> {
    let document = Html::parse_document(html);
    let mut items = Vec::new();
    for node in document.select(&SEL_CARD) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let Ok(url) = base.join(href) else {
            continue;
        };
        if url.host_str() != base.host_str() {
            continue;
        }
        let title = text_of(node.select(&SEL_TITLE).next()).unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let meta_text = text_of(node.select(&SEL_META).next()).unwrap_or_default();
        let year = extract_4digit_year(&meta_text);
        let media_type = if href.contains("-series-") {
            "tv"
        } else {
            "movie"
        }
        .to_string();
        let poster = node
            .select(&SEL_IMG)
            .next()
            .and_then(|img| img.value().attr("src"))
            .unwrap_or_default()
            .to_string();
        items.push(ProviderMediaItem {
            id: url.path().to_string(),
            title,
            poster,
            media_type,
            year,
            genres: Vec::new(),
            section: None,
            language: None,
        });
    }
    items
}

pub fn parse_details(id: &str, html: &str) -> Result<ProviderMediaDetails, String> {
    let document = Html::parse_document(html);
    let raw_title = document
        .select(&SEL_H1)
        .find_map(|node| text_of(Some(node)))
        .filter(|t| !t.is_empty())
        .or_else(|| meta_content(&document, &SEL_OG_TITLE))
        .ok_or_else(|| "4KHDHub details page missing title".to_string())?;
    let title = strip_trailing_year(&raw_title);
    let description = document
        .select(&SEL_CONTENT_DESC)
        .find_map(|node| text_of(Some(node)))
        .or_else(|| meta_content(&document, &SEL_META_DESC))
        .unwrap_or_default();
    let poster = meta_content(&document, &SEL_OG_IMAGE).unwrap_or_default();

    let mut seasons_map: BTreeMap<u32, BTreeMap<u32, ProviderEpisode>> = BTreeMap::new();
    for node in document.select(&SEL_EPISODE_ITEM) {
        let filename = text_of(node.select(&SEL_EPISODE_FILE_TITLE).next()).unwrap_or_default();
        let Some((season, episode)) = parse_season_episode(&filename) else {
            continue;
        };
        seasons_map
            .entry(season)
            .or_default()
            .entry(episode)
            .or_insert_with(|| ProviderEpisode {
                id: format!("{season}:{episode}"),
                season,
                episode,
                title: format!("Episode {episode}"),
            });
    }
    let episodes: Vec<ProviderEpisode> = seasons_map
        .into_values()
        .flat_map(BTreeMap::into_values)
        .collect();
    let media_type = if id.contains("-series-") || !episodes.is_empty() {
        "tv"
    } else {
        "movie"
    }
    .to_string();

    Ok(ProviderMediaDetails {
        id: id.to_string(),
        title,
        poster,
        description,
        media_type,
        episodes,
        dubs: Vec::new(),
    })
}

pub fn parse_releases_with_options(
    html: &str,
    season: u32,
    episode: u32,
    allow_http: bool,
) -> Vec<ParsedRelease> {
    let document = Html::parse_document(html);
    let item_sel = if season > 0 {
        &*SEL_EPISODE_ITEM
    } else {
        &*SEL_DOWNLOAD_ITEM
    };
    let title_sel = if season > 0 {
        &*SEL_EPISODE_FILE_TITLE
    } else {
        &*SEL_FILE_TITLE
    };
    let page_language =
        find_metadata(&document, "Audios:").and_then(|v| normalize_language_label(&v));
    let mut grouped: HashMap<String, ParsedRelease> = HashMap::new();

    for item in document.select(item_sel) {
        let filename = text_of(item.select(title_sel).next()).unwrap_or_default();
        if filename.is_empty() || is_archive(&filename) {
            continue;
        }
        let parsed_se = parse_season_episode(&filename);
        if season > 0 && parsed_se != Some((season, episode)) {
            continue;
        }
        let mirrors: Vec<ParsedMirror> = item
            .select(&SEL_LINK_HREF)
            .filter_map(|link| {
                let href = link.value().attr("href")?;
                let scheme_ok = href.starts_with("https://")
                    || (allow_http && href.starts_with("http://"));
                if !scheme_ok || href.contains("logout") {
                    return None;
                }
                let label = text_of(Some(link)).unwrap_or_else(|| "Source".to_string());
                Some(ParsedMirror {
                    label,
                    url: href.to_string(),
                })
            })
            .take(12)
            .collect();
        if mirrors.is_empty() {
            continue;
        }

        let size_bytes = item
            .select(&SEL_BADGE_SIZE)
            .filter_map(|n| text_of(Some(n)))
            .find_map(|text| parse_size_bytes(&text));
        let res_u32 = parse_resolution(&filename).unwrap_or(0);
        let key = normalize_filename(&filename);

        let entry = grouped.entry(key).or_insert_with(|| ParsedRelease {
            filename: filename.clone(),
            quality: (res_u32 > 0).then(|| resolution_label(res_u32)),
            codec: detect_codec(&filename),
            language: detect_language(&filename).or_else(|| page_language.clone()),
            size_bytes,
            resolution_u32: res_u32,
            mirrors: Vec::new(),
        });
        for m in mirrors {
            if !entry.mirrors.iter().any(|existing| existing.url == m.url) {
                entry.mirrors.push(m);
            }
        }
    }

    let mut releases: Vec<ParsedRelease> = grouped.into_values().collect();
    releases.sort_by(|a, b| {
        b.resolution_u32
            .cmp(&a.resolution_u32)
            .then_with(|| b.size_bytes.unwrap_or(0).cmp(&a.size_bytes.unwrap_or(0)))
    });
    releases
}

fn text_of(node: Option<ElementRef<'_>>) -> Option<String> {
    node.map(|n| n.text().collect::<Vec<_>>().join(" "))
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty())
}

fn meta_content(document: &Html, selector: &Selector) -> Option<String> {
    document
        .select(selector)
        .next()
        .and_then(|n| n.value().attr("content"))
        .map(ToString::to_string)
}

fn find_metadata(document: &Html, label: &str) -> Option<String> {
    document.select(&SEL_METADATA_ITEM).find_map(|node| {
        let current = text_of(node.select(&SEL_METADATA_LABEL).next())?;
        (current == label).then(|| text_of(node.select(&SEL_METADATA_VALUE).next()))?
    })
}

pub fn strip_trailing_year(value: &str) -> String {
    let trimmed = value.trim();
    let bytes = trimmed.as_bytes();
    let Some(start) = bytes.len().checked_sub(6) else {
        return trimmed.to_string();
    };
    if !trimmed.is_char_boundary(start) {
        return trimmed.to_string();
    }
    let is_year = bytes[start] == b'('
        && bytes[bytes.len() - 1] == b')'
        && bytes[start + 1..bytes.len() - 1]
            .iter()
            .all(u8::is_ascii_digit);
    if is_year {
        trimmed[..start].trim_end().to_string()
    } else {
        trimmed.to_string()
    }
}

fn detect_language(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let patterns: &[(&[&str], &str)] = &[
        (&["hindi", "hin"], "Hindi"),
        (&["english", "eng"], "English"),
        (&["tamil", "tam"], "Tamil"),
        (&["telugu", "tel"], "Telugu"),
        (&["kannada", "kan"], "Kannada"),
        (&["malayalam", "mal"], "Malayalam"),
        (&["bengali", "ben", "bangla"], "Bengali"),
        (&["japanese", "jap", "jpn"], "Japanese"),
        (&["korean", "kor"], "Korean"),
        (&["spanish", "spa", "esp"], "Spanish"),
        (&["french", "fre", "fra"], "French"),
    ];
    let mut found: Vec<(usize, &str)> = Vec::new();
    for (tokens, lang) in patterns {
        for tok in *tokens {
            let mut search_from = 0usize;
            while let Some(rel) = lower[search_from..].find(tok) {
                let start = search_from + rel;
                let end = start + tok.len();
                let prev_ok = start == 0
                    || lower[..start]
                        .chars()
                        .next_back()
                        .is_none_or(|c| !c.is_alphabetic());
                let next_ok = end >= lower.len()
                    || lower[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_alphabetic());
                if prev_ok && next_ok {
                    if !found.iter().any(|(_, existing)| existing == lang) {
                        found.push((start, lang));
                    }
                    break;
                }
                search_from = start + 1;
            }
        }
    }
    if !found.is_empty() {
        found.sort_by_key(|(pos, _)| *pos);
        return Some(
            found
                .into_iter()
                .map(|(_, l)| l)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    if lower.contains("multi audio") || lower.contains("multi-audio") {
        Some("Multi Audio".to_string())
    } else if lower.contains("dual audio") || lower.contains("dual-audio") {
        Some("Dual Audio".to_string())
    } else {
        None
    }
}

fn normalize_language_label(value: &str) -> Option<String> {
    if let Some(detected) = detect_language(value) {
        return Some(detected);
    }
    let clean = value
        .split(['|', '/', '+', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    if clean.is_empty()
        || clean.len() > 80
        || matches!(clean.to_ascii_lowercase().as_str(), "n/a" | "na" | "unknown")
    {
        None
    } else {
        Some(clean)
    }
}

fn is_archive(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.ends_with(".zip") || lower.contains("complete season") || lower.contains("season pack")
}

fn normalize_filename(value: &str) -> String {
    value
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_details_and_releases_fixtures() {
        let search_html = r#"<html><body>
<a class="movie-card" href="/movie-example-2024">
  <span class="movie-card-title">Example Movie</span>
  <span class="movie-card-meta">2024 • 2h 10m</span>
  <img src="https://img.example.com/poster1.jpg">
</a>
<a class="movie-card" href="/example-series-s01-2023">
  <span class="movie-card-title">Example Series</span>
  <span class="movie-card-meta">2023 • S01-S03</span>
  <img src="https://img.example.com/poster2.jpg">
</a>
<a class="movie-card" href="https://other.example.com/movie-external-2024">
  <span class="movie-card-title">External Movie</span>
</a>
<a class="movie-card" href="/movie-notitle-2024">
  <span class="movie-card-meta">2024</span>
</a>
</body></html>"#;
        let base = Url::parse("https://4khdhub.example/").unwrap();
        let items = parse_search(&base, search_html);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "/movie-example-2024");
        assert_eq!(items[0].media_type, "movie");
        assert_eq!(items[0].year, Some(2024));
        assert_eq!(items[1].media_type, "tv");

        let details_html = r#"<html><head>
<meta property="og:image" content="https://img.example.com/details.jpg">
<meta name="description" content="Fallback description.">
</head><body>
<h1>Example Details (2024)</h1>
<div class="content-section"><p class="mt-4">A fixture description.</p></div>
<div id="episodes">
  <div class="episode-download-item"><span class="episode-file-title">Example Show S01E01 1080p.mkv</span></div>
  <div class="episode-download-item"><span class="episode-file-title">Example Show S01E02 1080p.mkv</span></div>
  <div class="episode-download-item"><span class="episode-file-title">Example Show S02E01 720p.mkv</span></div>
</div>
</body></html>"#;
        let details = parse_details("/example-series-s01-2024", details_html).unwrap();
        assert_eq!(details.title, "Example Details");
        assert_eq!(details.description, "A fixture description.");
        assert_eq!(details.episodes.len(), 3);
        assert_eq!(details.episodes[2].id, "2:1");

        let releases_html = r#"<html><body>
<div class="metadata-item"><span class="metadata-label">Audios:</span><span class="metadata-value">Hindi Dubbed</span></div>
<div class="download-item">
  <span class="file-title">Example.Movie.2024.1080p.WEB-DL.x264.DDP5.1-Hindi.ENG.mkv</span>
  <span class="badge-size">1.4 GB</span>
  <a href="https://hubcloud.example.com/drive/fixture1">HubCloud</a>
  <a href="https://cdn.example.com/movie.mkv">Direct</a>
  <a href="https://example.com/logout">Logout</a>
</div>
<div class="download-item">
  <span class="file-title">Example.Movie.2024.2160p.WEB-DL.x265.mkv</span>
  <span class="badge-size">4.2 GB</span>
  <a href="https://cdn.example.com/movie-4k.mkv">Direct 4K</a>
</div>
<div class="download-item">
  <span class="file-title">Example.Movie.2024.1080p.WEB-DL.x264.DDP5.1-Hindi.ENG.mkv</span>
  <a href="https://cdn.example.com/movie-alt.mkv">Mirror</a>
</div>
<div id="episodes">
  <div class="episode-download-item">
    <span class="episode-file-title">Example.Show.S01E01.720p.WEB-DL.mkv</span>
    <span class="badge-size">700 MB</span>
    <a href="https://cdn.example.com/ep1.mkv">Direct</a>
  </div>
</div>
</body></html>"#;
        let movie_rels = parse_releases_with_options(releases_html, 0, 0, false);
        assert_eq!(movie_rels.len(), 2);
        assert_eq!(movie_rels[0].quality.as_deref(), Some("2160p"));
        assert_eq!(movie_rels[0].codec.as_deref(), Some("HEVC"));
        assert_eq!(movie_rels[1].mirrors.len(), 3);
        assert_eq!(movie_rels[1].language.as_deref(), Some("Hindi, English"));

        let ep_rels = parse_releases_with_options(releases_html, 1, 1, false);
        assert_eq!(ep_rels.len(), 1);
        assert_eq!(ep_rels[0].quality.as_deref(), Some("720p"));
    }

    #[test]
    fn strip_trailing_year_handles_multibyte_and_short_titles() {
        assert_eq!(strip_trailing_year("英雄éé"), "英雄éé");
        assert_eq!(strip_trailing_year("アニメ (2023)"), "アニメ");
        assert_eq!(strip_trailing_year("Short"), "Short");
        assert_eq!(strip_trailing_year("Not A Year (20x4)"), "Not A Year (20x4)");
    }
}

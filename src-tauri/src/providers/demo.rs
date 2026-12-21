use crate::demo::DEMO_REPO_JSON;
use crate::models::{MediaCategory, PluginRepository};
use crate::providers::{
    MediaProvider, ProviderEpisode, ProviderMediaDetails, ProviderMediaItem, ProviderStreamSource,
    ProviderSubtitleTrack,
};
use async_trait::async_trait;

pub struct PublicDemoProvider {
    id: String,
    name: String,
    repo: PluginRepository,
}

impl PublicDemoProvider {
    pub fn new(id: String, name: String) -> Result<Self, String> {
        let repo: PluginRepository = serde_json::from_str(DEMO_REPO_JSON)
            .map_err(|e| format!("Failed to parse embedded demo streams: {e}"))?;
        Ok(Self { id, name, repo })
    }

    fn media_type_label(category: MediaCategory) -> String {
        match category {
            MediaCategory::Series | MediaCategory::Anime => "tv".to_string(),
            MediaCategory::Movies | MediaCategory::Live => "movie".to_string(),
        }
    }
}

#[async_trait]
impl MediaProvider for PublicDemoProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> &str {
        "demo"
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let q = query.trim().to_ascii_lowercase();
        let items = self
            .repo
            .items
            .iter()
            .filter(|item| {
                if q.is_empty() {
                    return true;
                }
                item.title.to_ascii_lowercase().contains(&q)
                    || item
                        .description
                        .as_deref()
                        .is_some_and(|d| d.to_ascii_lowercase().contains(&q))
            })
            .map(|item| ProviderMediaItem {
                id: item.id.clone(),
                title: item.title.clone(),
                poster: item.poster_url.clone().unwrap_or_default(),
                media_type: Self::media_type_label(item.category),
                year: item.year,
            })
            .collect();
        Ok(items)
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let item = self
            .repo
            .items
            .iter()
            .find(|i| i.id == media_id)
            .ok_or_else(|| format!("Demo item '{media_id}' not found."))?;

        let episodes = item
            .seasons
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .flat_map(|season| {
                season.episodes.iter().map(move |ep| ProviderEpisode {
                    id: format!("S{:02}E{:02}", season.season_number, ep.episode_number),
                    season: season.season_number,
                    episode: ep.episode_number,
                    title: ep.title.clone(),
                })
            })
            .collect();

        Ok(ProviderMediaDetails {
            id: item.id.clone(),
            title: item.title.clone(),
            poster: item.poster_url.clone().unwrap_or_default(),
            description: item.description.clone().unwrap_or_default(),
            media_type: Self::media_type_label(item.category),
            episodes,
        })
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let item = self
            .repo
            .items
            .iter()
            .find(|i| i.id == media_id)
            .ok_or_else(|| format!("Demo item '{media_id}' not found."))?;

        let map_subs = |subs: &[crate::models::SubtitleTrack]| -> Vec<ProviderSubtitleTrack> {
            subs.iter()
                .map(|s| ProviderSubtitleTrack {
                    url: s.url.clone(),
                    lang: s.lang.clone().unwrap_or_else(|| s.label.clone()),
                })
                .collect()
        };

        if let Some(ep_key) = episode_id.map(str::trim).filter(|s| !s.is_empty()) {
            for season in item.seasons.as_deref().unwrap_or(&[]) {
                for ep in &season.episodes {
                    let key = format!("S{:02}E{:02}", season.season_number, ep.episode_number);
                    if key.eq_ignore_ascii_case(ep_key) {
                        if let Some(ep_sources) = ep.sources.as_deref().filter(|s| !s.is_empty()) {
                            return Ok(ep_sources
                                .iter()
                                .map(|src| ProviderStreamSource {
                                    url: src.url.clone(),
                                    quality: src.quality.as_str().to_string(),
                                    referer: None,
                                    user_agent: None,
                                    headers: std::collections::HashMap::new(),
                                    subtitles: map_subs(src.subtitles.as_deref().unwrap_or(&[])),
                                })
                                .collect());
                        }
                        if let Some(url) = &ep.stream_url {
                            return Ok(vec![ProviderStreamSource {
                                url: url.clone(),
                                quality: ep
                                    .quality
                                    .as_ref()
                                    .map(|q| q.as_str().to_string())
                                    .unwrap_or_else(|| "HLS".to_string()),
                                referer: None,
                                user_agent: None,
                                headers: std::collections::HashMap::new(),
                                subtitles: Vec::new(),
                            }]);
                        }
                    }
                }
            }
        }

        if let Some(item_sources) = item.sources.as_deref().filter(|s| !s.is_empty()) {
            return Ok(item_sources
                .iter()
                .map(|src| ProviderStreamSource {
                    url: src.url.clone(),
                    quality: src.quality.as_str().to_string(),
                    referer: None,
                    user_agent: None,
                    headers: std::collections::HashMap::new(),
                    subtitles: map_subs(src.subtitles.as_deref().unwrap_or(&[])),
                })
                .collect());
        }

        if let Some(url) = &item.stream_url {
            return Ok(vec![ProviderStreamSource {
                url: url.clone(),
                quality: item.quality.as_str().to_string(),
                referer: None,
                user_agent: None,
                headers: std::collections::HashMap::new(),
                subtitles: Vec::new(),
            }]);
        }

        Ok(Vec::new())
    }

    fn supported_feeds(&self) -> (bool, bool, bool) {
        (true, true, true)
    }

    async fn get_feed(&self, feed: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let lower = feed.trim().to_ascii_lowercase();
        let items = self
            .repo
            .items
            .iter()
            .filter(|item| match lower.as_str() {
                "movies" => matches!(item.category, MediaCategory::Movies | MediaCategory::Live),
                "series" => matches!(item.category, MediaCategory::Series | MediaCategory::Anime),
                _ => true,
            })
            .map(|item| ProviderMediaItem {
                id: item.id.clone(),
                title: item.title.clone(),
                poster: item.poster_url.clone().unwrap_or_default(),
                media_type: Self::media_type_label(item.category),
                year: item.year,
            })
            .collect();
        Ok(items)
    }
}

use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiSearchResponse {
    #[serde(default)]
    pub data: Option<Vec<DramachiSearchItem>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DramachiSearchItem {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiTitleDetailsResponse {
    #[serde(default)]
    pub album: Option<Vec<DramachiAlbumItem>>,
    #[serde(default)]
    pub seasons: Option<HashMap<String, DramachiSeasonGroup>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiAlbumItem {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub storyline: Option<String>,
    #[serde(default)]
    pub thumb: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiSeasonGroup {
    #[serde(default)]
    pub versions: Option<Vec<DramachiSeasonVersion>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiSeasonVersion {
    #[serde(default)]
    pub version_name: String,
    #[serde(default)]
    pub rip: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiEpisodeListResponse {
    #[serde(default)]
    pub episode_list: Option<Vec<DramachiEpisodeItem>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiEpisodeItem {
    #[serde(default)]
    pub f_title: String,
    #[serde(default)]
    pub fid: String,
    #[serde(default)]
    pub disk: String,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiFileInfoResponse {
    #[serde(default, rename = "fileInfo")]
    pub file_info: Option<Vec<DramachiFileInfo>>,
    #[serde(default, rename = "hostInfo")]
    pub host_info: Option<DramachiHostInfo>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiFileInfo {
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DramachiHostInfo {
    #[serde(default)]
    pub host: String,
}

pub mod simkl;

use crate::error::AppError;
use crate::models::{
    ExternalIds, MediaCategory, SimklAccountStatus, SimklStatus, SimklSyncSummary,
};
use async_trait::async_trait;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrobbleAction {
    Start,
    Pause,
    Stop,
}

#[derive(Debug, Clone)]
pub struct ScrobbleEvent {
    pub action: ScrobbleAction,
    pub title: String,
    pub category: MediaCategory,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub progress_pct: f64,
    pub external_ids: Option<ExternalIds>,
    pub completed: bool,
}

#[async_trait]
pub trait TrackerProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    async fn account_status(&self) -> Result<SimklAccountStatus, AppError>;
    async fn sync_lists(&self) -> Result<SimklSyncSummary, AppError>;
    async fn scrobble(&self, event: ScrobbleEvent) -> Result<(), AppError>;
    async fn update_status(
        &self,
        ids: &ExternalIds,
        title: &str,
        year: Option<i32>,
        category: MediaCategory,
        status: SimklStatus,
    ) -> Result<(), AppError>;
    async fn disconnect(&self) -> Result<(), AppError>;
}

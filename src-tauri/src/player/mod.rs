pub mod embedded;
pub mod mpv;
pub mod stream_dispatch;

use crate::error::AppError;
use crate::models::{LaunchResult, MpvStatus, PlayRequest};
use crate::storage::Database;
use crate::tracker::TrackerProvider;
use std::sync::Arc;
use tauri::AppHandle;

pub trait PlayerBackend: Send + Sync {
    fn check_status(&self, custom_path: Option<&str>) -> MpvStatus;
    fn launch(
        &self,
        request: PlayRequest,
        db: Database,
        tracker: Arc<dyn TrackerProvider>,
        app: Option<AppHandle>,
    ) -> Result<LaunchResult, AppError>;
}

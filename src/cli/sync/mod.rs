pub mod local_scanner;
pub mod remote_scanner;
pub mod file_comparator;
pub mod sync_engine;

pub use local_scanner::LocalScanner;
pub use remote_scanner::RemoteScanner;
pub use file_comparator::{FileComparator, SyncAction};
pub use sync_engine::SyncEngine;

use chrono::{DateTime, Utc};

#[derive(Debug, Clone)]
pub struct FileInfo {
    pub path: String,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
    pub md5: Option<String>,
    pub is_directory: bool,
}

impl FileInfo {
    pub fn new(path: String, size: u64) -> Self {
        Self {
            path,
            size,
            modified: None,
            md5: None,
            is_directory: false,
        }
    }
}
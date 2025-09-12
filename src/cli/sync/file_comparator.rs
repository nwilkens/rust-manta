use super::FileInfo;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum SyncAction {
    Upload { local_file: FileInfo },
    Download { remote_file: FileInfo },
    Delete { file_path: String, is_directory: bool },
    Skip { reason: String },
}

pub struct FileComparator {
    use_md5: bool,
}

impl FileComparator {
    pub fn new(use_md5: bool) -> Self {
        Self { use_md5 }
    }

    pub fn compare_and_plan(
        &self,
        local_files: Vec<FileInfo>,
        remote_files: Vec<FileInfo>,
        reverse: bool,
        delete_extra: bool,
    ) -> Vec<SyncAction> {
        let mut actions = Vec::new();
        
        // Create lookup maps
        let local_map: HashMap<String, FileInfo> = local_files
            .into_iter()
            .map(|f| (f.path.clone(), f))
            .collect();
        
        let remote_map: HashMap<String, FileInfo> = remote_files
            .into_iter()
            .map(|f| (f.path.clone(), f))
            .collect();
        
        if reverse {
            // Manta to local sync
            self.plan_remote_to_local(&local_map, &remote_map, delete_extra, &mut actions);
        } else {
            // Local to Manta sync (default)
            self.plan_local_to_remote(&local_map, &remote_map, delete_extra, &mut actions);
        }
        
        actions
    }

    fn plan_local_to_remote(
        &self,
        local_map: &HashMap<String, FileInfo>,
        remote_map: &HashMap<String, FileInfo>,
        delete_extra: bool,
        actions: &mut Vec<SyncAction>,
    ) {
        // Check each local file
        for (path, local_file) in local_map {
            if let Some(remote_file) = remote_map.get(path) {
                // File exists in both places - compare
                if self.files_differ(local_file, remote_file) {
                    actions.push(SyncAction::Upload { local_file: local_file.clone() });
                } else {
                    actions.push(SyncAction::Skip { 
                        reason: format!("File {} is up to date", path)
                    });
                }
            } else {
                // File only exists locally - upload
                actions.push(SyncAction::Upload { local_file: local_file.clone() });
            }
        }
        
        // Check for remote files that don't exist locally
        if delete_extra {
            for (path, remote_file) in remote_map {
                if !local_map.contains_key(path) {
                    actions.push(SyncAction::Delete { 
                        file_path: path.clone(),
                        is_directory: remote_file.is_directory,
                    });
                }
            }
        }
    }

    fn plan_remote_to_local(
        &self,
        local_map: &HashMap<String, FileInfo>,
        remote_map: &HashMap<String, FileInfo>,
        delete_extra: bool,
        actions: &mut Vec<SyncAction>,
    ) {
        // Check each remote file
        for (path, remote_file) in remote_map {
            if let Some(local_file) = local_map.get(path) {
                // File exists in both places - compare
                if self.files_differ(local_file, remote_file) {
                    actions.push(SyncAction::Download { remote_file: remote_file.clone() });
                } else {
                    actions.push(SyncAction::Skip { 
                        reason: format!("File {} is up to date", path)
                    });
                }
            } else {
                // File only exists remotely - download
                actions.push(SyncAction::Download { remote_file: remote_file.clone() });
            }
        }
        
        // Check for local files that don't exist remotely
        if delete_extra {
            for (path, local_file) in local_map {
                if !remote_map.contains_key(path) {
                    actions.push(SyncAction::Delete { 
                        file_path: path.clone(),
                        is_directory: local_file.is_directory,
                    });
                }
            }
        }
    }

    fn files_differ(&self, local_file: &FileInfo, remote_file: &FileInfo) -> bool {
        // Directory type mismatch
        if local_file.is_directory != remote_file.is_directory {
            return true;
        }
        
        // Skip comparison for directories
        if local_file.is_directory {
            return false;
        }
        
        if self.use_md5 {
            // Compare MD5 hashes if available
            match (&local_file.md5, &remote_file.md5) {
                (Some(local_md5), Some(remote_md5)) => local_md5 != remote_md5,
                _ => {
                    // Fallback to size if MD5 not available
                    local_file.size != remote_file.size
                }
            }
        } else {
            // Compare file sizes (faster but less accurate)
            local_file.size != remote_file.size
        }
    }
}

impl SyncAction {
    pub fn file_path(&self) -> &str {
        match self {
            SyncAction::Upload { local_file } => &local_file.path,
            SyncAction::Download { remote_file } => &remote_file.path,
            SyncAction::Delete { file_path, .. } => file_path,
            SyncAction::Skip { .. } => "",
        }
    }

    pub fn is_directory(&self) -> bool {
        match self {
            SyncAction::Upload { local_file } => local_file.is_directory,
            SyncAction::Download { remote_file } => remote_file.is_directory,
            SyncAction::Delete { is_directory, .. } => *is_directory,
            SyncAction::Skip { .. } => false,
        }
    }
}
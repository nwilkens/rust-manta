use super::{FileInfo, SyncAction};
use crate::cli::common::{CliError, PathUtils, print_verbose, print_error};
use crate::MantaClient;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::collections::HashMap;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use futures::{StreamExt, stream::FuturesUnordered};
use indicatif::{ProgressBar, ProgressStyle};
use urlencoding;

#[derive(Debug, Clone, Default)]
pub struct SyncStats {
    pub uploaded: u64,
    pub downloaded: u64,
    pub deleted: u64,
    pub skipped: u64,
    pub errors: u64,
    pub bytes_uploaded: u64,
    pub bytes_downloaded: u64,
    pub local_scan_time_ms: u64,
    pub remote_scan_time_ms: u64,
    pub sync_execution_time_ms: u64,
    pub total_sync_time_ms: u64,
}

impl SyncStats {
    pub fn total_operations(&self) -> u64 {
        self.uploaded + self.downloaded + self.deleted + self.skipped + self.errors
    }

    pub fn total_bytes_transferred(&self) -> u64 {
        self.bytes_uploaded + self.bytes_downloaded
    }

    pub fn transfer_rate_bytes_per_sec(&self) -> f64 {
        if self.sync_execution_time_ms == 0 {
            0.0
        } else {
            (self.total_bytes_transferred() as f64) / (self.sync_execution_time_ms as f64 / 1000.0)
        }
    }

    pub fn files_per_sec(&self) -> f64 {
        if self.sync_execution_time_ms == 0 {
            0.0
        } else {
            (self.total_operations() as f64) / (self.sync_execution_time_ms as f64 / 1000.0)
        }
    }
}

pub struct SyncEngine {
    client: Arc<MantaClient>,
    account: String,
    base_path: PathBuf,
    dry_run: bool,
    quiet: bool,
    verbose: bool,
    max_concurrent: usize,
}

impl SyncEngine {
    pub fn new(
        client: Arc<MantaClient>, 
        account: String, 
        base_path: PathBuf,
        dry_run: bool, 
        quiet: bool, 
        verbose: bool, 
        max_concurrent: usize
    ) -> Self {
        Self {
            client,
            account,
            base_path,
            dry_run,
            quiet,
            verbose,
            max_concurrent: max_concurrent.max(1), // Ensure at least 1
        }
    }

    pub async fn execute_actions(&self, actions: Vec<SyncAction>) -> Result<SyncStats, CliError> {
        let sync_execution_start = std::time::Instant::now();
        if actions.is_empty() {
            if !self.quiet {
                println!("No changes needed - everything is in sync");
            }
            return Ok(SyncStats::default());
        }

        if !self.quiet {
            println!("Executing {} sync actions...", actions.len());
            if self.dry_run {
                println!("DRY RUN MODE - No actual changes will be made");
            }
        }

        let main_progress = if !self.quiet {
            let pb = ProgressBar::new(actions.len() as u64);
            pb.set_style(ProgressStyle::default_bar()
                .template("[{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} {msg}")
                .unwrap()
                .progress_chars("#>-"));
            pb.set_message("Processing files...");
            Some(pb)
        } else {
            None
        };

        let stats = Arc::new(Mutex::new(SyncStats::default()));
        let progress_bar = Arc::new(main_progress);

        // Group actions by dependency depth
        let grouped_actions = Self::group_actions_by_depth(actions);
        
        print_verbose(self.verbose, &format!("Processing {} depth levels with max {} concurrent operations", grouped_actions.len(), self.max_concurrent));

        // Process each depth level in parallel, but wait for each level to complete before starting the next
        for (depth_level, actions_at_depth) in grouped_actions.into_iter().enumerate() {
            print_verbose(self.verbose, &format!("Processing depth level {}: {} actions", depth_level, actions_at_depth.len()));
            
            self.execute_actions_parallel(
                actions_at_depth,
                Arc::clone(&stats),
                Arc::clone(&progress_bar)
            ).await?;
        }

        if let Some(pb) = progress_bar.as_ref() {
            pb.finish_with_message("Sync complete");
        }

        // Calculate execution time and extract final stats
        let sync_execution_time = sync_execution_start.elapsed();
        let mut final_stats = stats.lock().unwrap().clone();
        final_stats.sync_execution_time_ms = sync_execution_time.as_millis() as u64;

        if !self.quiet {
            self.print_summary(&final_stats);
        }

        Ok(final_stats)
    }

    async fn execute_actions_parallel(
        &self,
        actions: Vec<SyncAction>,
        stats: Arc<Mutex<SyncStats>>,
        progress_bar: Arc<Option<ProgressBar>>
    ) -> Result<(), CliError> {
        let mut futures = FuturesUnordered::new();
        let mut actions_iter = actions.into_iter();

        // Start initial batch of futures up to max_concurrent
        for _ in 0..self.max_concurrent {
            if let Some(action) = actions_iter.next() {
                let future = self.execute_single_action_with_stats(
                    action,
                    Arc::clone(&stats),
                    Arc::clone(&progress_bar)
                );
                futures.push(future);
            } else {
                break;
            }
        }

        // Process futures as they complete, starting new ones
        while !futures.is_empty() {
            // Wait for one future to complete
            let result = futures.next().await.unwrap();
            
            // Handle any errors
            if let Err(e) = result {
                let mut stats_guard = stats.lock().unwrap();
                stats_guard.errors += 1;
                drop(stats_guard);
                print_error(&format!("Action failed: {}", e));
            }

            // Start a new future if there are more actions
            if let Some(action) = actions_iter.next() {
                let future = self.execute_single_action_with_stats(
                    action,
                    Arc::clone(&stats),
                    Arc::clone(&progress_bar)
                );
                futures.push(future);
            }
        }

        Ok(())
    }

    async fn execute_single_action_with_stats(
        &self,
        action: SyncAction,
        stats: Arc<Mutex<SyncStats>>,
        progress_bar: Arc<Option<ProgressBar>>
    ) -> Result<(), CliError> {
        let result = self.execute_single_action(
            &self.client,
            &self.account,
            &self.base_path,
            action,
            self.dry_run,
            self.quiet,
            self.verbose,
        ).await;

        // Update stats in a thread-safe way
        match result {
            Ok((action_type, bytes)) => {
                let mut stats_guard = stats.lock().unwrap();
                match action_type {
                    ActionType::Upload => {
                        stats_guard.uploaded += 1;
                        stats_guard.bytes_uploaded += bytes;
                    }
                    ActionType::Download => {
                        stats_guard.downloaded += 1;
                        stats_guard.bytes_downloaded += bytes;
                    }
                    ActionType::Delete => {
                        stats_guard.deleted += 1;
                    }
                    ActionType::Skip => {
                        stats_guard.skipped += 1;
                    }
                }
                drop(stats_guard);

                // Update progress bar
                if let Some(pb) = progress_bar.as_ref() {
                    pb.inc(1);
                }

                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    async fn execute_single_action(
        &self,
        client: &MantaClient,
        account: &str,
        base_path: &Path,
        action: SyncAction,
        dry_run: bool,
        quiet: bool,
        verbose: bool,
    ) -> Result<(ActionType, u64), CliError> {
        match action {
            SyncAction::Upload { local_file } => {
                if dry_run {
                    if !quiet {
                        println!("DRY RUN: Would upload {}", local_file.path);
                    }
                    return Ok((ActionType::Upload, local_file.size));
                }

                print_verbose(verbose, &format!("Uploading {}", local_file.path));
                
                let bytes_transferred = Self::upload_file(
                    client, 
                    account, 
                    base_path,
                    &local_file, 
                    quiet, 
                    verbose
                ).await?;
                
                Ok((ActionType::Upload, bytes_transferred))
            }
            
            SyncAction::Download { remote_file } => {
                if dry_run {
                    if !quiet {
                        println!("DRY RUN: Would download {}", remote_file.path);
                    }
                    return Ok((ActionType::Download, remote_file.size));
                }

                print_verbose(verbose, &format!("Downloading {}", remote_file.path));
                
                let bytes_transferred = Self::download_file(
                    client, 
                    account, 
                    base_path,
                    &remote_file, 
                    quiet, 
                    verbose
                ).await?;
                
                Ok((ActionType::Download, bytes_transferred))
            }
            
            SyncAction::Delete { file_path, is_directory } => {
                if dry_run {
                    if !quiet {
                        println!("DRY RUN: Would delete {}", file_path);
                    }
                    return Ok((ActionType::Delete, 0));
                }

                print_verbose(verbose, &format!("Deleting {}", file_path));
                Self::delete_file(client, account, &file_path, is_directory, verbose).await?;
                Ok((ActionType::Delete, 0))
            }
            
            SyncAction::Skip { reason } => {
                print_verbose(verbose, &reason);
                Ok((ActionType::Skip, 0))
            }
        }
    }

    async fn upload_file(
        client: &MantaClient,
        account: &str,
        base_path: &Path,
        file_info: &FileInfo,
        quiet: bool,
        verbose: bool,
    ) -> Result<u64, CliError> {
        // Handle directories differently
        if file_info.is_directory {
            return Self::create_directory(client, account, &file_info.path, quiet, verbose).await;
        }

        // Construct full local path from base_path + relative path
        let local_path = base_path.join(&file_info.path);
        
        if !local_path.exists() {
            return Err(CliError::Path(format!("Local file does not exist: {}", file_info.path)));
        }

        // Convert local path to remote Manta path
        let manta_path = format!("/{}/stor/{}", account, file_info.path);
        
        // Read file content
        let mut file = File::open(&local_path).await.map_err(CliError::Io)?;
        let mut contents = Vec::new();
        file.read_to_end(&mut contents).await.map_err(CliError::Io)?;

        print_verbose(verbose, &format!("Read {} bytes from {}", contents.len(), file_info.path));

        // Determine content type
        let content_type = Self::determine_content_type(&local_path);
        
        // Build the API path for upload
        let normalized_path = PathUtils::normalize_path(&manta_path, account)?;
        let path_parts: Vec<&str> = normalized_path.trim_start_matches('/').split('/').collect();
        
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }
        
        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(verbose, &format!("Uploading to API path: {}", api_path));

        // Progress indicator for large files
        let show_progress = !quiet && contents.len() > 1024 * 1024;

        // Try upload first - create directories only if it fails with 409
        let upload_result = Self::try_upload(client, &api_path, &content_type, &contents).await;
        
        match upload_result {
            Ok(response) => {
                // Upload succeeded
                if show_progress {
                    println!("  Uploaded {}", local_path.file_name().unwrap_or_default().to_string_lossy());
                }
                print_verbose(verbose, &format!("Upload successful: {}", response.status()));
                
                if !quiet {
                    println!("Uploaded {}", file_info.path);
                }
                
                Ok(contents.len() as u64)
            }
            Err(CliError::Path(msg)) if msg.contains("Parent directory does not exist") => {
                // Create parent directories and retry
                print_verbose(verbose, &format!("Parent directory missing, creating: {}", object_path));
                Self::ensure_parent_directory_exists(client, account, &object_path, verbose).await?;
                
                // Retry the upload
                let response = Self::try_upload(client, &api_path, &content_type, &contents).await?;
                
                if show_progress {
                    println!("  Uploaded {}", local_path.file_name().unwrap_or_default().to_string_lossy());
                }
                print_verbose(verbose, &format!("Upload successful after creating directories: {}", response.status()));
                
                if !quiet {
                    println!("Uploaded {}", file_info.path);
                }
                
                Ok(contents.len() as u64)
            }
            Err(e) => Err(e),
        }
    }

    async fn download_file(
        client: &MantaClient,
        account: &str,
        base_path: &Path,
        file_info: &FileInfo,
        quiet: bool,
        verbose: bool,
    ) -> Result<u64, CliError> {
        // Construct full local path from base_path + relative path
        let local_path = base_path.join(&file_info.path);
        
        // Create parent directories if needed
        if let Some(parent) = local_path.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(CliError::Io)?;
        }

        // Build the API path for download
        let manta_path = format!("/{}/stor/{}", account, file_info.path);
        let normalized_path = PathUtils::normalize_path(&manta_path, account)?;
        let path_parts: Vec<&str> = normalized_path.trim_start_matches('/').split('/').collect();
        
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }

        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(verbose, &format!("Downloading from API path: {}", api_path));

        // Make authenticated request to download the object
        let response = client.authenticated_request("GET", &api_path).await?
            .send().await.map_err(|e| {
                let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
                match status_code {
                    404 => CliError::NotFound,
                    403 => CliError::Api("Access forbidden".to_string()),
                    _ => CliError::Api(format!("Download failed: HTTP {}: {}", status_code, e)),
                }
            })?;

        let content_length = response.content_length();

        // Progress indicator for large files
        let show_progress = !quiet && content_length.unwrap_or(0) > 1024 * 1024;

        // Create the output file
        let mut file = File::create(&local_path).await.map_err(CliError::Io)?;
        let mut stream = response.bytes_stream();
        let mut downloaded = 0u64;

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| CliError::Api(format!("Stream error: {}", e)))?;
            file.write_all(&chunk).await.map_err(CliError::Io)?;
            
            downloaded += chunk.len() as u64;
        }

        file.sync_all().await.map_err(CliError::Io)?;

        if show_progress {
            println!("  Downloaded {}", local_path.file_name().unwrap_or_default().to_string_lossy());
        }

        print_verbose(verbose, &format!("Download successful: {} bytes", downloaded));
        
        if !quiet {
            println!("Downloaded {}", file_info.path);
        }

        Ok(downloaded)
    }

    async fn delete_file(
        client: &MantaClient,
        account: &str,
        file_path: &str,
        _is_directory: bool,
        verbose: bool,
    ) -> Result<(), CliError> {
        // Build the API path for deletion
        let manta_path = format!("/{}/stor/{}", account, file_path);
        let normalized_path = PathUtils::normalize_path(&manta_path, account)?;
        let path_parts: Vec<&str> = normalized_path.trim_start_matches('/').split('/').collect();
        
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }

        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(verbose, &format!("Deleting from API path: {}", api_path));

        // Execute the delete
        let response = client.authenticated_request("DELETE", &api_path).await?
            .send().await.map_err(|e| {
                let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
                match status_code {
                    404 => CliError::NotFound,
                    403 => CliError::Api("Access forbidden".to_string()),
                    _ => CliError::Api(format!("Delete failed: HTTP {}: {}", status_code, e)),
                }
            })?;

        print_verbose(verbose, &format!("Delete successful: {}", response.status()));
        
        println!("Deleted {}", file_path);

        Ok(())
    }

    fn determine_content_type(file_path: &Path) -> String {
        // Simple content type detection based on file extension
        if let Some(extension) = file_path.extension().and_then(|s| s.to_str()) {
            match extension.to_lowercase().as_str() {
                "txt" | "md" => "text/plain".to_string(),
                "html" | "htm" => "text/html".to_string(),
                "json" => "application/json".to_string(),
                "js" => "application/javascript".to_string(),
                "css" => "text/css".to_string(),
                "png" => "image/png".to_string(),
                "jpg" | "jpeg" => "image/jpeg".to_string(),
                "gif" => "image/gif".to_string(),
                "pdf" => "application/pdf".to_string(),
                "zip" => "application/zip".to_string(),
                "tar" => "application/x-tar".to_string(),
                "gz" => "application/gzip".to_string(),
                _ => "application/octet-stream".to_string(),
            }
        } else {
            "application/octet-stream".to_string()
        }
    }

    fn print_summary(&self, stats: &SyncStats) {
        println!("\nSync Summary:");
        println!("  Uploaded:   {} files ({})", stats.uploaded, Self::format_bytes(stats.bytes_uploaded));
        println!("  Downloaded: {} files ({})", stats.downloaded, Self::format_bytes(stats.bytes_downloaded));
        println!("  Deleted:    {} files", stats.deleted);
        println!("  Skipped:    {} files", stats.skipped);
        if stats.errors > 0 {
            println!("  Errors:     {} operations", stats.errors);
        }
        println!("  Total:      {} operations", stats.total_operations());
    }

    fn format_bytes(bytes: u64) -> String {
        const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
        let mut size = bytes as f64;
        let mut unit_index = 0;

        while size >= 1024.0 && unit_index < UNITS.len() - 1 {
            size /= 1024.0;
            unit_index += 1;
        }

        if unit_index == 0 {
            format!("{} {}", bytes, UNITS[unit_index])
        } else {
            format!("{:.1} {}", size, UNITS[unit_index])
        }
    }

    async fn create_directory(
        client: &MantaClient,
        account: &str,
        dir_path: &str,
        quiet: bool,
        verbose: bool,
    ) -> Result<u64, CliError> {
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), dir_path);
        
        print_verbose(verbose, &format!("Creating directory: {}", api_path));

        // Check if directory already exists first
        if Self::directory_exists(client, &api_path).await? {
            print_verbose(verbose, &format!("Directory already exists: {}", dir_path));
            if !quiet {
                println!("Directory already exists: {}", dir_path);
            }
            return Ok(0);
        }

        // Create parent directories first if needed
        if let Some(parent_dir) = Self::get_parent_directory(dir_path) {
            if !parent_dir.is_empty() {
                Self::ensure_parent_directory_exists(client, account, dir_path, verbose).await?;
            }
        }

        // Create the directory using authenticated PUT request
        let request = client.authenticated_request("PUT", &api_path).await?
            .header("content-type", "application/json; type=directory")
            .header("content-length", "0");

        let response = request.send().await.map_err(|e| {
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                409 => CliError::Path("Parent directory does not exist".to_string()),
                403 => CliError::Api("Access forbidden - check path and permissions".to_string()),
                _ => CliError::Api(format!("Failed to create directory: HTTP {}: {}", status_code, e)),
            }
        })?;

        if !response.status().is_success() {
            return Err(CliError::Api(format!("Failed to create directory: HTTP {}", response.status())));
        }

        if !quiet {
            println!("Created directory: {}", dir_path);
        }
        
        Ok(0)
    }

    async fn try_upload(
        client: &MantaClient,
        api_path: &str,
        content_type: &str,
        contents: &[u8]
    ) -> Result<reqwest::Response, CliError> {
        let mut request = client.authenticated_request("PUT", api_path).await?;
        request = request.header("content-type", content_type);
        request = request.header("content-length", contents.len().to_string());
        
        let body = reqwest::Body::from(contents.to_vec());
        request = request.body(body);

        let response = request.send().await.map_err(|e| {
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                404 => CliError::NotFound,
                409 => CliError::Path("Parent directory does not exist".to_string()),
                _ => CliError::Api(format!("Upload failed: HTTP {}: {}", status_code, e)),
            }
        })?;

        Ok(response)
    }

    fn group_actions_by_depth(actions: Vec<SyncAction>) -> Vec<Vec<SyncAction>> {
        let mut depth_map: HashMap<usize, Vec<SyncAction>> = HashMap::new();
        let mut max_depth = 0;

        for action in actions {
            let path = match &action {
                SyncAction::Upload { local_file } => &local_file.path,
                SyncAction::Download { remote_file } => &remote_file.path,
                SyncAction::Delete { file_path, .. } => file_path,
                SyncAction::Skip { .. } => {
                    // Skip actions don't need depth ordering, put at depth 0
                    depth_map.entry(0).or_insert_with(Vec::new).push(action);
                    continue;
                }
            };

            // Calculate depth based on path separators
            let depth = if path.is_empty() { 0 } else { path.matches('/').count() };
            
            // For directories, prioritize them at their depth level
            // For files, they go after directories at the same depth
            let effective_depth = match &action {
                SyncAction::Upload { local_file } if local_file.is_directory => depth,
                SyncAction::Download { remote_file } if remote_file.is_directory => depth,
                SyncAction::Delete { is_directory: true, .. } => depth,
                _ => depth + 1000, // Files get processed after directories
            };

            max_depth = max_depth.max(effective_depth);
            depth_map.entry(effective_depth).or_insert_with(Vec::new).push(action);
        }

        // Convert HashMap to ordered Vec by depth
        let mut result = Vec::new();
        for depth in 0..=max_depth {
            if let Some(actions_at_depth) = depth_map.remove(&depth) {
                if !actions_at_depth.is_empty() {
                    result.push(actions_at_depth);
                }
            }
        }

        result
    }

    async fn ensure_parent_directory_exists(
        client: &MantaClient, 
        account: &str, 
        object_path: &str, 
        verbose: bool
    ) -> Result<(), CliError> {
        // Extract parent directory from object path
        if let Some(parent_dir) = Self::get_parent_directory(object_path) {
            if !parent_dir.is_empty() {
                print_verbose(verbose, &format!("Ensuring parent directory exists: {}", parent_dir));
                Self::create_directory_recursive(client, account, &parent_dir, verbose).await?;
            }
        }
        Ok(())
    }

    fn get_parent_directory(object_path: &str) -> Option<String> {
        if let Some(last_slash) = object_path.rfind('/') {
            let parent = &object_path[..last_slash];
            if parent.is_empty() {
                None
            } else {
                Some(parent.to_string())
            }
        } else {
            None
        }
    }

    async fn create_directory_recursive(
        client: &MantaClient,
        account: &str,
        dir_path: &str,
        verbose: bool,
    ) -> Result<(), CliError> {
        // Create parent directories first
        if let Some(parent) = Self::get_parent_directory(dir_path) {
            if !parent.is_empty() {
                Box::pin(Self::create_directory_recursive(client, account, &parent, verbose)).await?;
            }
        }

        // Create this directory
        Self::create_single_directory(client, account, dir_path, verbose).await
    }

    async fn create_single_directory(
        client: &MantaClient,
        account: &str,
        dir_path: &str,
        verbose: bool,
    ) -> Result<(), CliError> {
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), dir_path);
        
        print_verbose(verbose, &format!("Creating directory: {}", api_path));

        // Check if directory already exists first
        if Self::directory_exists(client, &api_path).await? {
            print_verbose(verbose, &format!("Directory already exists: {}", dir_path));
            return Ok(());
        }

        // Create the directory using authenticated PUT request
        let request = client.authenticated_request("PUT", &api_path).await?
            .header("content-type", "application/json; type=directory")
            .header("content-length", "0");

        let response = request.send().await.map_err(|e| {
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                409 => CliError::Path("Parent directory does not exist".to_string()),
                403 => CliError::Api("Access forbidden - check path and permissions".to_string()),
                _ => CliError::Api(format!("Failed to create directory: HTTP {}: {}", status_code, e)),
            }
        })?;

        if !response.status().is_success() {
            return Err(CliError::Api(format!("Failed to create directory: HTTP {}", response.status())));
        }

        print_verbose(verbose, &format!("Created directory: {}", dir_path));
        Ok(())
    }

    async fn directory_exists(client: &MantaClient, api_path: &str) -> Result<bool, CliError> {
        let request = client.authenticated_request("HEAD", api_path).await?;
        
        match request.send().await {
            Ok(response) => {
                if response.status().is_success() {
                    // Check if it's a directory by looking at content-type
                    if let Some(content_type) = response.headers().get("content-type") {
                        if let Ok(ct_str) = content_type.to_str() {
                            return Ok(ct_str.contains("type=directory"));
                        }
                    }
                    // If no content-type header, assume it exists but might be a file
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            Err(_) => Ok(false), // Assume doesn't exist if HEAD request fails
        }
    }
}

#[derive(Debug)]
enum ActionType {
    Upload,
    Download,
    Delete,
    Skip,
}
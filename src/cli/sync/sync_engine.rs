use super::{FileInfo, SyncAction};
use crate::cli::common::{CliError, PathUtils, print_verbose, print_error};
use crate::MantaClient;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use futures::StreamExt;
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
}

impl SyncEngine {
    pub fn new(
        client: Arc<MantaClient>, 
        account: String, 
        base_path: PathBuf,
        dry_run: bool, 
        quiet: bool, 
        verbose: bool, 
        _max_concurrent: usize
    ) -> Self {
        Self {
            client,
            account,
            base_path,
            dry_run,
            quiet,
            verbose,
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

        let mut stats = SyncStats::default();

        // Process actions sequentially for now (can add parallelism later)
        for action in actions {
            let result = self.execute_single_action(
                &self.client,
                &self.account,
                &self.base_path,
                action,
                self.dry_run,
                self.quiet,
                self.verbose,
            ).await;

            match result {
                Ok((action_type, bytes)) => {
                    match action_type {
                        ActionType::Upload => {
                            stats.uploaded += 1;
                            stats.bytes_uploaded += bytes;
                        }
                        ActionType::Download => {
                            stats.downloaded += 1;
                            stats.bytes_downloaded += bytes;
                        }
                        ActionType::Delete => {
                            stats.deleted += 1;
                        }
                        ActionType::Skip => {
                            stats.skipped += 1;
                        }
                    }
                }
                Err(e) => {
                    stats.errors += 1;
                    print_error(&format!("Action failed: {}", e));
                }
            }

            if let Some(pb) = &main_progress {
                pb.inc(1);
            }
        }

        if let Some(pb) = &main_progress {
            pb.finish_with_message("Sync complete");
        }

        // Calculate execution time
        let sync_execution_time = sync_execution_start.elapsed();
        stats.sync_execution_time_ms = sync_execution_time.as_millis() as u64;

        if !self.quiet {
            self.print_summary(&stats);
        }

        Ok(stats)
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

        // Execute the upload
        let mut request = client.authenticated_request("PUT", &api_path).await?;
        request = request.header("content-type", &content_type);
        request = request.header("content-length", contents.len().to_string());
        
        let body = reqwest::Body::from(contents.clone());
        request = request.body(body);

        let response = request.send().await.map_err(|e| {
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                404 => CliError::NotFound,
                409 => CliError::Path("Parent directory does not exist".to_string()),
                _ => CliError::Api(format!("Upload failed: HTTP {}: {}", status_code, e)),
            }
        })?;

        if show_progress {
            println!("  Uploaded {}", local_path.file_name().unwrap_or_default().to_string_lossy());
        }

        print_verbose(verbose, &format!("Upload successful: {}", response.status()));
        
        if !quiet {
            println!("Uploaded {}", file_info.path);
        }

        Ok(contents.len() as u64)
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
}

#[derive(Debug)]
enum ActionType {
    Upload,
    Download,
    Delete,
    Skip,
}
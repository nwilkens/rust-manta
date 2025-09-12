use clap::Parser;
use std::sync::Arc;
use std::path::Path;
use glob::Pattern;

use crate::cli::common::{CommonOptions, CliError, PathUtils, print_verbose};
use crate::cli::sync::{LocalScanner, RemoteScanner, FileComparator, SyncEngine};
use crate::MantaClient;

#[derive(Parser, Debug)]
#[command(name = "msync")]
#[command(about = "Synchronize files between local filesystem and Manta")]
pub struct SyncCommand {
    #[command(flatten)]
    pub common: CommonOptions,

    /// Reverse sync - download from Manta to local (default: upload from local to Manta)
    #[clap(long, short = 'r')]
    pub reverse: bool,

    /// Delete files that exist on the destination but not the source
    #[clap(long, short = 'd')]
    pub delete: bool,

    /// Perform a dry run - show what would be done without actually doing it
    #[clap(long, short = 'n')]
    pub dry_run: bool,

    /// Use MD5 checksums to compare files (slower but more accurate)
    #[clap(long, short = 'm')]
    pub md5: bool,

    /// Maximum number of parallel operations
    #[clap(long, short = 'p', default_value = "10")]
    pub parallel: usize,

    /// Exclude files matching the given pattern (can be specified multiple times)
    #[clap(long, short = 'x', action = clap::ArgAction::Append)]
    pub exclude: Vec<String>,

    /// Just delete files (skip upload/download operations)
    #[clap(long, short = 'j')]
    pub just_delete: bool,

    /// Quiet mode - suppress normal output
    #[clap(long, short = 'q')]
    pub quiet: bool,

    /// Local directory path
    pub local_path: String,

    /// Manta directory path
    pub manta_path: String,
}

impl SyncCommand {
    pub async fn execute(&self) -> Result<(), CliError> {
        let total_start = std::time::Instant::now();
        
        self.common.configure_colors();

        // Validate arguments
        self.validate_args()?;

        let client = Arc::new(self.common.create_client().await?);
        let account = client.user().await;

        if !self.quiet {
            if self.reverse {
                println!("Synchronizing from Manta {} to local {}", self.manta_path, self.local_path);
            } else {
                println!("Synchronizing from local {} to Manta {}", self.local_path, self.manta_path);
            }
            
            if self.dry_run {
                println!("DRY RUN MODE - No actual changes will be made");
            }
        }

        // Scan local and remote files
        let scan_start = std::time::Instant::now();
        let (local_files, remote_files, scan_times) = self.scan_files(&client, &account).await?;
        let _total_scan_time = scan_start.elapsed();
        
        if !self.quiet {
            println!("Found {} local files and {} remote files", 
                local_files.len(), remote_files.len());
        }

        // Compare files and create sync plan
        let sync_plan = self.create_sync_plan(local_files, remote_files)?;
        
        if sync_plan.is_empty() {
            if !self.quiet {
                println!("No synchronization needed - everything is in sync");
            }
            return Ok(());
        }

        if !self.quiet {
            println!("Planning {} sync operations", sync_plan.len());
            if self.common.verbose {
                for action in &sync_plan {
                    println!("  {:?}", action);
                }
            }
        }

        // Execute the sync plan
        let base_path = std::path::PathBuf::from(&self.local_path);
        let sync_engine = SyncEngine::new(
            client,
            account,
            base_path,
            self.dry_run,
            self.quiet,
            self.common.verbose,
            self.parallel,
        );

        let mut stats = sync_engine.execute_actions(sync_plan).await?;
        
        // Add timing information to stats
        let total_time = total_start.elapsed();
        stats.local_scan_time_ms = scan_times.0;
        stats.remote_scan_time_ms = scan_times.1;
        stats.total_sync_time_ms = total_time.as_millis() as u64;

        // Display comprehensive timing results
        if !self.quiet {
            self.print_timing_summary(&stats);
        }
        
        if stats.errors > 0 {
            return Err(CliError::Api(format!(
                "Sync completed with {} errors", stats.errors
            )));
        }

        Ok(())
    }

    fn validate_args(&self) -> Result<(), CliError> {
        // Check local path exists
        if !self.reverse && !Path::new(&self.local_path).exists() {
            return Err(CliError::Path(format!(
                "Local path does not exist: {}", self.local_path
            )));
        }

        // Validate parallel count
        if self.parallel == 0 {
            return Err(CliError::Path("Parallel count must be greater than 0".to_string()));
        }

        // Validate exclude patterns
        for pattern in &self.exclude {
            Pattern::new(pattern).map_err(|e| {
                CliError::Path(format!("Invalid exclude pattern '{}': {}", pattern, e))
            })?;
        }

        Ok(())
    }

    async fn scan_files(
        &self, 
        client: &MantaClient, 
        account: &str
    ) -> Result<(Vec<crate::cli::sync::FileInfo>, Vec<crate::cli::sync::FileInfo>, (u64, u64)), CliError> {
        print_verbose(self.common.verbose, "Starting file scan...");

        // Scan local files
        let local_scan_start = std::time::Instant::now();
        let local_scanner = LocalScanner::new(
            self.exclude.clone(), 
            true, // ignore_links
            self.md5, 
            self.common.verbose
        )?;
        let local_files = if Path::new(&self.local_path).exists() {
            local_scanner.scan(Path::new(&self.local_path)).await
                .map_err(|e| CliError::Path(format!("Failed to scan local files: {}", e)))?
        } else {
            Vec::new()
        };
        let local_scan_time_ms = local_scan_start.elapsed().as_millis() as u64;

        print_verbose(self.common.verbose, &format!("Found {} local files in {}ms", local_files.len(), local_scan_time_ms));

        // Scan remote files
        let remote_scan_start = std::time::Instant::now();
        let remote_scanner = RemoteScanner::new(self.md5, self.common.verbose);
        let normalized_manta_path = PathUtils::normalize_path(&self.manta_path, account)?;
        let remote_files = remote_scanner.scan(&client, &normalized_manta_path).await
            .map_err(|e| CliError::Api(format!("Failed to scan remote files: {}", e)))?;
        let remote_scan_time_ms = remote_scan_start.elapsed().as_millis() as u64;

        print_verbose(self.common.verbose, &format!("Found {} remote files in {}ms", remote_files.len(), remote_scan_time_ms));

        Ok((local_files, remote_files, (local_scan_time_ms, remote_scan_time_ms)))
    }

    fn create_sync_plan(
        &self,
        local_files: Vec<crate::cli::sync::FileInfo>,
        remote_files: Vec<crate::cli::sync::FileInfo>,
    ) -> Result<Vec<crate::cli::sync::SyncAction>, CliError> {
        print_verbose(self.common.verbose, "Creating sync plan...");

        let comparator = FileComparator::new(self.md5);
        
        let mut actions = comparator.compare_and_plan(
            local_files,
            remote_files,
            self.reverse,
            self.delete,
        );

        // Filter out non-delete actions if just_delete is specified
        if self.just_delete {
            actions.retain(|action| {
                matches!(action, crate::cli::sync::SyncAction::Delete { .. })
            });
        }

        print_verbose(self.common.verbose, &format!("Created {} sync actions", actions.len()));

        Ok(actions)
    }

    fn print_timing_summary(&self, stats: &crate::cli::sync::sync_engine::SyncStats) {
        println!("\nTiming Summary:");
        println!("  Local scan time:    {}", Self::format_duration(stats.local_scan_time_ms));
        println!("  Remote scan time:   {}", Self::format_duration(stats.remote_scan_time_ms));
        println!("  Sync execution:     {}", Self::format_duration(stats.sync_execution_time_ms));
        println!("  Total sync time:    {}", Self::format_duration(stats.total_sync_time_ms));
        
        if stats.sync_execution_time_ms > 0 {
            let transfer_rate = stats.transfer_rate_bytes_per_sec();
            let files_per_sec = stats.files_per_sec();
            
            println!("\nPerformance:");
            println!("  Transfer rate:      {}/s", Self::format_bytes(transfer_rate as u64));
            println!("  Files per second:   {:.1}", files_per_sec);
            println!("  Total transferred:  {}", Self::format_bytes(stats.total_bytes_transferred()));
        }
    }

    fn format_duration(ms: u64) -> String {
        if ms < 1000 {
            format!("{}ms", ms)
        } else if ms < 60_000 {
            format!("{:.1}s", ms as f64 / 1000.0)
        } else {
            let minutes = ms / 60_000;
            let seconds = (ms % 60_000) as f64 / 1000.0;
            format!("{}m{:.1}s", minutes, seconds)
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::common::CommonOptions;

    #[test]
    fn test_sync_command_parsing() {
        let cmd = SyncCommand::try_parse_from(vec![
            "msync", "/local/path", "/manta/path"
        ]).unwrap();
        
        assert_eq!(cmd.local_path, "/local/path");
        assert_eq!(cmd.manta_path, "/manta/path");
        assert!(!cmd.reverse);
        assert!(!cmd.delete);
        assert!(!cmd.dry_run);
        assert!(!cmd.md5);
        assert_eq!(cmd.parallel, 10);
        assert!(cmd.exclude.is_empty());
        assert!(!cmd.just_delete);
        assert!(!cmd.quiet);
    }

    #[test]
    fn test_sync_command_all_flags() {
        let cmd = SyncCommand::try_parse_from(vec![
            "msync", 
            "-r", "-d", "-n", "-m", "-p", "5", 
            "-x", "*.tmp", "-x", "*.log",
            "-j", "-q",
            "/local/path", "/manta/path"
        ]).unwrap();
        
        assert!(cmd.reverse);
        assert!(cmd.delete);
        assert!(cmd.dry_run);
        assert!(cmd.md5);
        assert_eq!(cmd.parallel, 5);
        assert_eq!(cmd.exclude, vec!["*.tmp", "*.log"]);
        assert!(cmd.just_delete);
        assert!(cmd.quiet);
    }

    #[test]
    fn test_validate_args_invalid_parallel() {
        let cmd = SyncCommand {
            common: CommonOptions {
                account: None,
                url: None,
                key_id: None,
                insecure: false,
                verbose: false,
                no_color: false,
            },
            reverse: false,
            delete: false,
            dry_run: false,
            md5: false,
            parallel: 0, // Invalid
            exclude: vec![],
            just_delete: false,
            quiet: false,
            local_path: "/tmp".to_string(),
            manta_path: "/test/stor".to_string(),
        };

        assert!(cmd.validate_args().is_err());
    }

    #[test]
    fn test_validate_args_invalid_exclude_pattern() {
        let cmd = SyncCommand {
            common: CommonOptions {
                account: None,
                url: None,
                key_id: None,
                insecure: false,
                verbose: false,
                no_color: false,
            },
            reverse: false,
            delete: false,
            dry_run: false,
            md5: false,
            parallel: 10,
            exclude: vec!["[".to_string()], // Invalid glob pattern
            just_delete: false,
            quiet: false,
            local_path: "/tmp".to_string(),
            manta_path: "/test/stor".to_string(),
        };

        assert!(cmd.validate_args().is_err());
    }
}
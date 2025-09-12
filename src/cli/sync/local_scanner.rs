use std::path::Path;
use std::fs;
use walkdir::{WalkDir, DirEntry};
use glob::Pattern;
use crate::cli::common::{CliError, print_verbose};
use super::FileInfo;

pub struct LocalScanner {
    exclude_patterns: Vec<Pattern>,
    ignore_links: bool,
    calculate_md5: bool,
    verbose: bool,
}

impl LocalScanner {
    pub fn new(exclude_patterns: Vec<String>, ignore_links: bool, calculate_md5: bool, verbose: bool) -> Result<Self, CliError> {
        let patterns = exclude_patterns
            .into_iter()
            .map(|p| Pattern::new(&p).map_err(|e| CliError::Path(format!("Invalid pattern '{}': {}", p, e))))
            .collect::<Result<Vec<_>, _>>()?;
        
        Ok(Self {
            exclude_patterns: patterns,
            ignore_links,
            calculate_md5,
            verbose,
        })
    }

    pub async fn scan(&self, base_path: &Path) -> Result<Vec<FileInfo>, CliError> {
        if !base_path.exists() {
            return Err(CliError::Path(format!("Path does not exist: {}", base_path.display())));
        }

        let mut files = Vec::new();
        let walker = WalkDir::new(base_path)
            .follow_links(!self.ignore_links)
            .into_iter()
            .filter_entry(|e| self.should_include(e));

        for entry in walker {
            let entry = entry.map_err(|e| CliError::Io(std::io::Error::new(std::io::ErrorKind::Other, e)))?;
            let path = entry.path();
            
            // Skip the base directory itself
            if path == base_path {
                continue;
            }

            let metadata = fs::metadata(path).map_err(CliError::Io)?;
            
            // Skip symlinks if ignoring them
            if self.ignore_links && metadata.file_type().is_symlink() {
                continue;
            }

            let relative_path = path.strip_prefix(base_path)
                .map_err(|e| CliError::Path(format!("Failed to get relative path: {}", e)))?
                .to_string_lossy()
                .to_string();

            if metadata.is_dir() {
                files.push(FileInfo {
                    path: relative_path,
                    size: 0,
                    modified: metadata.modified().ok().map(|t| t.into()),
                    md5: None,
                    is_directory: true,
                });
            } else if metadata.is_file() {
                let mut file_info = FileInfo {
                    path: relative_path.clone(),
                    size: metadata.len(),
                    modified: metadata.modified().ok().map(|t| t.into()),
                    md5: None,
                    is_directory: false,
                };

                if self.calculate_md5 {
                    print_verbose(self.verbose, &format!("Calculating MD5 for {}", relative_path));
                    file_info.md5 = Some(self.calculate_file_md5(path)?);
                }

                files.push(file_info);
            }
        }

        Ok(files)
    }

    fn should_include(&self, entry: &DirEntry) -> bool {
        let path = entry.path();
        let path_str = path.to_string_lossy();
        
        for pattern in &self.exclude_patterns {
            if pattern.matches(&path_str) {
                print_verbose(self.verbose, &format!("Excluding: {}", path_str));
                return false;
            }
        }
        
        true
    }

    fn calculate_file_md5(&self, path: &Path) -> Result<String, CliError> {
        use md5::{Md5, Digest};
        use base64::Engine as _;
        
        let contents = fs::read(path).map_err(CliError::Io)?;
        let mut hasher = Md5::new();
        hasher.update(&contents);
        let result = hasher.finalize();
        Ok(base64::engine::general_purpose::STANDARD.encode(result))
    }
}
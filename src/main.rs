use anyhow::{Context, Result};
use clap::Parser;
use std::collections::HashSet;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use walkdir::{DirEntry, WalkDir};

/// A high-performance CLI tool to recursively read and concatenate files,
/// with advanced filtering options.
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Cli {
    /// The root directory to start searching for files.
    #[arg(value_name = "DIRECTORY")]
    path: PathBuf,

    /// Optional filter patterns, separated by '|'. A file is included if its
    /// relative path contains any of the patterns (case-insensitive).
    /// Example: -f "service/handler.rs|cargo.toml"
    #[arg(short = 'f', long = "filter", value_name = "PATTERNS")]
    filter: Option<String>,

    /// Only include files with these extensions (comma-separated, case-insensitive).
    /// Example: --include-ext rs,toml
    #[arg(long, value_name = "EXTS", value_delimiter = ',', conflicts_with = "exclude_ext")]
    include_ext: Option<Vec<String>>,

    /// Exclude files with these extensions (comma-separated, case-insensitive).
    /// Example: --exclude-ext ico,png,svg
    #[arg(long, value_name = "EXTS", value_delimiter = ',', conflicts_with = "include_ext")]
    exclude_ext: Option<Vec<String>>,

    /// Exclude directories with these specific names (comma-separated).
    /// Example: --exclude-dir node_modules,target,dist
    #[arg(long, value_name = "DIRS", value_delimiter = ',')]
    exclude_dir: Option<Vec<String>>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());

    // --- Filter Pre-processing for Performance ---

    let filter_patterns = cli.filter.as_deref().map(|s| {
        s.split('|')
         .filter(|p| !p.is_empty())
         .map(|p| p.to_lowercase())
         .collect::<Vec<String>>()
    });

    let include_ext_set: Option<HashSet<String>> = cli.include_ext.map(|exts| {
        exts.into_iter().map(|s| s.to_lowercase()).collect()
    });
    let exclude_ext_set: Option<HashSet<String>> = cli.exclude_ext.map(|exts| {
        exts.into_iter().map(|s| s.to_lowercase()).collect()
    });
    
    // Convert the list of directories to exclude into a HashSet for fast lookups.
    let exclude_dir_set: Option<HashSet<String>> = cli.exclude_dir.map(|dirs| {
        dirs.into_iter().collect()
    });

    if !cli.path.is_dir() {
        anyhow::bail!("The provided path '{}' is not a directory.", cli.path.display());
    }

    // The `is_excluded` check is now inside a closure that captures the `exclude_dir_set`.
    // This is the idiomatic way to pass context into the filter.
    let walker = WalkDir::new(&cli.path)
        .into_iter()
        .filter_entry(|e| !is_excluded(e, &exclude_dir_set))
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_file());

    for entry in walker {
        let file_path = entry.path();

        // --- Apply All Filters Before Reading File Content ---
        if let Some(include_set) = &include_ext_set {
            let pass = file_path.extension()
                .and_then(|s| s.to_str())
                .map(|ext| include_set.contains(&ext.to_lowercase()))
                .unwrap_or(false);
            if !pass { continue; }
        } else if let Some(exclude_set) = &exclude_ext_set {
            let pass = file_path.extension()
                .and_then(|s| s.to_str())
                .map(|ext| !exclude_set.contains(&ext.to_lowercase()))
                .unwrap_or(true);
            if !pass { continue; }
        }

        let relative_path = file_path.strip_prefix(&cli.path).with_context(|| {
            format!(
                "Failed to create relative path for '{}' from base '{}'",
                file_path.display(),
                cli.path.display()
            )
        })?;

        if let Some(patterns) = &filter_patterns {
            let path_str_lower = relative_path.to_string_lossy().to_lowercase();
            if !patterns.iter().any(|p| path_str_lower.contains(p)) {
                continue;
            }
        }

        // --- Process and Print File ---
        writeln!(&mut writer, "// {}", relative_path.display())?;
        let content = fs::read_to_string(file_path)
            .with_context(|| format!("Failed to read content from file: {}", file_path.display()))?;
        writeln!(&mut writer, "{}\n", content)?;
    }

    writer.flush().context("Failed to flush stdout buffer")?;
    Ok(())
}


/// Checks if a directory entry should be excluded from traversal.
/// This function is the heart of the efficient pruning mechanism.
fn is_excluded(entry: &DirEntry, exclude_dir_set: &Option<HashSet<String>>) -> bool {
    // Check 1: Is the entry's name in the user-defined exclusion set?
    // This is very fast thanks to the HashSet.
    if let Some(dir_set) = exclude_dir_set {
        if let Some(file_name_str) = entry.file_name().to_str() {
            if dir_set.contains(file_name_str) {
                return true;
            }
        }
    }

    // Check 2: Does any component of the path start with `.` or `_`?
    // This handles .git, _backup, path/to/.tmp/, etc.
    entry
        .path()
        .components()
        .any(|component| {
            if let Component::Normal(os_str) = component {
                os_str.to_str()
                      .map(|s| s.starts_with('.') || s.starts_with('_'))
                      .unwrap_or(false)
            } else {
                false
            }
        })
}
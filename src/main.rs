use anyhow::{anyhow, Context, Result};
use clap::Parser;
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use tiktoken_rs::{cl100k_base, p50k_base, o200k_base, CoreBPE};

// Conservative estimate for XML wrapper overhead per file
const XML_OVERHEAD: usize = 15;

/// A high-performance CLI tool to recursively read and concatenate files
/// for LLM context injection.
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Cli {
    /// The root directory to start searching for files.
    #[arg(value_name = "DIRECTORY")]
    path: PathBuf,

    /// Optional output file. If provided, content is written here.
    /// If omitted, content is written to stdout.
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,

    /// Optional glob patterns. Supports comma separation and brace expansion.
    /// Examples: 'src/**/*.rs', '*.rs,*.toml', 'src/{a,b}/*.rs'
    #[arg(short = 'g', long = "glob", value_name = "PATTERNS")]
    glob: Option<Vec<String>>,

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

    /// Only show directories/files in the tree with token count >= N
    #[arg(long, default_value_t = 0)]
    tree_threshold: usize,

    /// Show the top N largest files by token count in the summary
    #[arg(long, default_value_t = 5)]
    top: usize,

    /// Skip the token statistics summary entirely
    #[arg(long)]
    no_summary: bool,

    /// Tokenizer encoding to use (cl100k_base, p50k_base, o200k_base)
    #[arg(long, default_value = "cl100k_base")]
    encoding: String,
}

#[derive(Debug)]
struct TreeNode {
    name: String,
    token_count: usize,
    file_count: usize, // Total number of files in this subtree
    children: Vec<TreeNode>,
}

struct FilterConfig {
    root_path: PathBuf,
    glob_set: Option<GlobSet>,
    patterns: Option<Vec<String>>,
    include_exts: Option<HashSet<String>>,
    exclude_exts: Option<HashSet<String>>,
}

impl FilterConfig {
    fn should_include(&self, file_path: &Path) -> bool {
        // 0. Glob Check (if globs provided, only include matching files)
        if let Some(glob_set) = &self.glob_set {
            let relative_path = file_path.strip_prefix(&self.root_path).unwrap_or(file_path);
            if !glob_set.is_match(relative_path) {
                return false;
            }
        }

        // 1. Extension Check
        if let Some(include_set) = &self.include_exts {
            let pass = file_path.extension()
                .and_then(|s| s.to_str())
                .map(|ext| include_set.contains(&ext.to_lowercase()))
                .unwrap_or(false);
            if !pass { return false; }
        } else if let Some(exclude_set) = &self.exclude_exts {
            let pass = file_path.extension()
                .and_then(|s| s.to_str())
                .map(|ext| !exclude_set.contains(&ext.to_lowercase()))
                .unwrap_or(true);
            if !pass { return false; }
        }

        // 2. Pattern Check (Relative Path)
        if let Some(patterns) = &self.patterns {
            // We must calculate relative path safely
            if let Ok(relative_path) = file_path.strip_prefix(&self.root_path) {
                let path_str_lower = relative_path.to_string_lossy().to_lowercase();
                if !patterns.iter().any(|p| path_str_lower.contains(p)) {
                    return false;
                }
            } else {
                // Should not happen if walking inside root, but safe fallback
                return false;
            }
        }

        true
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // --- Configure Output Stream ---
    // We use a Box<dyn Write> to switch between File and Stdout polymorphically.
    let output_sink: Box<dyn Write> = match &cli.output {
        Some(path) => {
            let f = File::create(path).with_context(|| format!("Failed to create output file: {}", path.display()))?;
            Box::new(f)
        },
        None => Box::new(io::stdout()),
    };

    let mut writer = BufWriter::new(output_sink);

    // --- Filter Configuration ---
    let glob_set: Option<GlobSet> = if let Some(patterns) = &cli.glob {
        let mut builder = GlobSetBuilder::new();
        for pattern in patterns {
            // Apply smart splitting to handle brace expansion and comma separation
            for split_pattern in split_smart_glob(pattern) {
                let glob = Glob::new(&split_pattern)
                    .with_context(|| format!("Invalid glob pattern: {}", split_pattern))?;
                builder.add(glob);
            }
        }
        Some(builder.build()
            .with_context(|| "Failed to build glob set")?)
    } else {
        None
    };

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
    let exclude_dir_set: Option<HashSet<String>> = cli.exclude_dir.map(|dirs| {
        dirs.into_iter().collect()
    });

    let filter_config = FilterConfig {
        root_path: cli.path.clone(),
        glob_set,
        patterns: filter_patterns,
        include_exts: include_ext_set,
        exclude_exts: exclude_ext_set,
    };

    if !cli.path.is_dir() {
        anyhow::bail!("The provided path '{}' is not a directory.", cli.path.display());
    }

    // --- Initialize Tokenizer ---
    let bpe: CoreBPE = match cli.encoding.as_str() {
        "cl100k_base" => cl100k_base().context("Failed to initialize cl100k_base tokenizer")?,
        "p50k_base" => p50k_base().context("Failed to initialize p50k_base tokenizer")?,
        "o200k_base" => o200k_base().context("Failed to initialize o200k_base tokenizer")?,
        _ => anyhow::bail!("Unsupported encoding: {}. Supported: cl100k_base, p50k_base, o200k_base", cli.encoding),
    };

    // --- 1. Token Tree Calculation ---
    // We use `eprintln!` here to send stats to Stderr (Console)
    // regardless of where the file content goes.
    eprintln!("Analyzing project at: {}", cli.path.display());

    let tree = build_token_tree(&cli.path, &exclude_dir_set, &filter_config, &bpe)?;

    // Extract file token data from the tree (no redundant I/O)
    let file_tokens = flatten_tree(&tree, &cli.path);

    if !cli.no_summary {
        let tree_str = format_tree(&tree, "", cli.tree_threshold);

        // Calculate directory structure tokens for accurate accounting
        let clean_tree = format_tree_clean(&tree, "");
        let structure_tokens = tokenize_text(&clean_tree, &bpe);
        let source_tokens = tree.token_count;
        let xml_overhead = tree.file_count * XML_OVERHEAD;
        let total_raw_tokens = source_tokens + structure_tokens;
        let total_context = total_raw_tokens + xml_overhead;
        let total_est = (total_context as f64 * 1.25) as usize;

        let summary_content = format!(
            "\n--- Token Statistics ---\n{}\n\nSource Code Tokens: {}\nDirectory Tree Tokens: {}\nXML/Overhead Tokens: {}\n-----------------------------\nTotal Context Size: {}\nEstimated Cost (1.25x): {}\n",
            tree_str, source_tokens, structure_tokens, xml_overhead, total_context, total_est
        );

        eprintln!("{}", summary_content);

        // Write clean summary to file using block headers
        writeln!(&mut writer, "================================================================\nFile Summary\n================================================================\nTotal Files: {}\nSource Code Tokens: {}\nDirectory Tree Tokens: {}\nXML/Overhead Tokens: {}\n-----------------------------\nTotal Context Size: {}\nEst. Context Window: {}\n", tree.file_count, source_tokens, structure_tokens, xml_overhead, total_context, total_est)?;

        if !clean_tree.is_empty() {
            writeln!(&mut writer, "================================================================\nDirectory Structure\n================================================================\n{}", clean_tree)?;
        }

        writeln!(&mut writer, "================================================================\nFiles\n================================================================\n")?;
    }

    // --- 2. Content Aggregation ---
    // Use ignore::WalkBuilder for Git ignore support and deterministic ordering
    let mut entries = Vec::new();
    let walker = WalkBuilder::new(&cli.path)
        .standard_filters(true) // Respect .gitignore
        .build()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().map_or(false, |ft| ft.is_file()))
        .filter(|entry| !is_excluded(entry, &exclude_dir_set)); // Manual exclusions

    for entry in walker {
        let file_path = entry.path();
        if filter_config.should_include(file_path) {
            entries.push(entry);
        }
    }

    // Sort entries by path for deterministic output
    entries.sort_by_key(|e| e.path().to_path_buf());

    for entry in entries {
        let file_path = entry.path();

        let relative_path = file_path.strip_prefix(&cli.path)
            .context("Failed to strip prefix")?;

        // Format: XML Tags for LLM Clarity
        writeln!(&mut writer, "<file path=\"{}\">", relative_path.display())?;

        let content = fs::read_to_string(file_path)
            .with_context(|| format!("Failed to read content from file: {}", file_path.display()))?;

        writeln!(&mut writer, "{}", content)?;
        writeln!(&mut writer, "</file>\n")?;
    }

    writer.flush().context("Failed to flush output buffer")?;

    if let Some(out_path) = cli.output {
        eprintln!("Successfully wrote context to: {}", out_path.display());
    }

    Ok(())
}

fn tokenize_text(text: &str, bpe: &CoreBPE) -> usize {
    bpe.encode_with_special_tokens(text).len()
}

/// Recursively flatten the tree to extract file token data for top-N reporting
fn flatten_tree(node: &TreeNode, root_path: &Path) -> Vec<(PathBuf, usize)> {
    let mut files = Vec::new();

    // Add files from this node
    for child in &node.children {
        if child.children.is_empty() && child.token_count > 0 {
            // This is a file node
            let mut path = root_path.to_path_buf();
            // Reconstruct the path by walking up and collecting names
            let mut current = child;
            let mut path_components = Vec::new();
            while current.name != "." {
                path_components.push(&current.name);
                // This is a simplified approach - in practice, we'd need to track full paths
                // For now, we'll use the name directly
                break; // Just get the immediate file name for now
            }
            path.push(&child.name);
            files.push((path, child.token_count));
        } else {
            // This is a directory, recurse
            files.extend(flatten_tree(child, root_path));
        }
    }

    files
}

fn build_token_tree(
    root_path: &Path,
    exclude_dirs: &Option<HashSet<String>>,
    filter_config: &FilterConfig,
    bpe: &CoreBPE
) -> Result<TreeNode> {
    let mut children = Vec::new();
    let mut total_tokens = 0;
    let mut total_files = 0;

    // Collect immediate children
    let mut child_entries = Vec::new();
    let walker = WalkBuilder::new(root_path)
        .standard_filters(true)
        .max_depth(Some(1))
        .build()
        .filter_map(|entry| entry.ok());

    for entry in walker {
        if entry.depth() == 1 { // Only immediate children
            child_entries.push(entry);
        }
    }

    child_entries.sort_by_key(|e| e.path().to_path_buf());

    for entry in child_entries {
        if entry.file_type().map_or(false, |ft| ft.is_dir()) {
            // Check manual exclusion before recursing
            if is_excluded(&entry, exclude_dirs) {
                continue;
            }
            // Recurse
            let subtree = build_token_tree(entry.path(), exclude_dirs, filter_config, bpe)?;
            if subtree.token_count > 0 {
                total_tokens += subtree.token_count;
                total_files += subtree.file_count;
                children.push(subtree);
            }
        } else if entry.file_type().map_or(false, |ft| ft.is_file()) {
            if filter_config.should_include(entry.path()) {
                if let Ok(content) = fs::read_to_string(entry.path()) {
                    let tokens = tokenize_text(&content, bpe);
                    total_tokens += tokens;
                    total_files += 1;
                    children.push(TreeNode {
                        name: entry.file_name().to_string_lossy().to_string(),
                        token_count: tokens,
                        file_count: 1,
                        children: Vec::new(),
                    });
                }
            }
        }
    }

    // Sort children by name
    children.sort_by(|a, b| a.name.cmp(&b.name));

    let name = root_path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| ".".to_string());

    Ok(TreeNode {
        name,
        token_count: total_tokens,
        file_count: total_files,
        children,
    })
}

/// Checks if a directory entry should be excluded from traversal.
/// This function handles manual exclusions beyond .gitignore.
fn is_excluded(entry: &ignore::DirEntry, exclude_dir_set: &Option<HashSet<String>>) -> bool {
    // Check user-defined exclusion set
    if let Some(dir_set) = exclude_dir_set {
        if let Some(file_name_str) = entry.file_name().to_str() {
            if dir_set.contains(file_name_str) {
                return true;
            }
        }
    }

    // Additional checks for dot files/dirs, but ignore handles most
    false
}

fn format_tree(node: &TreeNode, prefix: &str, threshold: usize) -> String {
    if node.token_count < threshold {
        return String::new();
    }
    let est = (node.token_count as f64 * 1.25) as usize;
    let mut result = format!("{}{} ({} | ~{})", prefix, node.name, node.token_count, est);
    let mut visible_children = node.children.iter().filter(|c| c.token_count >= threshold).collect::<Vec<_>>();
    visible_children.sort_by(|a, b| a.name.cmp(&b.name));
    for (i, child) in visible_children.iter().enumerate() {
        let is_last = i == visible_children.len() - 1;
        let child_prefix = if is_last {
            format!("{}└── ", prefix)
        } else {
            format!("{}├── ", prefix)
        };
        let next_prefix = if is_last {
            format!("{}    ", prefix)
        } else {
            format!("{}│   ", prefix)
        };
        result.push('\n');
        result.push_str(&format_tree(child, &next_prefix, threshold));
    }
    result
}

fn format_tree_clean(node: &TreeNode, prefix: &str) -> String {
    if node.file_count == 0 {
        return String::new();
    }
    let mut result = format!("{}{}", prefix, node.name);
    let mut visible_children = node.children.iter().filter(|c| c.file_count > 0).collect::<Vec<_>>();
    visible_children.sort_by(|a, b| a.name.cmp(&b.name));
    for (i, child) in visible_children.iter().enumerate() {
        let is_last = i == visible_children.len() - 1;
        let child_prefix = if is_last {
            format!("{}└── ", prefix)
        } else {
            format!("{}├── ", prefix)
        };
        let next_prefix = if is_last {
            format!("{}    ", prefix)
        } else {
            format!("{}│   ", prefix)
        };
        result.push('\n');
        result.push_str(&format_tree_clean(child, &next_prefix));
    }
    result
}

/// Smart glob splitter that handles brace expansion and comma separation.
/// Splits on commas only when outside of braces.
fn split_smart_glob(input: &str) -> Vec<String> {
    let mut patterns = Vec::new();
    let mut current = String::new();
    let mut brace_depth = 0;

    for c in input.chars() {
        match c {
            '{' => {
                brace_depth += 1;
                current.push(c);
            }
            '}' => {
                if brace_depth > 0 {
                    brace_depth -= 1;
                }
                current.push(c);
            }
            ',' => {
                if brace_depth == 0 {
                    if !current.trim().is_empty() {
                        patterns.push(current.trim().to_string());
                    }
                    current.clear();
                } else {
                    current.push(c);
                }
            }
            _ => current.push(c),
        }
    }

    if !current.trim().is_empty() {
        patterns.push(current.trim().to_string());
    }

    patterns
}

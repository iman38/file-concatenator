# LLM Context Concatenator

A high-performance CLI tool to recursively read and concatenate files for LLM context injection. It analyzes token counts and outputs content in an XML-tagged format optimized for large language models.

## Features

- **Token Counting**: Uses tiktoken (OpenAI's tokenizer) for accurate token estimation
- **Flexible Filtering**: Include/exclude files by extension, directory, or pattern matching
- **Stream Separation**: Token statistics go to stderr (console), content to stdout or file
- **XML Output Format**: Wraps each file in `<file path="...">...</file>` tags for unambiguous LLM parsing
- **Safety First**: Zero `unwrap()` usage with proper error handling

## Installation

Clone the repository and install with Cargo:

```bash
git clone https://github.com/iman38/file-concatenator.git
cd file-concatenator
cargo install --path .
```

## Usage

```bash
file-concatenator [OPTIONS] <DIRECTORY>
```

### Options

- `-o, --output <FILE>`: Write content to a file instead of stdout
- `-g, --glob <PATTERNS>`: Include only files matching these glob patterns (comma-separated). Examples: `src/**/*.rs`, `**/test/**`, `*.md`
- `-f, --filter <PATTERNS>`: Include files containing any of these patterns (substring match, case-insensitive, separated by '|')
- `--include-ext <EXTS>`: Only include files with these extensions (comma-separated, case-insensitive)
- `--exclude-ext <EXTS>`: Exclude files with these extensions (comma-separated, case-insensitive)
- `--exclude-dir <DIRS>`: Exclude directories with these names (comma-separated)
- `-h, --help`: Print help
- `-V, --version`: Print version

### Examples

#### Basic Usage (Output to stdout)
```bash
file-concatenator ~/my-project --exclude-dir node_modules,target
```

#### Write to File
```bash
file-concatenator ~/my-project -o context.txt --include-ext rs,toml,json
```

#### Filter by Pattern
```bash
file-concatenator ~/my-project -f "handler|config" --exclude-dir .git
```

#### Glob Patterns (Advanced Matching)

Glob patterns provide powerful file selection with wildcards:

```bash
# Include all Rust source files in src/ and subdirectories
file-concatenator ~/my-project -g "src/**/*.rs" -o rust-context.txt

# Include all test files across the project
file-concatenator ~/my-project -g "**/test/**/*.rs" -o test-context.txt

# Include only Markdown files in docs/
file-concatenator ~/my-project -g "docs/**/*.md" -o docs-context.txt

# Multiple globs (comma-separated)
file-concatenator ~/my-project -g "src/**/*.rs,src/**/*.toml" -o source-context.txt

# Include all Python files but exclude tests
file-concatenator ~/my-project -g "**/*.py" --exclude-dir "**/test**" -o python-context.txt

# Specific file types in specific directories
file-concatenator ~/my-project -g "lib/**/*.js,bin/**/*.js" -o js-context.txt
```

**Glob Pattern Syntax:**
- `*`: Matches any sequence of characters (except path separators)
- `**`: Matches any sequence of characters (including path separators)
- `?`: Matches any single character
- `[abc]`: Matches any character in the set
- `{a,b,c}`: Matches any of the comma-separated alternatives

**Common Glob Examples:**
- `*.rs`: All Rust files in the root directory
- `src/**/*.rs`: All Rust files in src/ and subdirectories
- `**/test/**`: Any path containing a test directory
- `lib/**/!(*.test).js`: JS files in lib/ excluding test files
- `docs/**/*.{md,txt}`: Markdown and text files in docs/

#### Project-Specific Aliases

Add these to your shell profile (`.bashrc`, `.zshrc`, etc.) for quick usage:

```bash
# Rust Projects
alias context-rust="file-concatenator --exclude-dir target,logs,migrations --include-ext rs,toml,sql -o context.txt"

# Next.js Projects
alias context-next="file-concatenator --exclude-dir node_modules,.next,public --include-ext ts,tsx,json,css -o context.txt"

# Python Projects
alias context-python="file-concatenator --exclude-dir __pycache__,venv,.venv --include-ext py,txt,md -o context.txt"
```

Usage:
```bash
cd ~/my-rust-project
context-rust
```

## Output Format

The tool separates concerns:

1. **Token Statistics** (stderr): Displays a tree view of directories and files with token counts
2. **Content** (stdout or file): XML-tagged file contents

### Example Output

Console (stderr):
```
Analyzing project at: /home/user/project

--- Token Statistics ---
. (2489)
├── Cargo.toml (122)
└── src (2367)
    └── main.rs (2367)

Total Tokens: 2489

Successfully wrote context to: context.txt
```

Content (stdout/file):
```xml
<file path="Cargo.toml">
[package]
name = "my-project"
version = "0.1.0"
edition = "2024"

[dependencies]
serde = "1.0"
</file>

<file path="src/main.rs">
fn main() {
    println!("Hello, world!");
}
</file>
```

### Why XML Tags?

XML tags provide clear boundaries that LLMs can reliably parse, avoiding confusion with code comments or similar syntax. This format is recommended by Anthropic and OpenAI for structured document injection.

## Contributing

1. Ensure all changes maintain zero `unwrap()` usage
2. Update tests for new functionality
3. Follow Rust best practices

## License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.

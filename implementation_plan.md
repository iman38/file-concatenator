# Implementation Plan

Add a token count tree at the top of the concatenated file output, displaying the file structure with LLM token counts per directory.

The tool currently concatenates filtered files from a directory and outputs to stdout with relative path headers. We need to prepend a tree visualization showing directories and subdirectories with their total token counts, where tokens are counted using an LLM-compatible tokenizer (similar to GPT models).

[Types]
Define a TokenCounter struct to handle tokenization and counting. Include a TreeNode struct for building the directory tree with token sums. TreeNode will have name, token_count, and children vector.

[Files]
- Modify src/main.rs: Add token counting logic in main function before file processing, generate the tree string, and print it first.
- No new files needed.
- Configuration: Add a new dependency for tokenization, such as tiktoken-rs for accurate LLM token counting.

[Functions]
- New function: fn tokenize_text(text: &str) -> usize: Use tiktoken to count tokens in a given string.
- New function: fn build_token_tree(root_path: &Path, exclude_dirs: &Option<HashSet<String>>) -> TreeNode: Recursively build the tree, counting tokens for files and summing for directories.
- New function: fn format_tree(node: &TreeNode, prefix: &str) -> String: Format the tree into the visual string representation.
- Modified function: fn main() -> Result<()>: Call build_token_tree and format_tree before the file concatenation loop, write the tree to writer first.

[Classes]
- New struct: TreeNode { name: String, token_count: usize, children: Vec<TreeNode> }: Represents a directory or file in the tree hierarchy.

[Dependencies]
Add tiktoken-rs = "0.5" to Cargo.toml for LLM token counting. This provides accurate tokenization matching OpenAI models.

[Testing]
Add unit tests for tokenize_text function with known inputs. Add integration test for build_token_tree with a sample directory structure. Test the full output with a small project to verify the tree appears correctly before file contents.

[Implementation Order]
1. Add tiktoken-rs dependency to Cargo.toml and update.
2. Implement TreeNode struct and tokenize_text function.
3. Implement build_token_tree function to traverse directories and count tokens.
4. Implement format_tree function for the visual output.
5. Modify main function to generate and print the tree before file processing.
6. Test the implementation with sample inputs.

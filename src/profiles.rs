use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::mcp::ToolInfo;

/// Build the 5 realistic open-source MCP server tool profiles used by `mcpdiet bench --realistic`:
/// GitHub, Playwright, Filesystem, Postgres, and Cloudflare.
pub fn realistic_benchmark_profiles() -> BTreeMap<String, Vec<ToolInfo>> {
    let mut map = BTreeMap::new();
    map.insert("cloudflare".to_string(), cloudflare_profile());
    map.insert("filesystem".to_string(), filesystem_profile());
    map.insert("github".to_string(), github_profile());
    map.insert("playwright".to_string(), playwright_profile());
    map.insert("postgres".to_string(), postgres_profile());
    map
}

fn tool(name: &str, description: &str, props: &[(&str, Value)], required: &[&str]) -> ToolInfo {
    let mut prop_map = Map::new();
    for (k, v) in props {
        prop_map.insert((*k).to_string(), v.clone());
    }
    let mut schema = json!({
        "type": "object",
        "properties": Value::Object(prop_map),
        "additionalProperties": false
    });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    ToolInfo {
        name: name.to_string(),
        description: Some(description.to_string()),
        input_schema: schema,
    }
}

fn p_str(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

fn p_enum(desc: &str, vals: &[&str]) -> Value {
    json!({ "type": "string", "enum": vals, "description": desc })
}

fn p_int(desc: &str) -> Value {
    json!({ "type": "integer", "description": desc })
}

fn p_num(desc: &str) -> Value {
    json!({ "type": "number", "description": desc })
}

fn p_bool(desc: &str) -> Value {
    json!({ "type": "boolean", "description": desc })
}

fn p_str_arr(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": desc })
}

/// 26-tool profile modeled after `@modelcontextprotocol/server-github` / GitHub MCP server.
pub fn github_profile() -> Vec<ToolInfo> {
    vec![
        tool(
            "create_or_update_file",
            "Create or update a single file in a GitHub repository on a target branch with a signed commit message and optional blob SHA for optimistic concurrency.",
            &[
                ("owner", p_str("Repository owner username or organization slug.")),
                ("repo", p_str("Repository name without the owner prefix.")),
                ("path", p_str("Repository-relative file path to create or overwrite.")),
                ("content", p_str("UTF-8 file content to write to the repository blob.")),
                ("message", p_str("Git commit message describing the file change.")),
                ("branch", p_str("Target branch name where the commit will be pushed.")),
                ("sha", p_str("Existing blob SHA required when updating an existing file.")),
            ],
            &["owner", "repo", "path", "content", "message", "branch"],
        ),
        tool(
            "search_repositories",
            "Search public and accessible private GitHub repositories using qualifier syntax (language, stars, org, topic) with pagination.",
            &[
                ("query", p_str("GitHub repository search query using standard qualifier syntax.")),
                ("page", p_int("1-based page number for paginated results (default 1).")),
                ("per_page", p_int("Number of results per page between 1 and 100 (default 30).")),
            ],
            &["query"],
        ),
        tool(
            "create_repository",
            "Create a new GitHub repository under the authenticated user account with optional description, visibility, and README initialization.",
            &[
                ("name", p_str("New repository name.")),
                ("description", p_str("Short human-readable repository summary.")),
                ("private", p_bool("Whether the repository should be created as private.")),
                ("auto_init", p_bool("Initialize the repository with a default README commit.")),
            ],
            &["name"],
        ),
        tool(
            "get_file_contents",
            "Fetch the decoded contents of a file or directory listing from a GitHub repository at a specific branch, tag, or commit SHA.",
            &[
                ("owner", p_str("Repository owner username or organization.")),
                ("repo", p_str("Repository name.")),
                ("path", p_str("Path to the file or directory inside the repository.")),
                ("branch", p_str("Optional branch name, tag, or commit SHA to inspect.")),
            ],
            &["owner", "repo", "path"],
        ),
        tool(
            "push_files",
            "Push multiple file additions or edits to a GitHub branch in a single atomic Git tree commit.",
            &[
                ("owner", p_str("Repository owner username or organization.")),
                ("repo", p_str("Repository name.")),
                ("branch", p_str("Branch name to update with the atomic commit.")),
                ("message", p_str("Commit message applied to the multi-file commit.")),
                (
                    "files",
                    json!({
                        "type": "array",
                        "description": "List of file path and UTF-8 content pairs to commit.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string", "description": "Repo-relative file path." },
                                "content": { "type": "string", "description": "Full UTF-8 file contents." }
                            },
                            "required": ["path", "content"]
                        }
                    }),
                ),
            ],
            &["owner", "repo", "branch", "files", "message"],
        ),
        tool(
            "create_issue",
            "Create a new issue in a GitHub repository with title, Markdown body, assignees, labels, and optional milestone number.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("title", p_str("Concise issue title.")),
                ("body", p_str("Detailed Markdown description of the issue.")),
                ("assignees", p_str_arr("GitHub usernames to assign to the issue.")),
                ("labels", p_str_arr("Label names to attach to the issue.")),
                ("milestone", p_int("Numeric milestone ID to associate with the issue.")),
            ],
            &["owner", "repo", "title"],
        ),
        tool(
            "create_pull_request",
            "Open a new pull request merging changes from a head branch into a base branch, supporting draft status and maintainer edits.",
            &[
                ("owner", p_str("Target repository owner.")),
                ("repo", p_str("Target repository name.")),
                ("title", p_str("Pull request title.")),
                ("body", p_str("Pull request Markdown description and test plan.")),
                ("head", p_str("Name of the branch containing proposed changes (or user:branch).")),
                ("base", p_str("Name of the base branch to merge changes into.")),
                ("draft", p_bool("Open the pull request in draft mode.")),
                ("maintainer_can_modify", p_bool("Allow maintainers to push commits to the head branch.")),
            ],
            &["owner", "repo", "title", "head", "base"],
        ),
        tool(
            "fork_repository",
            "Create a fork of an existing GitHub repository into the authenticated user account or a specified organization.",
            &[
                ("owner", p_str("Source repository owner.")),
                ("repo", p_str("Source repository name.")),
                ("organization", p_str("Optional target organization slug for the fork.")),
            ],
            &["owner", "repo"],
        ),
        tool(
            "create_branch",
            "Create a new Git branch reference pointing to the tip of an existing source branch or default branch.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("branch", p_str("Name of the new branch to create.")),
                ("from_branch", p_str("Optional source branch name (defaults to repository default branch).")),
            ],
            &["owner", "repo", "branch"],
        ),
        tool(
            "list_commits",
            "List commits on a branch or commit SHA with optional pagination and path filtering.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("sha", p_str("Branch name or commit SHA to start listing commits from.")),
                ("page", p_int("Page number for paginated commit history.")),
                ("per_page", p_int("Maximum commits returned per page (1 to 100).")),
            ],
            &["owner", "repo"],
        ),
        tool(
            "list_issues",
            "List issues in a GitHub repository filtered by state, labels, sort order, direction, and ISO-8601 updated timestamp.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("state", p_enum("Filter issues by lifecycle state.", &["open", "closed", "all"])),
                ("labels", p_str_arr("Require all listed label names to be present.")),
                ("sort", p_enum("Sort field for returned issues.", &["created", "updated", "comments"])),
                ("direction", p_enum("Sort direction.", &["asc", "desc"])),
                ("since", p_str("Only return issues updated at or after this ISO-8601 timestamp.")),
                ("page", p_int("Pagination page index.")),
                ("per_page", p_int("Items per page (1 to 100).")),
            ],
            &["owner", "repo"],
        ),
        tool(
            "update_issue",
            "Update an existing issue's title, Markdown body, open/closed state, labels, assignees, or milestone.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("issue_number", p_int("Numeric issue identifier.")),
                ("title", p_str("Updated issue title.")),
                ("body", p_str("Updated Markdown issue body.")),
                ("state", p_enum("Updated issue state.", &["open", "closed"])),
                ("labels", p_str_arr("Replacement list of label names.")),
                ("assignees", p_str_arr("Replacement list of assignee usernames.")),
                ("milestone", p_int("Updated milestone ID.")),
            ],
            &["owner", "repo", "issue_number"],
        ),
        tool(
            "add_issue_comment",
            "Post a new Markdown comment on an existing GitHub issue or pull request conversation thread.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("issue_number", p_int("Issue or pull request number.")),
                ("body", p_str("Markdown comment text to publish.")),
            ],
            &["owner", "repo", "issue_number", "body"],
        ),
        tool(
            "search_code",
            "Search code across GitHub repositories by symbol, path, language, filename, or extension qualifiers.",
            &[
                ("q", p_str("Code search query string with optional repo:, language:, and path: qualifiers.")),
                ("sort", p_enum("Optional sort criterion.", &["indexed"])),
                ("order", p_enum("Sort order.", &["asc", "desc"])),
                ("page", p_int("Page index for results.")),
                ("per_page", p_int("Maximum code hits per page (1 to 100).")),
            ],
            &["q"],
        ),
        tool(
            "search_issues",
            "Search issues and pull requests across GitHub using issue qualifiers, sort metrics, and pagination.",
            &[
                ("q", p_str("Issue and PR search query (e.g. repo:org/name is:open label:bug).")),
                ("sort", p_enum("Metric used to order matches.", &["comments", "reactions", "created", "updated"])),
                ("order", p_enum("Sort direction.", &["asc", "desc"])),
                ("page", p_int("Page index.")),
                ("per_page", p_int("Maximum items per page (1 to 100).")),
            ],
            &["q"],
        ),
        tool(
            "search_users",
            "Search GitHub user and organization accounts by login, name, location, language, or follower count.",
            &[
                ("q", p_str("User search query string.")),
                ("sort", p_enum("Optional ranking metric.", &["followers", "repositories", "joined"])),
                ("order", p_enum("Sort direction.", &["asc", "desc"])),
                ("page", p_int("Page index.")),
                ("per_page", p_int("Results per page (1 to 100).")),
            ],
            &["q"],
        ),
        tool(
            "get_issue",
            "Retrieve full metadata, labels, assignees, state, and Markdown body for a single GitHub issue.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("issue_number", p_int("Issue number to fetch.")),
            ],
            &["owner", "repo", "issue_number"],
        ),
        tool(
            "get_pull_request",
            "Fetch complete details of a pull request including mergeability, diff stats, head/base refs, and reviewers.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
            ],
            &["owner", "repo", "pull_number"],
        ),
        tool(
            "list_pull_requests",
            "List and filter repository pull requests by state, head branch, base branch, and sort order.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("state", p_enum("PR lifecycle filter.", &["open", "closed", "all"])),
                ("head", p_str("Filter by head user or org and branch name (user:ref-name).")),
                ("base", p_str("Filter by target base branch name.")),
                ("sort", p_enum("Sort order key.", &["created", "updated", "popularity", "long-running"])),
                ("direction", p_enum("Sort direction.", &["asc", "desc"])),
                ("page", p_int("Page index.")),
                ("per_page", p_int("Results per page (1 to 100).")),
            ],
            &["owner", "repo"],
        ),
        tool(
            "create_pull_request_review",
            "Submit a formal pull request review (APPROVE, REQUEST_CHANGES, or COMMENT) with optional line-level diff comments.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
                ("commit_id", p_str("Optional commit SHA the review applies to.")),
                ("body", p_str("Top-level review summary text.")),
                ("event", p_enum("Review decision action.", &["APPROVE", "REQUEST_CHANGES", "COMMENT"])),
                (
                    "comments",
                    json!({
                        "type": "array",
                        "description": "Optional inline diff review comments.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string", "description": "Relative path of the file being reviewed." },
                                "line": { "type": "integer", "description": "Target line number in the diff." },
                                "body": { "type": "string", "description": "Inline comment body." }
                            },
                            "required": ["path", "body"]
                        }
                    }),
                ),
            ],
            &["owner", "repo", "pull_number", "event"],
        ),
        tool(
            "merge_pull_request",
            "Merge an approved pull request into its base branch using merge, squash, or rebase strategy with SHA verification.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
                ("commit_title", p_str("Custom merge commit title.")),
                ("commit_message", p_str("Extra details appended to the merge commit message.")),
                ("merge_method", p_enum("Git merge strategy.", &["merge", "squash", "rebase"])),
                ("sha", p_str("Expected head commit SHA to guard against race conditions.")),
            ],
            &["owner", "repo", "pull_number"],
        ),
        tool(
            "get_pull_request_files",
            "List all files modified by a pull request including additions, deletions, status, and unified patch hunks.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
            ],
            &["owner", "repo", "pull_number"],
        ),
        tool(
            "get_pull_request_status",
            "Fetch combined commit status checks and GitHub Actions check runs for a pull request's head commit.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
            ],
            &["owner", "repo", "pull_number"],
        ),
        tool(
            "update_pull_request_branch",
            "Update a pull request's head branch with the latest commits from its base branch.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
                ("expected_head_sha", p_str("Optional expected head SHA for optimistic locking.")),
            ],
            &["owner", "repo", "pull_number"],
        ),
        tool(
            "get_pull_request_comments",
            "Retrieve inline code review comments posted on diff hunks of a pull request.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
            ],
            &["owner", "repo", "pull_number"],
        ),
        tool(
            "get_pull_request_reviews",
            "List all submitted review decisions and review timestamps for a pull request.",
            &[
                ("owner", p_str("Repository owner.")),
                ("repo", p_str("Repository name.")),
                ("pull_number", p_int("Pull request number.")),
            ],
            &["owner", "repo", "pull_number"],
        ),
    ]
}

/// 24-tool profile modeled after `@playwright/mcp`.
pub fn playwright_profile() -> Vec<ToolInfo> {
    vec![
        tool(
            "browser_navigate",
            "Navigate the active browser tab to the specified HTTP or HTTPS URL and wait until the page load event completes.",
            &[("url", p_str("Target URL to navigate to, including scheme."))],
            &["url"],
        ),
        tool(
            "browser_navigate_back",
            "Go back one entry in the active browser tab's session history stack.",
            &[],
            &[],
        ),
        tool(
            "browser_navigate_forward",
            "Go forward one entry in the active browser tab's session history stack.",
            &[],
            &[],
        ),
        tool(
            "browser_snapshot",
            "Capture a structured accessibility tree snapshot of the current page with stable element refs for subsequent interactions.",
            &[],
            &[],
        ),
        tool(
            "browser_click",
            "Perform a mouse click or double-click on a target element identified by its accessibility snapshot reference.",
            &[
                ("element", p_str("Human-readable element description used for audit logs and permission prompts.")),
                ("ref", p_str("Exact target element reference ID from the latest accessibility snapshot.")),
                ("doubleClick", p_bool("Perform a double-click instead of a single click.")),
                ("button", p_enum("Mouse button to click.", &["left", "right", "middle"])),
                ("modifiers", p_str_arr("Optional keyboard modifiers held during click (Alt, Control, Meta, Shift).")),
            ],
            &["element", "ref"],
        ),
        tool(
            "browser_type",
            "Type text into an editable input, textarea, or contenteditable element, optionally simulating slow keystrokes or submitting with Enter.",
            &[
                ("element", p_str("Human-readable description of the input field.")),
                ("ref", p_str("Exact element reference ID from the accessibility snapshot.")),
                ("text", p_str("Text string to enter into the focused element.")),
                ("submit", p_bool("Press Enter immediately after typing to submit the form.")),
                ("slowly", p_bool("Dispatch individual keydown/keyup events one character at a time.")),
            ],
            &["element", "ref", "text"],
        ),
        tool(
            "browser_hover",
            "Move the mouse pointer over a target element to trigger hover menus, tooltips, or CSS hover states.",
            &[
                ("element", p_str("Human-readable element description.")),
                ("ref", p_str("Exact element reference ID from the accessibility snapshot.")),
            ],
            &["element", "ref"],
        ),
        tool(
            "browser_drag",
            "Drag a source element and drop it onto a destination element using pointer events.",
            &[
                ("startElement", p_str("Human-readable description of the source element.")),
                ("startRef", p_str("Accessibility snapshot ref of the source element.")),
                ("endElement", p_str("Human-readable description of the drop target element.")),
                ("endRef", p_str("Accessibility snapshot ref of the drop target element.")),
            ],
            &["startElement", "startRef", "endElement", "endRef"],
        ),
        tool(
            "browser_select_option",
            "Select one or more options in a native HTML <select> dropdown element by value or visible label.",
            &[
                ("element", p_str("Human-readable description of the dropdown element.")),
                ("ref", p_str("Exact element reference ID from the accessibility snapshot.")),
                ("values", p_str_arr("Array of option values or labels to select.")),
            ],
            &["element", "ref", "values"],
        ),
        tool(
            "browser_press_key",
            "Press a single keyboard key or key chord such as Enter, Escape, ArrowDown, Tab, or Control+A.",
            &[("key", p_str("Key name or shortcut sequence recognized by Playwright keyboard API."))],
            &["key"],
        ),
        tool(
            "browser_take_screenshot",
            "Capture a PNG or JPEG screenshot of the current viewport, full scrollable page, or a specific element.",
            &[
                ("raw", p_bool("Return uncompressed PNG bytes instead of JPEG compression.")),
                ("filename", p_str("Optional output filename to save the screenshot to disk.")),
                ("element", p_str("Human-readable element description when capturing a single element.")),
                ("ref", p_str("Optional element reference ID to crop the screenshot to that element.")),
                ("fullPage", p_bool("Capture the entire scrollable page instead of only the visible viewport.")),
            ],
            &[],
        ),
        tool(
            "browser_evaluate",
            "Evaluate a JavaScript function expression in the page context or against a specific referenced DOM element.",
            &[
                ("function", p_str("JavaScript arrow function string to evaluate, e.g. () => document.title.")),
                ("element", p_str("Optional human-readable description of the element passed as argument.")),
                ("ref", p_str("Optional element reference ID bound to the first parameter of the function.")),
            ],
            &["function"],
        ),
        tool(
            "browser_console_messages",
            "Return captured browser console log, warning, and error messages emitted since the last navigation.",
            &[("onlyErrors", p_bool("Filter output to only console.error and uncaught page exceptions."))],
            &[],
        ),
        tool(
            "browser_network_requests",
            "Return all recorded HTTP, XHR, and fetch network requests made by the current page with status codes and resource types.",
            &[],
            &[],
        ),
        tool(
            "browser_wait_for",
            "Wait until specified text appears on the page, disappears from the page, or a fixed duration in seconds elapses.",
            &[
                ("time", p_num("Fixed duration to wait in seconds.")),
                ("text", p_str("Visible text string to wait for before continuing.")),
                ("textGone", p_str("Visible text string to wait until it disappears from the DOM.")),
            ],
            &[],
        ),
        tool(
            "browser_file_upload",
            "Attach one or more local file paths to the currently active browser file chooser dialog.",
            &[("paths", p_str_arr("Absolute paths to local files to upload via the file chooser."))],
            &["paths"],
        ),
        tool(
            "browser_handle_dialog",
            "Accept or dismiss a JavaScript alert, confirm, or prompt dialog with optional prompt input text.",
            &[
                ("accept", p_bool("Set true to accept the dialog or false to dismiss it.")),
                ("promptText", p_str("Optional response text entered into a window.prompt dialog.")),
            ],
            &["accept"],
        ),
        tool(
            "browser_resize",
            "Resize the active browser viewport to exact CSS pixel width and height dimensions.",
            &[
                ("width", p_int("Viewport width in CSS pixels.")),
                ("height", p_int("Viewport height in CSS pixels.")),
            ],
            &["width", "height"],
        ),
        tool(
            "browser_pdf_save",
            "Render and save the current page as a PDF document on disk.",
            &[("filename", p_str("Optional output filename for the generated PDF."))],
            &[],
        ),
        tool(
            "browser_tab_list",
            "List all open tabs in the browser context along with their indices, titles, and URLs.",
            &[],
            &[],
        ),
        tool(
            "browser_tab_new",
            "Open a new browser tab and optionally navigate it directly to a target URL.",
            &[("url", p_str("Optional URL to open in the new browser tab."))],
            &[],
        ),
        tool(
            "browser_tab_select",
            "Switch focus to an open browser tab by its 0-based tab index.",
            &[("index", p_int("0-based index of the browser tab to activate."))],
            &["index"],
        ),
        tool(
            "browser_tab_close",
            "Close a browser tab by index, or close the currently active tab if no index is provided.",
            &[("index", p_int("Optional 0-based index of the tab to close."))],
            &[],
        ),
        tool(
            "browser_close",
            "Close the active browser session and release associated browser processes.",
            &[],
            &[],
        ),
    ]
}

/// 12-tool profile modeled after `@modelcontextprotocol/server-filesystem`.
pub fn filesystem_profile() -> Vec<ToolInfo> {
    vec![
        tool(
            "read_file",
            "Read the complete UTF-8 contents of a file inside the allowed workspace directories, with optional head or tail line slicing.",
            &[
                ("path", p_str("Absolute or workspace-relative path to the file to read.")),
                ("head", p_int("Optional number of lines to read from the beginning of the file.")),
                ("tail", p_int("Optional number of lines to read from the end of the file.")),
            ],
            &["path"],
        ),
        tool(
            "read_multiple_files",
            "Read the contents of multiple files concurrently in a single call, returning per-file content or individual read errors.",
            &[("paths", p_str_arr("List of file paths within allowed roots to read."))],
            &["paths"],
        ),
        tool(
            "write_file",
            "Create a new file or completely overwrite an existing file with UTF-8 content inside an allowed root directory.",
            &[
                ("path", p_str("Target file path to write.")),
                ("content", p_str("Complete UTF-8 text content to store in the file.")),
            ],
            &["path", "content"],
        ),
        tool(
            "edit_file",
            "Apply one or more exact line-based text replacements to a file and return a git-style unified diff preview.",
            &[
                ("path", p_str("Path to the file to modify.")),
                (
                    "edits",
                    json!({
                        "type": "array",
                        "description": "Ordered list of oldText/newText replacement blocks.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "oldText": { "type": "string", "description": "Exact text block to match." },
                                "newText": { "type": "string", "description": "Replacement text block." }
                            },
                            "required": ["oldText", "newText"]
                        }
                    }),
                ),
                ("dryRun", p_bool("Preview the unified diff without modifying the file on disk.")),
            ],
            &["path", "edits"],
        ),
        tool(
            "create_directory",
            "Create a new directory and any missing parent directories within allowed workspace roots.",
            &[("path", p_str("Directory path to create."))],
            &["path"],
        ),
        tool(
            "list_directory",
            "List immediate file and subdirectory entries inside a directory with [FILE] and [DIR] type prefixes.",
            &[("path", p_str("Directory path to enumerate."))],
            &["path"],
        ),
        tool(
            "list_directory_with_sizes",
            "List files and subdirectories inside a directory along with byte sizes and optional sorting by name or size.",
            &[
                ("path", p_str("Directory path to inspect.")),
                ("sortBy", p_enum("Field used to sort directory entries.", &["name", "size"])),
            ],
            &["path"],
        ),
        tool(
            "directory_tree",
            "Return a recursive JSON tree representation of all files and directories under the specified root path.",
            &[
                ("path", p_str("Root directory path to traverse recursively.")),
                ("excludePatterns", p_str_arr("Optional glob patterns to omit from the directory tree.")),
            ],
            &["path"],
        ),
        tool(
            "move_file",
            "Move or rename a file or directory from source to destination within allowed workspace directories.",
            &[
                ("source", p_str("Existing file or directory path.")),
                ("destination", p_str("New target path (fails if destination already exists).")),
            ],
            &["source", "destination"],
        ),
        tool(
            "search_files",
            "Recursively search for files and directories matching a case-insensitive glob pattern with optional exclusion globs.",
            &[
                ("path", p_str("Base directory where the recursive search begins.")),
                ("pattern", p_str("Glob or substring pattern to match against paths.")),
                ("excludePatterns", p_str_arr("Glob patterns to exclude from search traversal.")),
            ],
            &["path", "pattern"],
        ),
        tool(
            "get_file_info",
            "Retrieve detailed filesystem metadata for a path including byte size, creation/modification timestamps, permissions, and type.",
            &[("path", p_str("File or directory path to stat."))],
            &["path"],
        ),
        tool(
            "list_allowed_directories",
            "Return the list of canonical root directories that this filesystem MCP server is permitted to access.",
            &[],
            &[],
        ),
    ]
}

/// 9-tool profile modeled after `@modelcontextprotocol/server-postgres` & Postgres MCP Pro.
pub fn postgres_profile() -> Vec<ToolInfo> {
    vec![
        tool(
            "execute_sql",
            "Execute a parameterized read-only SQL query against the connected PostgreSQL database inside a READ ONLY transaction.",
            &[
                ("sql", p_str("SQL query string to execute against PostgreSQL.")),
                ("params", p_str_arr("Optional positional query parameter values.")),
                ("max_rows", p_int("Maximum number of result rows to return (default 200).")),
            ],
            &["sql"],
        ),
        tool(
            "list_schemas",
            "List all accessible PostgreSQL database schemas along with their owners and schema types.",
            &[],
            &[],
        ),
        tool(
            "list_objects",
            "List tables, views, materialized views, sequences, or extensions inside a PostgreSQL schema.",
            &[
                ("schema_name", p_str("Target PostgreSQL schema name (e.g. public).")),
                (
                    "object_type",
                    p_enum(
                        "Kind of database object to enumerate.",
                        &["table", "view", "sequence", "extension"],
                    ),
                ),
            ],
            &["schema_name"],
        ),
        tool(
            "get_object_details",
            "Inspect full column types, nullability, default expressions, primary keys, foreign keys, constraints, and indexes for a database object.",
            &[
                ("schema_name", p_str("Schema containing the target object.")),
                ("object_name", p_str("Table, view, or sequence name.")),
                (
                    "object_type",
                    p_enum("Type of database object.", &["table", "view", "sequence", "extension"]),
                ),
            ],
            &["schema_name", "object_name"],
        ),
        tool(
            "explain_query",
            "Generate a PostgreSQL EXPLAIN or EXPLAIN ANALYZE execution plan with optional hypothetical indexes to evaluate query planner costs.",
            &[
                ("sql", p_str("SQL query to inspect with EXPLAIN.")),
                ("analyze", p_bool("Execute the query and report actual timing and row counts (EXPLAIN ANALYZE).")),
                ("hypothetical_indexes", p_str_arr("Optional DDL statements for hypothetical hypopg indexes.")),
            ],
            &["sql"],
        ),
        tool(
            "analyze_workload_indexes",
            "Analyze top queries from pg_stat_statements and recommend optimal B-tree or composite indexes using cost-based search.",
            &[
                ("max_index_size_mb", p_int("Maximum total size budget in MB for recommended indexes.")),
                ("method", p_enum("Index search strategy.", &["dta", "llm"])),
            ],
            &[],
        ),
        tool(
            "analyze_query_indexes",
            "Evaluate specific SQL queries and recommend missing indexes that reduce planner startup and total cost.",
            &[
                ("queries", p_str_arr("List of up to 10 SQL statements to analyze.")),
                ("max_index_size_mb", p_int("Optional size cap in MB for recommended indexes.")),
            ],
            &["queries"],
        ),
        tool(
            "analyze_db_health",
            "Run PostgreSQL health checks covering index bloat, connection saturation, vacuum lag, buffer cache hit ratio, and replication status.",
            &[(
                "health_type",
                p_enum(
                    "Specific health check category or all checks.",
                    &["all", "index", "connection", "vacuum", "sequence", "replication", "buffer", "constraint"],
                ),
            )],
            &[],
        ),
        tool(
            "get_top_queries",
            "Retrieve the slowest or most resource-intensive SQL queries recorded in pg_stat_statements ordered by total or mean execution time.",
            &[
                ("sort_by", p_enum("Ranking metric.", &["total_time", "mean_time", "resources"])),
                ("limit", p_int("Maximum number of queries to return (default 10).")),
            ],
            &[],
        ),
    ]
}

/// 22-tool profile modeled after `@cloudflare/mcp-server-cloudflare`.
pub fn cloudflare_profile() -> Vec<ToolInfo> {
    vec![
        tool(
            "accounts_list",
            "List all Cloudflare accounts accessible to the authenticated API token with account IDs and settings.",
            &[],
            &[],
        ),
        tool(
            "set_active_account",
            "Select the active Cloudflare account ID used by subsequent Workers, KV, R2, and D1 tool calls.",
            &[("activeAccountIdParam", p_str("32-character Cloudflare account identifier."))],
            &["activeAccountIdParam"],
        ),
        tool(
            "workers_list",
            "List all Cloudflare Workers scripts deployed in the active account along with last modified timestamps and compatibility dates.",
            &[],
            &[],
        ),
        tool(
            "workers_get_worker",
            "Retrieve full configuration metadata, bindings, routes, and deployment status for a specific Cloudflare Worker.",
            &[("scriptName", p_str("Name of the Cloudflare Worker script."))],
            &["scriptName"],
        ),
        tool(
            "workers_get_worker_code",
            "Download the currently deployed JavaScript or ES module bundle source code for a Cloudflare Worker.",
            &[("scriptName", p_str("Name of the Cloudflare Worker script."))],
            &["scriptName"],
        ),
        tool(
            "kv_namespaces_list",
            "List all Workers KV namespaces in the active Cloudflare account with titles and namespace IDs.",
            &[
                ("page", p_int("Pagination page index.")),
                ("per_page", p_int("Maximum namespaces per page.")),
            ],
            &[],
        ),
        tool(
            "kv_namespace_create",
            "Create a new Cloudflare Workers KV namespace with a unique human-readable title.",
            &[("title", p_str("Human-readable title for the new KV namespace."))],
            &["title"],
        ),
        tool(
            "kv_namespace_get",
            "Fetch metadata and configuration details for a single Workers KV namespace by ID.",
            &[("namespace_id", p_str("Workers KV namespace identifier."))],
            &["namespace_id"],
        ),
        tool(
            "kv_namespace_delete",
            "Permanently delete a Workers KV namespace and all key-value pairs stored inside it.",
            &[("namespace_id", p_str("Workers KV namespace identifier to delete."))],
            &["namespace_id"],
        ),
        tool(
            "r2_buckets_list",
            "List all Cloudflare R2 object storage buckets in the active account with creation dates and regions.",
            &[
                ("cursor", p_str("Optional pagination cursor returned by a previous call.")),
                ("limit", p_int("Maximum number of buckets to return.")),
                ("name_contains", p_str("Optional substring filter matched against bucket names.")),
            ],
            &[],
        ),
        tool(
            "r2_bucket_create",
            "Create a new Cloudflare R2 object storage bucket with optional location hint and storage class.",
            &[
                ("name", p_str("Globally unique R2 bucket name within the account.")),
                ("location_hint", p_enum("Optional geographic hint.", &["wnam", "enam", "weur", "eeur", "apac"])),
            ],
            &["name"],
        ),
        tool(
            "r2_bucket_get",
            "Inspect metadata, location, and storage class configuration for a specific R2 bucket.",
            &[("name", p_str("Name of the R2 bucket."))],
            &["name"],
        ),
        tool(
            "r2_bucket_delete",
            "Delete an empty Cloudflare R2 bucket from the active account.",
            &[("name", p_str("Name of the R2 bucket to remove."))],
            &["name"],
        ),
        tool(
            "d1_databases_list",
            "List all Cloudflare D1 serverless SQLite databases in the active account.",
            &[
                ("name", p_str("Optional substring filter for database names.")),
                ("page", p_int("Pagination page index.")),
                ("per_page", p_int("Maximum databases per page.")),
            ],
            &[],
        ),
        tool(
            "d1_database_create",
            "Provision a new Cloudflare D1 serverless SQLite database with optional primary location hint.",
            &[
                ("name", p_str("Name of the new D1 database.")),
                ("primary_location_hint", p_enum("Preferred primary region.", &["wnam", "enam", "weur", "eeur", "apac"])),
            ],
            &["name"],
        ),
        tool(
            "d1_database_get",
            "Retrieve database UUID, file size, table count, and version metadata for a D1 database.",
            &[("database_id", p_str("UUID of the Cloudflare D1 database."))],
            &["database_id"],
        ),
        tool(
            "d1_database_query",
            "Execute a SQL statement with optional bound parameters against a Cloudflare D1 database.",
            &[
                ("database_id", p_str("UUID of the target D1 database.")),
                ("sql", p_str("SQL query string to run against D1.")),
                ("params", p_str_arr("Optional bound query parameters.")),
            ],
            &["database_id", "sql"],
        ),
        tool(
            "hyperdrive_configs_list",
            "List all Cloudflare Hyperdrive database acceleration configurations in the active account.",
            &[],
            &[],
        ),
        tool(
            "hyperdrive_config_get",
            "Inspect origin host, caching rules, and connection pooling configuration for a Hyperdrive ID.",
            &[("hyperdrive_id", p_str("Hyperdrive configuration identifier."))],
            &["hyperdrive_id"],
        ),
        tool(
            "zones_list",
            "List DNS zones in the Cloudflare account filtered by domain name, status, and pagination.",
            &[
                ("name", p_str("Optional exact domain name filter.")),
                ("status", p_enum("Zone status filter.", &["active", "pending", "paused"])),
                ("page", p_int("Page index.")),
                ("per_page", p_int("Results per page.")),
            ],
            &[],
        ),
        tool(
            "dns_records_list",
            "List DNS records (A, AAAA, CNAME, TXT, MX) for a Cloudflare zone with name and type filters.",
            &[
                ("zone_id", p_str("Cloudflare zone identifier.")),
                ("record_type", p_enum("Optional DNS record type.", &["A", "AAAA", "CNAME", "TXT", "MX", "NS"])),
                ("name", p_str("Optional fully qualified DNS record name.")),
            ],
            &["zone_id"],
        ),
        tool(
            "observability_query",
            "Query Cloudflare Workers observability logs, invocations, error rates, and p95 latency metrics over a time window.",
            &[
                ("script_name", p_str("Worker script name to inspect.")),
                ("timeframe", p_enum("Relative lookback window.", &["15m", "1h", "6h", "24h", "7d"])),
                ("status_filter", p_enum("Optional invocation outcome filter.", &["all", "ok", "error"])),
                ("limit", p_int("Maximum log events returned (1 to 200).")),
            ],
            &["script_name"],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realistic_profiles_contain_all_five_servers_with_valid_schemas() {
        let profiles = realistic_benchmark_profiles();
        assert_eq!(profiles.len(), 5);
        for name in [
            "github",
            "playwright",
            "filesystem",
            "postgres",
            "cloudflare",
        ] {
            let tools = profiles.get(name).expect("missing profile");
            assert!(!tools.is_empty(), "profile {} should not be empty", name);
            for t in tools {
                assert!(!t.name.is_empty());
                assert!(t.description.as_deref().unwrap_or("").len() > 10);
                assert_eq!(t.input_schema["type"], json!("object"));
            }
        }
        let total: usize = profiles.values().map(Vec::len).sum();
        assert_eq!(total, 93);
    }
}

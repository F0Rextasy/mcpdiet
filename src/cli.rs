use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "mcpdiet",
    version,
    about = "Put bloated MCP servers on a diet: audit context token waste and compile mcp.json into a lightweight CLI + compact SKILL.md"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Measure exact context token waste across your configured MCP servers
    Audit {
        /// Path to mcp.json / claude.json / config.toml (auto-discovers standard agent configs if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Scan all discovered agent config files across your system
        #[arg(long)]
        all: bool,

        /// Include servers marked as disabled in config files
        #[arg(long)]
        include_disabled: bool,

        /// Allow executing commands from project-local ./.mcp.json or ./mcp.json
        #[arg(long)]
        trust_project: bool,

        /// Per-server introspection timeout in seconds
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,

        /// Number of turns used to estimate per-session token cost
        #[arg(long, default_value_t = 50)]
        turns: u64,

        /// Input token price in USD per 1M tokens (default: $3.00)
        #[arg(long, default_value_t = 3.0)]
        price_per_1m: f64,

        /// Prompt cache hit ratio (0.0 to 1.0, cached reads priced at 0.1x input rate)
        #[arg(long, default_value_t = 0.0)]
        cache_hit: f64,

        /// Emit machine-readable JSON instead of a formatted terminal table
        #[arg(long)]
        json: bool,
    },

    /// Compile mcp.json servers into a compact SKILL.md + offline manifest (never copies secrets)
    Compile {
        /// Path to mcp.json / claude.json / config.toml (auto-discovers if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Output directory for SKILL.md and .mcpdiet-manifest.json
        #[arg(long, short = 'o', default_value = ".agents/skills/mcpdiet")]
        out: PathBuf,

        /// Skill name written into SKILL.md YAML frontmatter
        #[arg(long, default_value = "mcpdiet")]
        name: String,

        /// Only compile specific server name(s) (repeatable)
        #[arg(long = "server")]
        servers: Vec<String>,

        /// Exclude specific server name(s) from compilation (repeatable)
        #[arg(long = "exclude")]
        exclude: Vec<String>,

        /// Include servers marked as disabled in config files
        #[arg(long)]
        include_disabled: bool,

        /// Allow executing commands from project-local ./.mcp.json or ./mcp.json
        #[arg(long)]
        trust_project: bool,

        /// Per-server introspection timeout in seconds
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,
    },

    /// Move selected servers into ~/.config/mcpdiet/servers.json, back up & trim IDE config, and write SKILL.md
    Apply {
        /// Path to IDE mcp.json / claude.json (auto-discovers if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Output directory for SKILL.md and .mcpdiet-manifest.json
        #[arg(long, short = 'o', default_value = ".agents/skills/mcpdiet")]
        out: PathBuf,

        /// Skill name written into SKILL.md YAML frontmatter
        #[arg(long, default_value = "mcpdiet")]
        name: String,

        /// Specific server name(s) to put on a diet (repeatable; defaults to all enabled servers)
        #[arg(long = "server")]
        servers: Vec<String>,

        /// Exclude specific server name(s) from apply (repeatable)
        #[arg(long = "exclude")]
        exclude: Vec<String>,

        /// Set "disabled": true in IDE config instead of removing the server entry
        #[arg(long)]
        disable_only: bool,

        /// Allow executing commands from project-local ./.mcp.json or ./mcp.json
        #[arg(long)]
        trust_project: bool,

        /// Per-server introspection timeout in seconds
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,
    },

    /// Restore servers previously moved by `mcpdiet apply` back into their IDE config
    Restore {
        /// Path to IDE config file to restore (defaults to the most recently applied config)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Specific server name(s) to restore (repeatable; restores all moved servers if omitted)
        #[arg(long = "server")]
        servers: Vec<String>,

        /// Restore the full original backup file verbatim
        #[arg(long)]
        from_backup: bool,
    },

    /// Inspect full JSON input schema for a single tool on demand (offline via manifest when available)
    Describe {
        /// MCP server name from mcp.json or ~/.config/mcpdiet/servers.json
        server: String,

        /// Tool name exposed by the server
        tool: String,

        /// Path to .mcpdiet-manifest.json (defaults to .agents/skills/mcpdiet/.mcpdiet-manifest.json)
        #[arg(long, short = 'm')]
        manifest: Option<PathBuf>,

        /// Fallback mcp.json path if manifest is absent
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Include servers marked as disabled in config files
        #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true")]
        include_disabled: bool,

        /// Allow executing commands from project-local ./.mcp.json or ./mcp.json
        #[arg(long)]
        trust_project: bool,

        /// Per-server timeout in seconds when falling back to live introspection
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,
    },

    /// Execute a single MCP tool on demand with optional JSON field filtering and byte-budget truncation
    Run {
        /// MCP server name from mcp.json or ~/.config/mcpdiet/servers.json
        server: String,

        /// Tool name to execute
        tool: String,

        /// Key=value tool arguments (repeatable, auto-parses bool/number/JSON values)
        #[arg(long = "arg", short = 'a')]
        args: Vec<String>,

        /// Key=value string tool arguments (repeatable, always kept as JSON strings)
        #[arg(long = "str-arg")]
        str_args: Vec<String>,

        /// Raw JSON object string for tool arguments (merged before --arg overrides)
        #[arg(long)]
        json: Option<String>,

        /// Comma-separated JSON field paths to keep (e.g. id,title,user.login or items[].id,items[].user.login)
        #[arg(long)]
        fields: Option<String>,

        /// Maximum UTF-8 byte budget for output (0 disables truncation)
        #[arg(long, default_value_t = 8192)]
        max_bytes: usize,

        /// Path to .mcpdiet-manifest.json for schema-guided --arg coercion and required-arg validation
        #[arg(long, short = 'm')]
        manifest: Option<PathBuf>,

        /// Route execution through the warm local daemon (auto-starts if not running)
        #[arg(long)]
        daemon: bool,

        /// Idle timeout in seconds when auto-starting the local daemon with --daemon
        #[arg(long, default_value_t = 300)]
        idle_secs: u64,

        /// Path to mcp.json / claude.json (auto-discovers vault + agent configs if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Include servers marked as disabled in config files (default: true for explicit run)
        #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true")]
        include_disabled: bool,

        /// Allow executing commands from project-local ./.mcp.json or ./mcp.json
        #[arg(long)]
        trust_project: bool,

        /// Execution timeout in seconds
        #[arg(long, default_value_t = 30)]
        timeout_secs: u64,
    },

    /// Manage the warm idle-timeout local daemon that pools persistent MCP server sessions
    Daemon {
        #[command(subcommand)]
        action: DaemonCommand,
    },

    /// Generate a Before/After token & cost benchmark table (Markdown, text, or JSON)
    Bench {
        /// Benchmark 5 realistic open-source MCP server profiles (GitHub, Playwright, Filesystem, Postgres, Cloudflare)
        #[arg(long)]
        realistic: bool,

        /// Path to mcp.json / claude.json / config.toml (auto-discovers if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Scan all discovered agent config files across your system
        #[arg(long)]
        all: bool,

        /// Include servers marked as disabled in config files
        #[arg(long)]
        include_disabled: bool,

        /// Allow executing commands from project-local ./.mcp.json or ./mcp.json
        #[arg(long)]
        trust_project: bool,

        /// Per-server introspection timeout in seconds
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,

        /// Number of turns used to estimate per-session token cost
        #[arg(long, default_value_t = 50)]
        turns: u64,

        /// Input token price in USD per 1M tokens (default: $3.00)
        #[arg(long, default_value_t = 3.0)]
        price_per_1m: f64,

        /// Prompt cache hit ratio (0.0 to 1.0, cached reads priced at 0.1x input rate)
        #[arg(long, default_value_t = 0.0)]
        cache_hit: f64,

        /// Output format
        #[arg(long, value_enum, default_value_t = BenchFormat::Markdown)]
        format: BenchFormat,
    },
}

#[derive(Debug, Subcommand)]
pub enum DaemonCommand {
    /// Start the local authenticated warm-session daemon
    Start {
        /// Automatically shut down after this many idle seconds (default: 300)
        #[arg(long, default_value_t = 300)]
        idle_secs: u64,

        /// Run the daemon in the foreground instead of detaching
        #[arg(long)]
        foreground: bool,
    },

    /// Show status, port, PID, and active warm sessions of the local daemon
    Status {
        /// Emit machine-readable JSON status
        #[arg(long)]
        json: bool,
    },

    /// Stop the running local daemon and close all pooled MCP sessions
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BenchFormat {
    Markdown,
    Text,
    Json,
}

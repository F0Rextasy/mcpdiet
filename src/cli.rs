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
        /// Path to mcp.json / claude.json (auto-discovers standard agent configs if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Per-server introspection timeout in seconds
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,

        /// Number of turns used to estimate per-session token cost
        #[arg(long, default_value_t = 50)]
        turns: u64,

        /// Input token price in USD per 1M tokens (default: $3.00)
        #[arg(long, default_value_t = 3.0)]
        price_per_1m: f64,

        /// Emit machine-readable JSON instead of a formatted terminal table
        #[arg(long)]
        json: bool,
    },

    /// Compile mcp.json servers into a compact SKILL.md + offline manifest (never copies secrets)
    Compile {
        /// Path to mcp.json / claude.json (auto-discovers if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Output directory for SKILL.md and .mcpdiet-manifest.json
        #[arg(long, short = 'o', default_value = ".agents/skills/mcpdiet")]
        out: PathBuf,

        /// Skill name written into SKILL.md YAML frontmatter
        #[arg(long, default_value = "mcpdiet")]
        name: String,

        /// Per-server introspection timeout in seconds
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,
    },

    /// Inspect full JSON input schema for a single tool on demand (offline via manifest when available)
    Describe {
        /// MCP server name from mcp.json
        server: String,

        /// Tool name exposed by the server
        tool: String,

        /// Path to .mcpdiet-manifest.json (defaults to .agents/skills/mcpdiet/.mcpdiet-manifest.json)
        #[arg(long, short = 'm')]
        manifest: Option<PathBuf>,

        /// Fallback mcp.json path if manifest is absent
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Per-server timeout in seconds when falling back to live introspection
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,
    },

    /// Execute a single MCP tool on demand with optional JSON field filtering and byte-budget truncation
    Run {
        /// MCP server name from mcp.json
        server: String,

        /// Tool name to execute
        tool: String,

        /// Key=value tool arguments (repeatable, auto-parses bool/number/JSON values)
        #[arg(long = "arg", short = 'a')]
        args: Vec<String>,

        /// Raw JSON object string for tool arguments (merged before --arg overrides)
        #[arg(long)]
        json: Option<String>,

        /// Comma-separated JSON field paths to keep (e.g. id,title,user.login)
        #[arg(long)]
        fields: Option<String>,

        /// Maximum UTF-8 byte budget for output (0 disables truncation)
        #[arg(long, default_value_t = 8192)]
        max_bytes: usize,

        /// Path to mcp.json / claude.json (auto-discovers if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Execution timeout in seconds
        #[arg(long, default_value_t = 30)]
        timeout_secs: u64,
    },

    /// Generate a Before/After token & cost benchmark table (Markdown or plain text)
    Bench {
        /// Path to mcp.json / claude.json (auto-discovers if omitted)
        #[arg(long, short = 'c')]
        config: Option<PathBuf>,

        /// Per-server introspection timeout in seconds
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,

        /// Number of turns used to estimate per-session token cost
        #[arg(long, default_value_t = 50)]
        turns: u64,

        /// Input token price in USD per 1M tokens (default: $3.00)
        #[arg(long, default_value_t = 3.0)]
        price_per_1m: f64,

        /// Output format
        #[arg(long, value_enum, default_value_t = BenchFormat::Markdown)]
        format: BenchFormat,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum BenchFormat {
    Markdown,
    Text,
}

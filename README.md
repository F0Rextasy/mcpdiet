<div align="center">
  <img src="assets/logo.svg" alt="mcpdiet logo" width="96" height="96" />
  <h1>mcpdiet</h1>
  <p><strong>Put bloated MCP servers on a diet.</strong></p>
  <p>Audit context token waste across your <code>mcp.json</code> and compile any stdio or Streamable HTTP MCP server into a single 6.76 MB Rust CLI + compact <code>SKILL.md</code> (zero secrets copied).</p>
  <p>
    <a href="https://github.com/F0Rextasy/mcpdiet/actions/workflows/ci.yml"><img src="https://github.com/F0Rextasy/mcpdiet/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-yellow.svg" alt="License: MIT" /></a>
    <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-1.80%2B-orange?logo=rust" alt="Rust 1.80+" /></a>
    <a href="https://t.me/BigBull_App"><img src="https://img.shields.io/badge/Telegram-Community-26A5E4?logo=telegram&logoColor=white" alt="Telegram Community" /></a>
    <a href="https://kreosus.com/f0rextasy"><img src="https://img.shields.io/badge/Kreosus-Support-E91E63" alt="Support on Kreosus" /></a>
  </p>
</div>

<p align="center">
  <img src="assets/demo.gif" alt="mcpdiet interactive terminal walkthrough: audit, compile, describe, run" width="100%" />
</p>

## How It Works

Connect 5 or 6 MCP servers to Claude Code, Cursor, Codex, or OpenCode and you burn tens of thousands of input tokens on raw JSON tool schemas before typing your first prompt. Worse, raw MCP tool calls often dump 20-50 KB of unfiltered JSON straight back into context.

<p align="center">
  <img src="assets/architecture.png" alt="mcpdiet architecture: raw mcp.json to compiled SKILL.md and filtered on-demand execution" width="100%" />
</p>

`mcpdiet` replaces upfront schema bloat with progressive disclosure:

1. **Audit (`mcpdiet audit`):** Connects to your configured MCP servers, counts exact `o200k_base` tokens via `tiktoken-rs`, and prints a per-server waste and cost breakdown.
2. **Compile (`mcpdiet compile`):** Generates a compact `SKILL.md` (one line per tool) plus an offline `.mcpdiet-manifest.json`. Environment variables and HTTP auth headers from `mcp.json` are **never** written to disk.
3. **Describe on demand (`mcpdiet describe`):** Prints a single tool's full JSON schema instantaneously offline from the manifest (0ms server boot).
4. **Run with output filtering (`mcpdiet run`):** Executes a tool over stdio or Streamable HTTP with typed `--arg key=val` flags, `--fields id,user.login` JSON extraction, and safe UTF-8 `--max-bytes` truncation.

## Measured Output (30-Tool Demo Server)

Reproducible locally with `cargo run --example mock_mcp`:

| Metric | Raw MCP (`mcp.json`) | After `mcpdiet` | Reduction |
|---|---:|---:|---:|
| Configured Servers | 1 | 1 | 0% |
| Available Tools | 30 | 30 | 0% |
| Prompt Context Tokens (`o200k_base`) | 4,973 | 756 | **-84.8%** |
| Est. 50-Turn Session Input Cost (@$3.00/1M) | $0.75 | $0.11 | **-84.8%** |

Single statically-linked release binary: **6.76 MB** (includes embedded `o200k_base` tokenizer and `rustls` TLS, zero Node/Python runtime needed).

## Install

```bash
# 1. Install the Rust CLI from crates.io (Rust 1.80+)
cargo install mcpdiet

# 2. Optional: install the companion agent skill (Claude Code, Codex, Cursor, Antigravity)
npx skills add F0Rextasy/mcpdiet

# Or download a prebuilt binary for Windows, macOS, or Linux:
# https://github.com/F0Rextasy/mcpdiet/releases
```

## Quick Start

```bash
# 1. Measure context bloat in your existing agent configs
#    (auto-discovers ./.mcp.json, ~/.claude.json, ~/.cursor/mcp.json, ~/.codex/mcp.json)
mcpdiet audit

# 2. Compile into a compact SKILL.md + offline manifest (secrets stay in mcp.json)
mcpdiet compile --out ./.agents/skills/mcpdiet

# 3. Inspect a single tool schema offline (0ms server boot)
mcpdiet describe github create_issue

# 4. Run a tool with typed args, nested field extraction, and byte-budget cap
mcpdiet run github search_issues --arg query="is:open" --fields id,title,user.login --max-bytes 4096

# 5. Export a Markdown benchmark table for your team or PR
mcpdiet bench --format markdown
```

## Security Invariant

`mcpdiet compile` never copies `env` variables or HTTP `headers` from your `mcp.json` into `SKILL.md` or `.mcpdiet-manifest.json`. Secrets are read directly from your original config file only at `mcpdiet run` execution time. This invariant is enforced by `tests/integration.rs`.

## Who is this NOT for?

- If you only run one tiny MCP server with 3-5 tools, native MCP is already lightweight enough. You do not need `mcpdiet`.
- If you rely on interactive MCP sampling or OAuth browser prompts inside a single IDE, keep that server native and put your heavy read/query servers on a diet instead.

## Community & Support

- **Telegram Community:** https://t.me/BigBull_App
- **Support on Kreosus:** https://kreosus.com/f0rextasy
- **Issues & Feature Requests:** https://github.com/F0Rextasy/mcpdiet/issues

## Star History

<a href="https://star-history.com/#F0Rextasy/mcpdiet&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=F0Rextasy/mcpdiet&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=F0Rextasy/mcpdiet&type=Date" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=F0Rextasy/mcpdiet&type=Date" />
  </picture>
</a>

## License

MIT © 2026 F0Rextasy.

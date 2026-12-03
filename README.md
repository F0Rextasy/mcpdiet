<p>
  <img src="assets/logo.svg" alt="mcpdiet Swiss industrial logo" width="212" />
</p>

# mcpdiet

**Put bloated MCP servers on a token diet.**

Audit exact `o200k_base` context waste across your `mcp.json`, then compile any stdio or Streamable HTTP MCP server into a single 6.76 MB Rust CLI plus a compact 1-line-per-tool `SKILL.md` (zero secrets ever copied to disk).

[![CI](https://github.com/F0Rextasy/mcpdiet/actions/workflows/ci.yml/badge.svg)](https://github.com/F0Rextasy/mcpdiet/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/mcpdiet.svg)](https://crates.io/crates/mcpdiet)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust 1.80+](https://img.shields.io/badge/Rust-1.80%2B-orange?logo=rust)](https://www.rust-lang.org)
[![Telegram Community](https://img.shields.io/badge/Telegram-Community-26A5E4?logo=telegram&logoColor=white)](https://t.me/BigBull_App)
[![Support on Kreosus](https://img.shields.io/badge/Kreosus-Support-E91E63)](https://kreosus.com/f0rextasy)

---

## Token Nutrition Facts (30-Tool Demo Server)

Reproducible locally with `cargo run --example mock_mcp`:

| Nutrition Metric | Raw MCP (`mcp.json`) | After `mcpdiet` | Delta |
|---|---:|---:|---:|
| Configured Servers | 1 | 1 | 0% |
| Available Tools | 30 | 30 | 0% |
| Prompt Context Tokens (`o200k_base`) | 4,973 | 737 | **-85.2%** |
| Est. 50-Turn Input Cost (`$3.00 / 1M`) | $0.75 | $0.11 | **-85.2%** |
| Release Binary Footprint | Node / Python | **6.76 MB static Rust** | **0 runtime deps** |

## Live Terminal Walkthrough (Real `mcpdiet.exe` Capture)

Unedited Windows console capture of `mcpdiet.exe` running `audit`, `bench`, `compile` (with live secret-leak check), offline `describe`, and filtered `run`:

![Real Windows terminal capture of mcpdiet.exe running audit, compile, describe, and filtered run](assets/demo.gif)

<details>
<summary>View still capture of live <code>mcpdiet audit</code> + <code>mcpdiet bench</code></summary>

![Real Windows terminal capture of mcpdiet audit and bench output](assets/demo-audit.png)

</details>

## How Progressive Disclosure Works

![mcpdiet Swiss nutrition-label pipeline: raw 4,973-token mcp.json compiled into 737-token SKILL.md with zero secrets copied](assets/architecture.svg)

| Command | What It Does | Runtime Cost |
|---|---|---|
| `mcpdiet audit` | Connects to configured MCP servers and counts exact `o200k_base` tokens via `tiktoken-rs`. | Live handshake |
| `mcpdiet compile` | Writes compact `SKILL.md` (1 line/tool) + offline `.mcpdiet-manifest.json`. | One-time |
| `mcpdiet describe <srv> <tool>` | Prints a single tool's full JSON schema offline from the manifest. | **0 ms server boot** |
| `mcpdiet run <srv> <tool>` | Executes stdio or Streamable HTTP with typed `--arg`, `--fields`, and UTF-8 `--max-bytes`. | On-demand only |
| `mcpdiet bench` | Outputs a Markdown or JSON before/after table for PRs and team audits. | Live handshake |

## Install

```bash
# Install the Rust CLI from crates.io (Rust 1.80+)
cargo install mcpdiet

# Optional: install the companion agent skill (Claude Code, Codex, Cursor, Antigravity)
npx skills add F0Rextasy/mcpdiet

# Prebuilt binaries for Windows, macOS, and Linux:
# https://github.com/F0Rextasy/mcpdiet/releases
```

## Quick Start

```bash
# 1. Auto-discover ./.mcp.json, ~/.claude.json, ~/.cursor/mcp.json, ~/.codex/mcp.json
mcpdiet audit

# 2. Compile into compact SKILL.md + offline manifest (secrets stay in mcp.json)
mcpdiet compile --out ./.agents/skills/mcpdiet

# 3. Inspect a single tool schema offline (0 ms server boot)
mcpdiet describe github create_issue

# 4. Run a tool with typed args, nested field extraction, and byte cap
mcpdiet run github search_issues --arg query="is:open" --fields id,title,user.login --max-bytes 4096

# 5. Print a shareable Markdown benchmark table
mcpdiet bench --format markdown
```

## Security Invariant

`mcpdiet compile` never copies `env` variables or HTTP `headers` from your `mcp.json` into `SKILL.md` or `.mcpdiet-manifest.json`. Credentials are loaded directly from your original config file only when `mcpdiet run` executes. This invariant is enforced by `tests/integration.rs`.

## Who is this NOT for?

- If you only connect one small MCP server with 3 to 5 tools, native MCP is already lightweight enough.
- If a server requires interactive MCP sampling or browser OAuth prompts inside a single IDE, keep that server native and put your heavy query/CRUD servers on a diet instead.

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

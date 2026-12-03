<p>
  <img src="https://raw.githubusercontent.com/F0Rextasy/mcpdiet/main/assets/logo.svg" alt="mcpdiet Swiss industrial logo" width="212" />
</p>

# mcpdiet

**Put bloated MCP servers on a token diet.**

Audit exact `o200k_base` context waste across all your installed coding agents, move heavy MCP servers into a private `~/.config/mcpdiet/servers.json` vault (`0600`), compile any stdio, Streamable HTTP (`2025-06-18`), or legacy `GET /sse` MCP server into a lightweight Rust CLI plus a compact 1-line-per-tool `SKILL.md`, and pool persistent warm sessions through an authenticated idle-timeout local daemon (zero secrets ever copied to `SKILL.md` or manifests).

[![CI](https://github.com/F0Rextasy/mcpdiet/actions/workflows/ci.yml/badge.svg)](https://github.com/F0Rextasy/mcpdiet/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/mcpdiet.svg)](https://crates.io/crates/mcpdiet)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust 1.80+](https://img.shields.io/badge/Rust-1.80%2B-orange?logo=rust)](https://www.rust-lang.org)
[![Telegram Community](https://img.shields.io/badge/Telegram-Community-26A5E4?logo=telegram&logoColor=white)](https://t.me/BigBull_App)
[![Support on Kreosus](https://img.shields.io/badge/Kreosus-Support-E91E63)](https://kreosus.com/f0rextasy)

---

## Token Nutrition Facts (5-Server Realistic Benchmark)

Reproducible anywhere with zero external config via `mcpdiet bench --realistic` (GitHub, Playwright, Filesystem, Postgres, and Cloudflare profiles counted with exact `o200k_base` BPE):

| Server | Tools | Schema Tokens (`o200k_base`) | % of 200k Context | 50-Turn Uncached | 50-Turn (90% Cache) |
|---|---:|---:|---:|---:|---:|
| `cloudflare` | 22 | 1,683 | 0.84% | $0.25 | $0.05 |
| `filesystem` | 12 | 1,022 | 0.51% | $0.15 | $0.03 |
| `github` | 26 | 3,687 | 1.84% | $0.55 | $0.11 |
| `playwright` | 24 | 1,916 | 0.96% | $0.29 | $0.06 |
| `postgres` | 9 | 861 | 0.43% | $0.13 | $0.03 |

| Metric | Raw MCP (`mcp.json`) | After `mcpdiet` | Delta |
|---|---:|---:|---:|
| Configured Servers | 5 | 5 | 0% |
| Available Tools | 93 | 93 | 0% |
| Prompt Context Tokens (`o200k_base`) | 9,169 | 2,392 | **-73.9%** |
| 200k Context Consumed Before Turn 1 | 4.58% | 1.20% | **-73.9%** |
| Est. 50-Turn Uncached Cost (@$3.00/1M) | $1.38 | $0.36 | **-73.9%** |
| Est. 50-Turn Cost (90% Prompt Cache, 0.1x reads) | $0.28 | $0.07 | **-73.9%** |
| Runtime Dependencies | Node / Python | **Single static Rust binary** | **0 runtime deps** |

Want to test live stdio handshakes across these profiles too? Run `cargo run --example mock_mcp -- --profile github` (supports `github`, `playwright`, `filesystem`, `postgres`, `cloudflare`, and `default`).

## Live Terminal Walkthrough (Real `mcpdiet.exe` Capture)

Unedited Windows console capture of `mcpdiet.exe` running `audit`, `bench`, `compile` (with live secret-leak check), offline `describe`, and filtered `run`:

![Real Windows terminal capture of mcpdiet.exe running audit, compile, describe, and filtered run](https://raw.githubusercontent.com/F0Rextasy/mcpdiet/main/assets/demo.gif)

<details>
<summary>View still capture of live <code>mcpdiet audit</code> + <code>mcpdiet bench</code></summary>

![Real Windows terminal capture of mcpdiet audit and bench output](https://raw.githubusercontent.com/F0Rextasy/mcpdiet/main/assets/demo-audit.png)

</details>

## How Progressive Disclosure Works

![mcpdiet Swiss nutrition-label pipeline: raw mcp.json compiled into compact SKILL.md with zero secrets copied](https://raw.githubusercontent.com/F0Rextasy/mcpdiet/main/assets/architecture.svg)

| Command | What It Does | Runtime Cost |
|---|---|---|
| `mcpdiet audit [--all]` | Connects in parallel to configured MCP servers across Claude Code, Cursor, Codex TOML, VS Code, Windsurf, Gemini CLI, and OpenCode, counting exact `o200k_base` tokens, % of 200k context, and cached/uncached costs. | Live handshake |
| `mcpdiet apply` | Backs up your IDE config, moves selected servers into `~/.config/mcpdiet/servers.json` (`0600`), trims/disables them in the IDE config, and writes `SKILL.md` + offline manifest. | One-time |
| `mcpdiet restore` | Cleanly restores servers moved by `mcpdiet apply` back into your IDE config (or restores the original backup verbatim with `--from-backup`). | Instant |
| `mcpdiet compile` | Writes compact `SKILL.md` (1 line/tool) + offline `.mcpdiet-manifest.json` with optional `--server` / `--exclude` filters. | One-time |
| `mcpdiet describe <srv> <tool>` | Prints a single tool's full JSON schema offline from the manifest. | **0 ms server boot** |
| `mcpdiet run <srv> <tool>` | Executes stdio (including Windows `npx`/`uvx`/`.cmd`), Streamable HTTP (`2025-06-18`), or legacy `GET /sse` tools with schema-guided `--arg` coercion, pre-boot required-arg validation, `--daemon` warm pooling, array-aware `--fields`, and strict UTF-8 `--max-bytes`. | Warm (~ms) or on-demand |
| `mcpdiet daemon start\|status\|stop` | Runs an authenticated `127.0.0.1` idle-timeout daemon (`~/.config/mcpdiet/daemon.json`, `0600`) that pools persistent stdio & Streamable HTTP sessions across `mcpdiet run --daemon` calls (preserving stateful server state like Playwright tabs). | Auto-stops on idle |
| `mcpdiet bench [--realistic]` | Outputs a Markdown, text, or JSON (`--format json`) before/after table with 200k context usage and uncached + 90%-cached cost estimates. | Instant (`--realistic`) or live |

## Install

```bash
# Install the Rust CLI from crates.io (Rust 1.80+)
cargo install mcpdiet

# Or install a prebuilt binary via cargo-binstall
cargo binstall mcpdiet

# POSIX curl installer (Linux x86_64 musl & macOS arm64/x86_64, verifies SHA256SUMS.txt)
curl -fsSL https://raw.githubusercontent.com/F0Rextasy/mcpdiet/main/install.sh | sh

# Homebrew formula (see packaging/homebrew/mcpdiet.rb) or Scoop manifest (packaging/scoop/mcpdiet.json)
# Optional: install the companion agent skill (Claude Code, Codex, Cursor, Antigravity)
npx skills add F0Rextasy/mcpdiet

# Prebuilt archives + SHA256SUMS.txt for Windows, macOS (Apple Silicon & Intel), and Linux (glibc & musl):
# https://github.com/F0Rextasy/mcpdiet/releases
```

## Quick Start

```bash
# 1. Run the built-in 5-server realistic benchmark (zero config required)
mcpdiet bench --realistic --format text

# 2. Audit all installed coding agents in parallel (Claude Code, Cursor, Codex, VS Code, Windsurf, Gemini, OpenCode)
mcpdiet audit --all

# 3. Put heavy servers on a diet in one command (backs up IDE config, moves servers to private vault, writes SKILL.md)
mcpdiet apply --server github --out ./.agents/skills/mcpdiet

# 4. Inspect a single tool schema offline (0 ms server boot)
mcpdiet describe github create_issue

# 5. Run a tool through the warm local daemon (auto-starts, pools stdio/HTTP sessions, auto-stops after idle timeout)
#    When .mcpdiet-manifest.json exists, --arg coerces types from inputSchema and validates required args before boot!
mcpdiet run github search_issues --daemon --arg q="is:open" --fields items[].id,items[].title,items[].user.login --max-bytes 4096

# 6. Check warm daemon pool status or stop it early
mcpdiet daemon status
mcpdiet daemon stop

# 7. Undo at any time
mcpdiet restore
```

## Schema-Guided `mcpdiet run` & Warm Daemon

- **Schema-guided coercion & zero-boot validation:** When `.agents/skills/mcpdiet/.mcpdiet-manifest.json` exists (or `--manifest <path>` is passed), `mcpdiet run` reads the tool's `inputSchema` before contacting any server. Properties declared as `"type": "string"` stay JSON strings even for values like `"001234"` or `"true"`, while `"integer"`, `"number"`, and `"boolean"` values are parsed strictly. Missing `"required"` properties fail immediately with a clear error before paying server startup latency.
- **Warm idle-timeout daemon (`--daemon`):** Passing `--daemon` to `mcpdiet run` routes calls through a local loopback daemon (`127.0.0.1:0`, state in `~/.config/mcpdiet/daemon.json` with `0600` permissions on Unix and 256-bit constant-time token auth). The daemon auto-starts transparently on first use, reuses warm stdio and Streamable HTTP sessions across calls (eliminating cold-boot latency and preserving stateful MCP servers like Playwright or DB sessions), and exits automatically after `--idle-secs` (default `300s`).

## Security Model

- **Zero secret copying:** `mcpdiet compile` never copies `env` variables or HTTP `headers` into `SKILL.md` or `.mcpdiet-manifest.json`. Credentials stay in your original config or the private `0600` vault (`~/.config/mcpdiet/servers.json`) and `${VAR}` references are expanded only at runtime.
- **Authenticated loopback daemon:** `mcpdiet daemon` binds strictly to `127.0.0.1:0`, generates a 256-bit CSPRNG token stored in `0600` `daemon.json`, validates every RPC with constant-time comparison, and closes all child sessions on idle timeout or shutdown.
- **Untrusted project protection:** Project-local `./.mcp.json` and `./mcp.json` files are never executed automatically during discovery unless you explicitly pass `--trust-project` or `--config <path>`.
- **Prompt & YAML injection hardening:** Server names, tool names, and descriptions written to `SKILL.md` are YAML-escaped and stripped of control characters, ANSI sequences, and backtick breakouts.
- **Safe HTTP transport:** Redirects are disabled (`redirect::Policy::none()`), URL userinfo/query parameters are stripped from error logs, and both stdio and HTTP responses enforce strict size caps.

## Who is this NOT for?

- If you only connect one small MCP server with 3 to 5 tools, native MCP is already lightweight enough.
- If a server requires interactive MCP sampling or IDE-managed browser OAuth flows inside a single editor session, keep that server native (`--exclude <server>`) and put your heavy query/CRUD servers on a diet instead.

## More Lightweight Tools by F0Rextasy

| Project | What It Does | Stack |
|---|---|---|
| [**bigbullui**](https://github.com/F0Rextasy/bigbullui) | 634+ warm-paper editorial React + Tailwind components with zero-backend CLI & MCP catalog | TypeScript / React |
| [**hudpill**](https://github.com/F0Rextasy/hudpill) | Dynamic Island HUD & TUI for live AI coding agent status, approvals, and cost tracking | Rust |
| [**slopgate**](https://github.com/F0Rextasy/slopgate) | Zero-LLM-token tree-sitter diff gate that blocks AI code slop, stubbed tests, and leaked secrets | Rust |
| [**shellveil**](https://github.com/F0Rextasy/shellveil) | Zero-trust CLI wrapper and outbound proxy that masks `.env` secrets from AI coding agents | Rust |
| [**readmeclip**](https://github.com/F0Rextasy/readmeclip) | Zero-FFmpeg screen recorder & auto-zoom GIF/video exporter tuned for GitHub README budgets | Rust |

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

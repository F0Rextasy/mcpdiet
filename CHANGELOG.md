# Changelog

All notable changes to `mcpdiet` are documented in this file.

## [0.3.0] - 2026-12-03

### Added
- **Warm Idle-Timeout Local Daemon (`mcpdiet daemon start|status|stop` + `mcpdiet run --daemon`):** Authenticated loopback daemon (`127.0.0.1:0`, `0600` `~/.config/mcpdiet/daemon.json`, 256-bit CSPRNG token with constant-time comparison) that pools persistent stdio and Streamable HTTP MCP sessions across `mcpdiet run --daemon` calls, preserves stateful server state, auto-starts transparently when needed, and shuts down automatically after `--idle-secs` (default 300s).
- **Schema-Guided Smart `mcpdiet run` (`--manifest` / automatic `.mcpdiet-manifest.json` lookup):** Coerces `--arg key=value` using the tool's declared JSON `inputSchema` property types (`string` stays string even for `"001234"` or `"true"`; `integer`, `number`, `boolean`, `array`, and `object` parsed strictly) and pre-validates `required` properties before paying server boot latency.
- **Reproducible 5-Server Realistic Benchmark (`mcpdiet bench --realistic` + `examples/mock_mcp.rs --profile`):** Benchmarks 5 realistic open-source MCP server tool profiles (GitHub, Playwright, Filesystem, Postgres, Cloudflare; 93 tools total) with exact `o200k_base` token counts, % of 200k context window consumed before turn 1, compiled `SKILL.md` tokens, savings %, and uncached + 90%-cached 50-turn costs in text, Markdown, and JSON.
- **Context Window Metrics in `audit` and `bench`:** Added `% 200k Ctx` columns and `context_window_tokens` / `raw_context_window_percent` / `diet_context_window_percent` JSON fields plus per-server Markdown breakdown tables for multi-server reports.
- **Packaging & Open Graph Asset:** Added `1280x640` Swiss Industrial `assets/og-social.png` (excluded from crates.io tarball), POSIX `install.sh` with `SHA256SUMS.txt` verification, `packaging/homebrew/mcpdiet.rb`, and `packaging/scoop/mcpdiet.json`.
- **Stateful & Multi-Profile `mock_mcp`:** Added `state_inc`, `state_get`, `state_set`, `session_info` tools and `--profile <github|playwright|filesystem|postgres|cloudflare>` support in `examples/mock_mcp.rs`.

## [0.2.0] - 2026-12-03

### Added
- `mcpdiet apply` and `mcpdiet restore`: move selected servers into `~/.config/mcpdiet/servers.json` (`0600` on Unix), back up and trim/disable them in IDE configs, and generate `SKILL.md` in one step.
- `--include-disabled` flag (defaulting to `true` for explicit `mcpdiet run` / `mcpdiet describe`) plus automatic vault lookup, eliminating the disabled-server Catch-22.
- `--server` and `--exclude` filters on `mcpdiet compile` and `mcpdiet apply`.
- `mcpdiet audit --all` and `mcpdiet bench --all` to scan all installed agent configs (Claude Code global + `projects[cwd]`, Cursor, Codex `~/.codex/config.toml`, VS Code, Windsurf, Gemini CLI, Antigravity, OpenCode).
- `mcpdiet bench --format json` support.
- `--str-arg key=value` flag on `mcpdiet run` to pass values strictly as JSON strings.
- `--cache-hit <0.0..=1.0>` flag and transparent uncached vs. prompt-cached cost breakdown in audit/bench output.
- `--trust-project` security gate: untrusted `./.mcp.json` and `./mcp.json` files are skipped unless `--trust-project` or explicit `--config` is passed.
- Legacy `GET /sse` MCP transport fallback alongside full `2025-06-18` Streamable HTTP.
- Swiss Industrial ANSI terminal palette respecting `NO_COLOR` and TTY detection.
- Parallel server introspection via `tokio::task::JoinSet`.
- `[package.metadata.binstall]` metadata, `SHA256SUMS.txt`, and build provenance attestations in release workflow.

### Fixed
- Windows `npx`/`uvx`/`.cmd` stdio spawning via `PATH`/`PATHEXT` resolution with `cmd.exe /d /s /c` only for `.cmd`/`.bat` and CR/LF/NUL rejection.
- Streamable HTTP MCP compliance: sends `notifications/initialized`, negotiates `2025-06-18` + `MCP-Protocol-Version` header, streams multi-line SSE frames matching `expected_id`, and sends `DELETE` on session teardown.
- `StdioSession` deduplication with bounded 4 KB stderr tail capture, bounded `read_until(b'\n')` framing, and `-32601` replies to server-initiated requests.
- `SKILL.md` YAML frontmatter escaping and control-char/backtick sanitization to prevent prompt/YAML/shell injection.
- Stripped URL userinfo/query parameters from error logs, disabled HTTP redirects (`redirect::Policy::none()`), and shared a single `reqwest::Client`.
- `mcpdiet run` now honors MCP `isError: true` (prints to stderr and exits non-zero), supports `structuredContent` and multi-block `content`, and supports `items[].field` array traversal plus auto-mapping on wrapper objects in `--fields`.
- Empty `nextCursor: ""` and cursor cycle detection in `tools/list` pagination.
- `parse_kv_arg` preserves leading-zero strings and parses `u64` before `f64` (no Snowflake ID precision loss).
- `truncate_utf8` stays strictly `<= max_bytes`.
- `compact_first_sentence` splits on `". "` so `Node.js` and `v2.0` are not truncated mid-token.
- Null-safe config deserialization (`"env": null`), runtime `${VAR}` expansion, relative `cwd` resolution, and warn-and-skip for malformed entries.
- Fixed `$0.75` column alignment (`{:>16}`) and signed `savings_pct`.

## [0.1.1] - 2026-04-12

### Added
- Initial public release of `mcpdiet` (`audit`, `compile`, `describe`, `run`, `bench`) with `o200k_base` token counting and `SKILL.md` compilation.

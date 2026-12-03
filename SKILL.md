---
name: mcpdiet
description: Put bloated MCP servers on a diet with the mcpdiet Rust CLI. Use when auditing MCP context token waste across agents, running reproducible realistic multi-server benchmarks, moving heavy servers into a private vault with apply/restore, compiling mcp.json into a compact SKILL.md + offline manifest, inspecting tool schemas offline, or executing MCP tools with schema-guided coercion, warm daemon session pooling, array-aware JSON field filtering, and byte-budget truncation.
license: MIT
---

# mcpdiet Skill

Use `mcpdiet` to stop raw MCP server tool schemas and unfiltered JSON responses from consuming your context window.

## Install

```bash
cargo install mcpdiet
```

Or install a prebuilt binary via `cargo binstall mcpdiet`, `curl -fsSL https://raw.githubusercontent.com/F0Rextasy/mcpdiet/main/install.sh | sh`, Homebrew (`packaging/homebrew/mcpdiet.rb`), Scoop (`packaging/scoop/mcpdiet.json`), or https://github.com/F0Rextasy/mcpdiet/releases.

## Core Commands

```bash
# 1. Audit exact o200k_base token waste, 200k context %, and cached/uncached costs across all installed agents
mcpdiet audit --all

# 2. Move selected heavy servers into ~/.config/mcpdiet/servers.json (0600), back up & trim IDE config, and write SKILL.md
mcpdiet apply --server github --out ./.agents/skills/mcpdiet

# 3. Restore moved servers back into your IDE config at any time
mcpdiet restore

# 4. Compile without mutating IDE config (optional --server / --exclude filters)
mcpdiet compile --out ./.agents/skills/mcpdiet

# 5. Inspect a single tool's full JSON schema offline (0ms server boot)
mcpdiet describe <server> <tool>

# 6. Run a tool through the warm local daemon (auto-starts, pools stateful stdio/HTTP sessions, auto-stops on idle)
#    When .mcpdiet-manifest.json exists, --arg coerces types from inputSchema and validates required args before boot
mcpdiet run <server> <tool> --daemon --arg query="is:open" --fields items[].id,items[].title,items[].user.login --max-bytes 4096

# 7. Manage the warm local daemon explicitly
mcpdiet daemon start --idle-secs 300
mcpdiet daemon status --json
mcpdiet daemon stop

# 8. Export a Markdown, text, or JSON Before/After benchmark (or run the built-in 5-server realistic suite)
mcpdiet bench --realistic --format markdown
mcpdiet bench --format json --cache-hit 0.9
```

## Security Notes

- Project-local `./.mcp.json` and `./mcp.json` files are skipped automatically unless `--trust-project` or an explicit `--config <path>` is provided.
- `env` secrets and HTTP `headers` are never copied into `SKILL.md` or `.mcpdiet-manifest.json`.
- `mcpdiet daemon` listens only on `127.0.0.1:0`, stores its 256-bit token in `0600` `~/.config/mcpdiet/daemon.json`, verifies every request in constant time, and shuts down automatically after `--idle-secs`.

## Workflow for Coding Agents

1. When a user reports high context usage, slow prompts, or too many MCP servers, run `mcpdiet audit --all` first to show exact `o200k_base` token counts, 200k context usage, and both uncached and cached cost estimates.
2. Run `mcpdiet apply --server <heavy_server> --out ./.agents/skills/mcpdiet` to back up the IDE config, move the server to the private vault, and generate a lightweight `SKILL.md` + `.mcpdiet-manifest.json`.
3. When calling a compiled tool, run `mcpdiet describe <server> <tool>` first if unsure of parameter names, then call `mcpdiet run <server> <tool> --daemon` with `--fields` and `--max-bytes` so large responses do not flood context and repeated or stateful calls reuse warm MCP sessions.
4. Never copy or print secrets from `mcp.json`; `mcpdiet` expands `${VAR}` and reads credentials directly from the config or private vault at execution time.

## License

MIT.

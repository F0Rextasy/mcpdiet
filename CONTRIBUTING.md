# Contributing to mcpdiet

Thanks for helping make `mcpdiet` faster, safer, and more reliable.

## Local Development

Requirements: Rust `1.80+` (`rustfmt` and `clippy` components installed).

```bash
git clone https://github.com/F0Rextasy/mcpdiet.git
cd mcpdiet
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

## Pull Request Checklist

- Add unit or integration tests covering new behavior or bug fixes.
- Keep `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --all-targets` green.
- Never log or serialize credentials from `mcp.json` into `SKILL.md`, manifests, or error messages.
- Keep commit messages clear and scoped to one change.

# tsplit

Minimal foreground terminal splitter derived from Herdr 0.9.5 (Apache-2.0). No daemon, sessions, tabs or agents. Targets Linux, macOS and Windows (Windows 10 1809+ with ConPTY, preferably Windows Terminal).

Requires Rust (see rust-toolchain.toml) and Zig 0.16.0. Run `cargo build --release` and `target/release/tsplit` (Windows: `target/release/tsplit.exe`). This initial extraction is not yet build- or runtime-verified.

Default prefix Ctrl+B: v right, - down, h/j/k/l focus, x close, arrows resize. Configure in `~/.config/tsplit/config.toml` (Windows: `%APPDATA%/tsplit/config.toml`; `XDG_CONFIG_HOME` overrides either). Example:

```toml
[keys]
prefix = "ctrl+b"
split_right = "prefix+v"
split_down = "ctrl+alt+down"
```

Original BSP layout, Ghostty VT bindings and vendored libraries are retained; the foreground glue is new. See TSPLIT_PLAN.md for acceptance criteria.

CI builds and tests all three operating systems, including native PTY shell I/O and resize. Windows uses the system default command interpreter (ComSpec).

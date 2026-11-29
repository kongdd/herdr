# tsplit

Minimal foreground terminal splitter derived from Herdr 0.9.5 (Apache-2.0). No daemon, sessions, tabs or agents.

Requires Rust (see rust-toolchain.toml) and Zig 0.16.0. Run `cargo build --release` and `target/release/tsplit`. This initial extraction is not yet build- or runtime-verified.

Default prefix Ctrl+B: v right, - down, h/j/k/l focus, x close, arrows resize. Configure in `~/.config/tsplit/config.toml` (or XDG_CONFIG_HOME). Example:

```toml
[keys]
prefix = "ctrl+b"
split_right = "prefix+v"
split_down = "ctrl+alt+down"
```

Original BSP layout, Ghostty VT bindings and vendored libraries are retained; the foreground glue is new. See TSPLIT_PLAN.md for acceptance criteria.

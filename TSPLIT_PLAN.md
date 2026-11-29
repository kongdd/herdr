# tsplit

Base: Herdr 0.9.5, commit e8d7d9705a7a2c89cef4dd42079379f05685af87. Retain Apache-2.0 license and upstream notices.

## Scope
- Single foreground TUI process; no daemon, socket, session recovery, tabs, workspaces, agents, sidebar, update or telemetry.
- Nested right/down splits, focus movement, close, resize, configurable prefix/direct shortcuts.
- Linux and macOS, including SSH. No dependency on herdr-core or tmux.

## Implementation
- Reuse src/layout.rs BSP tree and its tests.
- Preserve portable-pty and crates/ghostty-vt, upstream input encoding, terminal rendering and resize logic. Extract only required code; do not rewrite terminal emulator.
- Introduce minimal foreground event loop; remove server/client and unrelated app state only after dependencies are isolated.
- Preserve terminal restoration on errors and process cleanup on pane exit; last pane exit terminates application.
- Configuration: ~/.config/tsplit/config.toml. Default prefix ctrl+b; v right, minus down, h/j/k/l focus, x close, arrows resize. Direct bindings supported. Unknown or duplicate bindings produce clear errors.

## Acceptance gates
- [ ] Build on Linux x86_64 and macOS arm64.
- [ ] BSP nested splits, close/collapse, minimum size, resize, focus tests.
- [ ] Keyboard configuration and forwarding tests (including Ctrl+C, escape sequences and paste).
- [ ] Manual PTY tests with shell, Vim, htop, Julia REPL and Pi; Unicode, truecolor, cursor and resize.
- [ ] Verify no daemon or IPC dependency, no orphan pane children after normal exit, and terminal restoration.
- [ ] Confirm no extra product functionality and preserve upstream licensing.

Do not merge before compile and compatibility checks pass. This document is a plan, not a completed implementation.

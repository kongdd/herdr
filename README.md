# tsplit

Minimal foreground terminal splitter derived from Herdr 0.9.5 (Apache-2.0). No daemon, sessions, tabs or agents. Targets Linux, macOS and Windows (Windows 10 1809+ with ConPTY, preferably Windows Terminal).

Requires Rust (see rust-toolchain.toml) and Zig 0.16.0. Run `cargo build --release` and `target/release/tsplit` (Windows: `target/release/tsplit.exe`). Automated tests and release builds cover all three platforms; interactive SSH compatibility still requires manual acceptance.

Default splits: Alt+Right / Alt+Down on Windows and Linux; Ctrl+Right / Ctrl+Down on macOS. Right-click a pane or press Ctrl+B then m to open the six-item menu (Split Right, Split Down, Maximize/Restore Pane, Equalize Panes, Close Pane, Quit tsplit). Close with Alt+Shift+W on Windows/Linux or Ctrl+Shift+W on macOS; closing the last pane exits tsplit. Quit all panes with Alt+Shift+Q on Windows/Linux or Ctrl+Shift+Q on macOS. Press Y or click Quit to confirm; Esc, N or Enter cancels. Quitting returns to the parent shell when launched from one, and terminates the foreground SSH command if launched directly with ssh -t. Ctrl+B then h/j/k/l focuses panes, arrows resize. Configure in `~/.config/tsplit/config.toml` (Windows: `%APPDATA%/tsplit/config.toml`; `XDG_CONFIG_HOME` overrides either). Example:

```toml
shell = "auto"
split_cwd = "current" # or "startup"
remember_layout = true

[keys]
prefix = "ctrl+b"
split_right = "ctrl+right"
split_down = "ctrl+down"
split_menu = "prefix+m"
close_pane = "ctrl+shift+w"
quit = "ctrl+shift+q"
zoom = "ctrl+shift+m"
equalize = "ctrl+shift+e"
```

Original BSP layout, Ghostty VT bindings and vendored libraries are retained; the foreground glue is new. See TSPLIT_PLAN.md for acceptance criteria.

CI builds and tests all three operating systems, including native PTY shell I/O and resize. Windows defaults to PowerShell 7 (pwsh.exe), then Windows PowerShell, then ComSpec if neither is installed. Linux/macOS use $SHELL, then the account login shell, then /bin/sh. Set shell to an executable name or absolute path to override auto detection.

## SSH

Run `ssh -t user@host tsplit` (or log in and run `tsplit`). Defaults follow the OS running tsplit, not the local SSH client. For a Mac client connecting to Linux, set the Ctrl bindings shown above on the remote host. Disable conflicting OS/terminal shortcuts (macOS Mission Control may capture Ctrl+Right/Down). Legacy terminals may not distinguish Ctrl+Shift+Q from Ctrl+Q (or Ctrl+Shift+W from Ctrl+W). Use the menu or configure a prefix binding such as quit = "prefix+q" when necessary. The terminal must forward modified arrows and mouse reporting; the keyboard menu works without mouse forwarding. SSH disconnect ends this foreground tool; live processes are not retained; layout snapshots are independent of the SSH connection.

New splits inherit the focused shell's current working directory by default, including after cd. Set top-level `split_cwd = "startup"` to use the directory where tsplit was launched instead. Current mode falls back to that directory if process cwd lookup fails. Run tsplit on the remote host to inherit remote directories; it cannot inspect the remote cwd of a nested ssh process running inside a local pane.

## Releases

Ordinary pushes to `tsplit` run tests and release-mode builds, but never publish a GitHub Release. To explicitly release, set the desired version in Cargo.toml, commit it, then push a matching `tsplit-v<version>` tag (for example `git tag tsplit-v0.1.6` followed by `git push origin tsplit-v0.1.6`). The tag-triggered CI must pass all three platforms before packaging and publishing. A manual workflow dispatch on `tsplit` with `publish: true` also explicitly requests publication, when GitHub exposes that workflow. The default manual run is test-only. Existing release assets are never overwritten.

## Border rendering

On Kitty, Ghostty and WezTerm (detected through TERM or TERM_PROGRAM), separators use cached, cell-aligned Kitty graphics for independent green/gray junction arms. No continuous refresh is introduced; border graphics are updated only when their layout, focus, visible cells or pixel geometry changes. Unknown terminals and ordinary tmux/screen sessions use standard Unicode box-drawing characters with neutral mixed junctions.

Set `TSPLIT_PIXEL_BORDERS=0` to force text borders (for example, if an SSH gateway strips graphics), or `TSPLIT_PIXEL_BORDERS=1` to opt in when the SSH client supports Kitty graphics but its identity is not forwarded. Detection is environment-based, not an active protocol negotiation. Pixel separators use fixed RGB green and gray so all arms share the same color and stroke geometry; text fallback follows the terminal ANSI palette. Real terminal visual compatibility requires manual acceptance.

## Pane interaction

Drag an internal border to resize; double-click it to reset that split to 50:50. Maximize/restore the focused pane with Alt+Shift+M (macOS: Ctrl+Shift+M); other panes keep running. Equalize Panes resets each BSP split to 50:50 (Alt+Shift+E or Ctrl+Shift+E). Mouse wheel scrolls three lines through the pane's existing Ghostty history. Drag left mouse button to select and copy on release. Local copy uses system clipboard helpers, remote SSH uses OSC 52 (terminal must allow it). Applications that request mouse tracking receive mouse events; hold Shift to select or scroll locally instead. Right click remains the tsplit menu. Pixel-accurate mouse reporting is not supported. Menus, scrollback and selection reuse the original Herdr BSP, Ghostty VT and selection algorithms, without the Herdr client/server layer. Interactive mouse/clipboard compatibility still needs manual verification.

## Directory layout restoration

By default, `tsplit` saves the split tree, ratios, focused pane and per-pane working directories under the user state directory (Linux/macOS: `$XDG_STATE_HOME` or `~/.local/state/tsplit/layouts`; Windows: `%LOCALAPPDATA%/tsplit/layouts`). The canonical launch directory selects the snapshot. Quit and start again in the same directory to restore the layout with fresh shells. Deleted directories fall back to the launch directory. No processes, terminal output or commands are restored. Use `tsplit --fresh` to start over or `remember_layout = false` to disable persistence. Concurrent instances in one directory use last-writer-wins; invalid snapshots are ignored. Snapshots are atomically replaced only when contents change, on a periodic checkpoint and normal exit.

## Resource and compatibility acceptance

PTY output and terminal input wake the main loop via a bounded coalesced channel. Idle frames are not redrawn; periodic checks remain for child status and layout checkpoints. Unix teardown targets the pane's own PTY session, including foreground/background jobs within it. Windows uses a kill-on-close Job Object with a process-tree fallback if attachment fails. Processes deliberately detached into another Unix session are outside this ownership boundary. Automated tests cover layout restoration, wake coalescing, PTY I/O, scrolling, Unicode and RGB styles. Linux CI additionally exercises real Julia REPL, Vim and htop in PTYs. Pi and Claude Code, full-screen interaction, SSH clipboard behavior and idle CPU/power measurements require separate end-to-end acceptance. See ACCEPTANCE.md.

Legacy SSH-safe default aliases (after Ctrl+B): v split right, s split down, w close, q quit, z maximize/restore, e equalize. Explicit custom bindings take precedence. Linux CI also runs the compiled foreground program in a controlling PTY to check directory restoration, idle CPU/output and background process cleanup.

On Unix, SIGHUP/SIGTERM/SIGINT request a graceful layout checkpoint and pane cleanup. On Windows, closing the process closes owned Job Objects. CI cancels superseded runs on the same ref; only explicit release requests publish the tested commit. Legacy SSH clients can use the prefix shortcuts without keyboard protocol negotiation.

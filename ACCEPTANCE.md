# Interactive acceptance checklist
Automated on all OS: unit tests, PTY I/O and resize, history, UTF-8/wide-cell/RGB, layout state, coalesced wakeup. Linux additionally runs actual Julia REPL, Vim and htop inside the native PTY and checks editing/output/exit. The test is not a full GUI/TUI end-to-end test.

Manual acceptance (do not mark passed without running):
- Windows, Linux, macOS: start tsplit, split twice, resize, maximize and restore, change each cwd, quit, restart from the same directory, verify focus and layout; restart from another directory.
- Launch a foreground Julia REPL, Vim, htop, Pi and Claude Code in separate panes. Exercise typing Chinese/emoji, arrow keys, Esc, Ctrl+C, selection, multiline paste and resizing. For Pi/Claude Code use a configured account and a disposable work directory; no credentials in CI. Verify exit returns to shell and quitting tsplit cleans up owned child processes.
- From macOS/Windows/Linux SSH clients, run tsplit remotely. Verify modified arrows and prefix menu fallback, mouse input, OSC52 copy (requires client permission), bracketed paste and UTF-8/truecolor.
- Idle CPU and power: compare a single idle pane and four idle panes for at least 60 seconds against v0.1.4 under the same terminal; measure tsplit separately from shells and terminal emulator. Verify no repeated idle rendering. On Linux measure process CPU with pidstat; macOS Activity Monitor; Windows Task Manager or performance counters. Do not report theoretical redraw savings as measured watts.
- Unix foreground/background jobs in the PTY session should terminate; deliberately detached sessions are excluded. Windows verify Job Object/fallback with a child and grandchild.

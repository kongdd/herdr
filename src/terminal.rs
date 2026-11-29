use crate::ghostty::{self, CellColor, CellWide, RenderState, RowCells, RowIterator, Terminal};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    Frame,
};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver},
        Arc, Mutex,
    },
    thread,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Debug, Clone, Copy)]
pub struct ScrollMetrics {
    pub offset_from_bottom: usize,
    pub max_offset_from_bottom: usize,
    pub viewport_rows: usize,
}
pub struct Pane {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    rx: Receiver<Vec<u8>>,
    pub terminal: Terminal,
    render: RenderState,
    size: (u16, u16, u32, u32),
    wake: Option<crate::events::Wake>,
    damage: bool,
    initial_cwd: PathBuf,
    pid: Option<u32>,
    #[cfg(windows)]
    job: Option<crate::process::Job>,
    #[cfg(windows)]
    cwd_report: crate::cwd::CwdReport,
}
impl Pane {
    pub fn new(area: Rect) -> Result<Self> {
        Self::new_at(area, &std::env::current_dir()?)
    }
    pub fn new_at(area: Rect, cwd: &Path) -> Result<Self> {
        Self::new_with_shell(area, cwd, None)
    }
    pub fn new_with_shell(area: Rect, cwd: &Path, shell: Option<&str>) -> Result<Self> {
        Self::new_with_wake(area, cwd, shell, None)
    }
    pub fn new_with_wake(
        area: Rect,
        cwd: &Path,
        shell: Option<&str>,
        wake: Option<crate::events::Wake>,
    ) -> Result<Self> {
        let (w, h) = (area.width.max(1), area.height.max(1));
        let (cw, ch) = cell_size();
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: h,
                cols: w,
                pixel_width: (u32::from(w) * cw).min(u32::from(u16::MAX)) as u16,
                pixel_height: (u32::from(h) * ch).min(u32::from(u16::MAX)) as u16,
            })
            .map_err(|e| e.to_string())?;
        let mut cmd = shell.map(CommandBuilder::new).unwrap_or_else(default_shell);
        cmd.env("TERM", ghostty::TERM);
        cmd.env("COLORTERM", "truecolor");
        cmd.cwd(cwd);
        #[cfg(windows)]
        configure_windows_shell(&mut cmd);
        let mut terminal = Terminal::new(w, h, 10000)?;
        terminal.enable_kitty_graphics()?;
        terminal.resize(w, h, cw, ch)?;
        let render = RenderState::new()?;
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = Arc::new(Mutex::new(pair.master.take_writer().map_err(|e| e.to_string())?));
        let callback = writer.clone();
        terminal.set_write_pty_callback(move |b| {
            if let Ok(mut w) = callback.lock() {
                let _ = w.write_all(b);
            }
        })?;
        let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        drop(pair.slave);
        let pid = child.process_id();
        #[cfg(windows)]
        let job = crate::process::Job::attach(child.as_ref());
        let (tx, rx) = mpsc::sync_channel(64);
        let signal = wake.clone();
        thread::spawn(move || {
            let mut buf = [0; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                        if let Some(w) = &signal {
                            crate::events::notify(w);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            if let Some(w) = &signal {
                crate::events::notify(w);
            }
        });
        Ok(Self {
            master: pair.master,
            child,
            writer,
            rx,
            terminal,
            render,
            size: (w, h, cw, ch),
            wake,
            damage: true,
            initial_cwd: cwd.to_path_buf(),
            pid,
            #[cfg(windows)]
            job,
            #[cfg(windows)]
            cwd_report: Default::default(),
        })
    }
    pub fn scroll_metrics(&self) -> Option<ScrollMetrics> {
        let s = self.terminal.scrollbar().ok()?;
        Some(ScrollMetrics {
            offset_from_bottom: s.total.saturating_sub(s.offset + s.len),
            max_offset_from_bottom: s.total.saturating_sub(s.len),
            viewport_rows: s.len,
        })
    }
    pub fn scroll(&mut self, delta: isize) {
        self.terminal.scroll_viewport_delta(delta);
    }
    pub fn follow_output(&mut self) {
        self.terminal.scroll_viewport_bottom();
    }
    pub fn mouse_tracking(&self) -> bool {
        self.terminal.mouse_tracking_enabled().unwrap_or(false)
    }
    pub fn mouse(&self, e: crossterm::event::MouseEvent, a: Rect) -> Result<()> {
        use crossterm::event::{KeyModifiers as M, MouseButton as B, MouseEventKind as K};
        let (action, button) = match e.kind {
            K::Down(b) => (ghostty::MOUSE_ACTION_PRESS, Some(b)),
            K::Up(b) => (ghostty::MOUSE_ACTION_RELEASE, Some(b)),
            K::Drag(b) => (ghostty::MOUSE_ACTION_MOTION, Some(b)),
            K::Moved => (ghostty::MOUSE_ACTION_MOTION, None),
            K::ScrollUp | K::ScrollDown | K::ScrollLeft | K::ScrollRight => {
                (ghostty::MOUSE_ACTION_PRESS, None)
            }
        };
        let mut encoder = ghostty::MouseEncoder::new()?;
        encoder.set_from_terminal(&self.terminal);
        // The retained Herdr cell-coordinate encoder uses one logical pixel per cell.
        // Pixel reporting needs actual pixel dimensions, unavailable in this TUI.
        if self.terminal.mode_get(ghostty::MODE_MOUSE_SGR_PIXELS).unwrap_or(false) {
            encoder.set_format(ghostty::MOUSE_FORMAT_SGR);
        }
        encoder.set_size(u32::from(a.width.max(1)), u32::from(a.height.max(1)), 1, 1);
        let mut event = ghostty::MouseEvent::new()?;
        event.set_action(action);
        let button = match e.kind {
            K::ScrollUp => Some(ghostty::MOUSE_BUTTON_WHEEL_UP),
            K::ScrollDown => Some(ghostty::MOUSE_BUTTON_WHEEL_DOWN),
            K::ScrollLeft => Some(ghostty::MOUSE_BUTTON_WHEEL_LEFT),
            K::ScrollRight => Some(ghostty::MOUSE_BUTTON_WHEEL_RIGHT),
            _ => button.map(|b| match b {
                B::Left => ghostty::MOUSE_BUTTON_LEFT,
                B::Right => ghostty::MOUSE_BUTTON_RIGHT,
                B::Middle => ghostty::MOUSE_BUTTON_MIDDLE,
            }),
        };
        if let Some(b) = button {
            event.set_button(b)
        }
        let mut mods = 0;
        for (m, g) in [
            (M::SHIFT, ghostty::MOD_SHIFT),
            (M::CONTROL, ghostty::MOD_CTRL),
            (M::ALT, ghostty::MOD_ALT),
            (M::SUPER, ghostty::MOD_SUPER),
        ] {
            if e.modifiers.contains(m) {
                mods |= g;
            }
        }
        event.set_mods(mods);
        event.set_position(
            f32::from(e.column.saturating_sub(a.x).min(a.width.saturating_sub(1))),
            f32::from(e.row.saturating_sub(a.y).min(a.height.saturating_sub(1))),
        );
        self.send(&encoder.encode(&event)?)
    }
    pub fn cwd(&self) -> Option<PathBuf> {
        #[cfg(windows)]
        if let Some(p) = self.cwd_report.latest().filter(|p| p.is_dir()) {
            return Some(p.to_path_buf());
        }
        self.child
            .process_id()
            .and_then(crate::cwd::process_cwd)
            .filter(|p| p.is_absolute() && p.is_dir())
    }
    pub fn send(&self, b: &[u8]) -> Result<()> {
        let mut w = self.writer.lock().map_err(|_| "PTY lock poisoned")?;
        w.write_all(b)?;
        w.flush()?;
        Ok(())
    }
    pub fn pump(&mut self) -> bool {
        for i in 0..64 {
            match self.rx.try_recv() {
                Ok(b) => {
                    #[cfg(windows)]
                    self.cwd_report.observe(&b);
                    self.terminal.write(&b);
                    self.damage = true;
                    if i == 63 {
                        if let Some(w) = &self.wake {
                            crate::events::notify(w);
                        }
                    }
                }
                Err(_) => break,
            }
        }
        self.child.try_wait().ok().flatten().is_some()
    }
    pub fn take_damage(&mut self) -> bool {
        std::mem::take(&mut self.damage)
    }
    pub fn saved_cwd(&mut self) -> PathBuf {
        if let Some(p) = self.cwd() {
            self.initial_cwd = p;
        }
        self.initial_cwd.clone()
    }
    pub fn resize(&mut self, a: Rect) -> Result<()> {
        let (w, h) = (a.width.max(1), a.height.max(1));
        let (cw, ch) = cell_size();
        if self.size != (w, h, cw, ch) {
            self.terminal.resize(w, h, cw, ch)?;
            self.master
                .resize(PtySize {
                    rows: h,
                    cols: w,
                    pixel_width: (u32::from(w) * cw).min(u32::from(u16::MAX)) as u16,
                    pixel_height: (u32::from(h) * ch).min(u32::from(u16::MAX)) as u16,
                })
                .map_err(|e| e.to_string())?;
            self.size = (w, h, cw, ch)
        }
        Ok(())
    }
    pub fn draw(&mut self, f: &mut Frame, a: Rect, focus: bool) -> Result<Option<(u16, u16)>> {
        if a.width == 0 || a.height == 0 {
            return Ok(None);
        }
        self.render.update(&self.terminal)?;
        let cursor = self.render.cursor()?;
        let mut rows = RowIterator::new()?;
        let mut cells = RowCells::new()?;
        let mut iter = self.render.populate_row_iterator(&mut rows)?;
        let mut y = 0;
        while y < a.height && iter.next() {
            let mut row = iter.populate_cells(&mut cells)?;
            let mut x = 0;
            while x < a.width && row.next() {
                let data = row.basic_data()?;
                if !matches!(data.wide, CellWide::SpacerTail) {
                    let mut symbol = row.grapheme_text()?;
                    if symbol.is_empty()
                        || symbol.chars().next().map(u32::from)
                            == Some(ghostty::KITTY_UNICODE_PLACEHOLDER)
                        || data.style.invisible
                        || data.wide == CellWide::SpacerHead
                    {
                        symbol = " ".into()
                    }
                    let fg = data.style.fg_color.or(row.fg_color()?.map(CellColor::Rgb));
                    let bg = data
                        .style
                        .bg_color
                        .or(row.content_bg_color()?)
                        .or(row.bg_color()?.map(CellColor::Rgb));
                    let mut st = Style::default().fg(color(fg)).bg(color(bg));
                    for (on, m) in [
                        (data.style.bold, Modifier::BOLD),
                        (data.style.italic, Modifier::ITALIC),
                        (data.style.faint, Modifier::DIM),
                        (data.style.inverse, Modifier::REVERSED),
                        (data.style.underlined, Modifier::UNDERLINED),
                        (data.style.strikethrough, Modifier::CROSSED_OUT),
                        (data.style.blink, Modifier::SLOW_BLINK),
                    ] {
                        if on {
                            st = st.add_modifier(m)
                        }
                    }
                    if let Some(c) = f.buffer_mut().cell_mut((a.x + x, a.y + y)) {
                        c.set_symbol(&symbol).set_style(st);
                    }
                }
                x += 1;
            }
            y += 1;
        }
        let position = cursor
            .viewport
            .filter(|c| focus && c.x < a.width && c.y < a.height)
            .map(|c| (a.x + c.x, a.y + c.y));
        if cursor.visible {
            if let Some(position) = position {
                f.set_cursor_position(position);
            }
        }
        Ok(if cursor.visible { None } else { position })
    }
}
pub fn cell_size() -> (u32, u32) {
    // shortcut: terminals without pixel geometry use 8x16 cells; replace with an active size query when available.
    crossterm::terminal::window_size()
        .ok()
        .and_then(|s| {
            let (w, h) = (
                u32::from(s.width).checked_div(u32::from(s.columns))?,
                u32::from(s.height).checked_div(u32::from(s.rows))?,
            );
            (w > 0 && h > 0).then_some((w, h))
        })
        .unwrap_or((8, 16))
}
fn color(c: Option<CellColor>) -> Color {
    match c {
        Some(CellColor::Palette(i)) => Color::Indexed(i),
        Some(CellColor::Rgb(c)) => Color::Rgb(c.r, c.g, c.b),
        None => Color::Reset,
    }
}
impl Drop for Pane {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            crate::process::cleanup_session(pid);
        }
        #[cfg(windows)]
        {
            if let Some(job) = self.job.take() {
                drop(job)
            } else if self.child.try_wait().ok().flatten().is_none() {
                if let Some(pid) = self.pid {
                    crate::process::fallback_tree(pid);
                }
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
const WINDOWS_POWERSHELL_SHELL_INTEGRATION_COMMAND: &str = r"if ($null -eq $global:__TsplitOriginalPrompt) { $global:__TsplitOriginalPrompt = $function:prompt; function global:prompt { $out = @(& $global:__TsplitOriginalPrompt) -join ' '; $loc = $ExecutionContext.SessionState.Path.CurrentLocation; if ($loc.Provider.Name -eq 'FileSystem') { try { [Environment]::CurrentDirectory = $loc.ProviderPath } catch {}; $esc = [string][char]27; $out += $esc + ']9;9;' + $loc.ProviderPath + $esc + '\' }; $out } }";
#[cfg(windows)]
fn configure_windows_shell(cmd: &mut CommandBuilder) {
    let name = cmd
        .get_argv()
        .first()
        .map(|p| p.to_string_lossy().rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(name.as_str(), "pwsh" | "pwsh.exe" | "powershell" | "powershell.exe") {
        cmd.args(["-NoExit", "-Command", WINDOWS_POWERSHELL_SHELL_INTEGRATION_COMMAND]);
    } else if name.is_empty() || matches!(name.as_str(), "cmd" | "cmd.exe") {
        // CMD expands $P to the current drive/path and $E to ESC at every prompt.
        cmd.env("PROMPT", "$E]9;9;$P$E\\$P$G");
    }
}
fn default_shell() -> CommandBuilder {
    #[cfg(windows)]
    {
        if let Some(path) = find_powershell() {
            return CommandBuilder::new(path);
        }
        CommandBuilder::new_default_prog()
    }
    #[cfg(not(windows))]
    {
        CommandBuilder::new(unix_shell())
    }
}
#[cfg(windows)]
fn find_powershell() -> Option<PathBuf> {
    let dirs: Vec<_> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for name in ["pwsh.exe", "powershell.exe"] {
        for dir in &dirs {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
        let fallback = if name == "pwsh.exe" {
            std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("PowerShell/7/pwsh.exe"))
        } else {
            std::env::var_os("SystemRoot")
                .map(|p| PathBuf::from(p).join("System32/WindowsPowerShell/v1.0/powershell.exe"))
        };
        if let Some(p) = fallback.filter(|p| p.is_file()) {
            return Some(p);
        }
    }
    None
}
#[cfg(unix)]
fn unix_shell() -> std::ffi::OsString {
    use std::os::unix::ffi::OsStrExt;
    if let Some(s) = std::env::var_os("SHELL").filter(|s| !s.is_empty()) {
        return s;
    }
    let mut pwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut buf = vec![0u8; 65536];
    let mut result = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            pwd.as_mut_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        )
    };
    if rc == 0 && !result.is_null() {
        let p = unsafe { pwd.assume_init() };
        if !p.pw_shell.is_null() {
            let s = unsafe { std::ffi::CStr::from_ptr(p.pw_shell) };
            if !s.to_bytes().is_empty() {
                return std::ffi::OsStr::from_bytes(s.to_bytes()).to_os_string();
            }
        }
    }
    "/bin/sh".into()
}

#[cfg(test)]
#[path = "../tests/terminal.rs"]
mod tests;

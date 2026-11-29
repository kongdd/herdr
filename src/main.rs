#![allow(dead_code)]
use ghostty_vt as ghostty;
mod border_pixels;
mod config;
mod cwd;
mod events;
mod graphics;
mod input;
mod interaction;
mod layout;
mod process;
mod selection;
mod state;
mod terminal;
use config::{Action, Keys, SplitCwd};
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use layout::{NavDirection, PaneId, TileLayout};
use ratatui::{
    backend::CrosstermBackend,
    buffer::Buffer,
    layout::{Direction, Rect},
    style::{Color, Style},
    widgets::{Block, Borders, Clear, Paragraph},
    Terminal,
};
use std::{collections::HashMap, io, time::Duration};
use terminal::Pane;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct GraphicsGuard(graphics::Graphics);
impl Drop for GraphicsGuard {
    fn drop(&mut self) {
        let _ = self.0.clear(&mut io::stdout());
    }
}
struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = disable_raw_mode();
    }
}
fn inner(a: Rect) -> Rect {
    Rect::new(
        a.x.saturating_add(1),
        a.y.saturating_add(1),
        a.width.saturating_sub(2),
        a.height.saturating_sub(2),
    )
}
fn pane_inner(a: Rect, area: Rect) -> Rect {
    let left = u16::from(a.x > area.x && a.width > 0);
    let top = u16::from(a.y > area.y && a.height > 0);
    Rect::new(a.x + left, a.y + top, a.width - left, a.height - top)
}
fn contains(a: Rect, x: u16, y: u16) -> bool {
    x >= a.x && y >= a.y && x < a.right() && y < a.bottom()
}
/// Arms of a border cell that lie on the focused pane's perimeter.
/// A junction cell can contain both focused and unfocused arms.
fn focused_arms(p: Rect, x: u16, y: u16) -> u8 {
    if p.is_empty() {
        return 0;
    }
    let horizontal = y == p.y || y == p.bottom();
    let vertical = x == p.x || x == p.right();
    u8::from(horizontal && p.x < x && x <= p.right())
        | (u8::from(horizontal && p.x <= x && x < p.right()) << 1)
        | (u8::from(vertical && p.y < y && y <= p.bottom()) << 2)
        | (u8::from(vertical && p.y <= y && y < p.bottom()) << 3)
}
/// Box-drawing glyph per arm bitmask: left, right, up, down.
const ARMS: [&str; 16] =
    [" ", "─", "─", "─", "│", "┘", "└", "┴", "│", "┐", "┌", "┬", "│", "┤", "├", "┼"];

fn draw_borders(buf: &mut Buffer, splits: &[layout::SplitBorder], focused: Option<Rect>) {
    draw_borders_with_pixels(buf, splits, focused, None, None);
}

fn draw_borders_with_pixels(
    buf: &mut Buffer,
    splits: &[layout::SplitBorder],
    focused: Option<Rect>,
    mut pixels: Option<&mut Vec<border_pixels::BorderCell>>,
    overlay: Option<Rect>,
) {
    let area = *buf.area();
    let width = area.width as usize;
    let mut lines = vec![false; width * area.height as usize];
    for s in splits {
        let line = match s.direction {
            Direction::Horizontal => Rect::new(s.pos, s.area.y, 1, s.area.height),
            Direction::Vertical => Rect::new(s.area.x, s.pos, s.area.width, 1),
        }
        .intersection(area);
        for y in line.y..line.bottom() {
            for x in line.x..line.right() {
                lines[(y - area.y) as usize * width + (x - area.x) as usize] = true;
            }
        }
    }
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let at = |x: u16, y: u16| {
                contains(area, x, y) && lines[(y - area.y) as usize * width + (x - area.x) as usize]
            };
            if !at(x, y) {
                continue;
            }
            let arms = u8::from(at(x.wrapping_sub(1), y))
                | u8::from(at(x + 1, y)) << 1
                | u8::from(at(x, y.wrapping_sub(1))) << 2
                | u8::from(at(x, y + 1)) << 3;
            // A terminal glyph has only one foreground color. Keep mixed
            // junctions neutral rather than highlighting an unrelated arm.
            let active = focused.map_or(0, |p| arms & focused_arms(p, x, y));
            let green = arms != 0 && active == arms;
            if arms != 0 && !overlay.is_some_and(|a| contains(a, x, y)) {
                if let Some(cells) = pixels.as_mut() {
                    cells.push(border_pixels::BorderCell { x, y, arms, active });
                    if let Some(c) = buf.cell_mut((x, y)) {
                        c.set_symbol(" ").set_fg(Color::Reset);
                    }
                    continue;
                }
            }
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_symbol(ARMS[arms as usize]).set_fg(if green {
                    Color::Green
                } else {
                    Color::Gray
                });
            }
        }
    }
}
fn visible_panes(layout: &TileLayout, area: Rect, zoom: bool) -> Vec<layout::PaneInfo> {
    let mut rects = layout.panes(area);
    if zoom {
        rects.retain(|p| p.id == layout.focused());
        if let Some(p) = rects.first_mut() {
            p.rect = area;
        }
    }
    for p in &mut rects {
        p.inner_rect = pane_inner(p.rect, area);
    }
    rects
}
#[cfg(test)]
#[test]
fn pane_content_reserves_only_internal_edges() {
    let area = Rect::new(0, 0, 100, 40);
    assert_eq!(pane_inner(area, area), area);
    assert_eq!(pane_inner(Rect::new(50, 20, 50, 20), area), Rect::new(51, 21, 49, 19));
    assert_eq!(pane_inner(Rect::new(50, 20, 0, 0), area), Rect::new(50, 20, 0, 0));
}
#[cfg(test)]
#[test]
fn focused_border_is_limited_to_pane_edge() {
    let (mut l, left) = TileLayout::new();
    l.split_focused(Direction::Horizontal);
    l.focus_pane(left);
    let bottom = l.split_focused(Direction::Vertical);
    let area = Rect::new(0, 0, 100, 40);
    assert_eq!(l.focused(), bottom);
    let buf = render_borders(&l, area);
    let at = |x, y| (buf[(x, y)].symbol().to_owned(), buf[(x, y)].fg);
    assert_eq!(at(50, 20), ("┤".to_owned(), Color::Gray));
    assert_eq!(at(50, 21), ("│".to_owned(), Color::Green));
    assert_eq!(at(49, 20), ("─".to_owned(), Color::Green));
    assert_eq!(at(50, 19), ("│".to_owned(), Color::Gray));
    assert_eq!(at(51, 20), (" ".to_owned(), Color::Reset));
}
#[cfg(test)]
#[test]
fn zoom_preserves_layout() {
    let (mut l, _) = TileLayout::new();
    l.split_focused(Direction::Horizontal);
    l.split_focused(Direction::Vertical);
    let area = Rect::new(0, 0, 100, 40);
    let old: Vec<_> = l.panes(area).into_iter().map(|p| (p.id, p.rect)).collect();
    let z = visible_panes(&l, area, true);
    assert_eq!(z.len(), 1);
    assert_eq!(z[0].rect, area);
    assert_eq!(z[0].id, l.focused());
    assert_eq!(
        visible_panes(&l, area, false).into_iter().map(|p| (p.id, p.rect)).collect::<Vec<_>>(),
        old
    );
}
fn menu_line(label: &str, shortcut: &str) -> String {
    format!("{label:<17}{shortcut}")
}
#[cfg(test)]
#[test]
fn menu_shortcuts_share_start_column() {
    for (label, shortcut) in [
        ("Split Right", "Alt+Right"),
        ("Split Down", "Ctrl+Down"),
        ("Close Pane", "Alt+Shift+W"),
        ("Quit tsplit", "Prefix+Q"),
    ] {
        let line = menu_line(label, shortcut);
        assert_eq!(line.find(shortcut), Some(17));
        assert_eq!(line[..17].trim_end(), label);
    }
}
struct Menu {
    x: u16,
    y: u16,
    selected: usize,
}
impl Menu {
    fn rect(&self, a: Rect) -> Rect {
        let w = 38.min(a.width);
        let h = 8.min(a.height);
        Rect::new(
            self.x.min(a.right().saturating_sub(w)),
            self.y.min(a.bottom().saturating_sub(h)),
            w,
            h,
        )
    }
}
fn split(
    layout: &mut TileLayout,
    panes: &mut HashMap<PaneId, Pane>,
    area: Rect,
    d: Direction,
    mode: SplitCwd,
    startup: &std::path::Path,
    shell: Option<&str>,
    wake: &events::Wake,
) -> Result<()> {
    let focused = layout.focused();
    if let Some((rs, index)) = layout.panes_after_split(area, focused, d, 0.5) {
        if rs.iter().all(|r| r.rect.width >= 6 && r.rect.height >= 4) {
            let cwd = match mode {
                SplitCwd::Current => panes[&focused].cwd().unwrap_or_else(|| startup.to_path_buf()),
                SplitCwd::Startup => startup.to_path_buf(),
            };
            let pane = Pane::new_with_wake(
                pane_inner(rs[index].rect, area),
                &cwd,
                shell,
                Some(wake.clone()),
            )?;
            if let Some(id) = layout.split_pane(focused, d, 0.5) {
                panes.insert(id, pane);
                layout.focus_pane(id);
            }
        }
    }
    Ok(())
}

fn save_layout(
    store: &mut Option<state::Store>,
    layout: &TileLayout,
    panes: &mut HashMap<PaneId, Pane>,
) {
    if let Some(store) = store {
        let snapshot = state::Snapshot::capture(layout, |id| {
            panes.get_mut(&id).expect("layout pane exists").saved_cwd()
        });
        let _ = store.save(&snapshot);
    }
}
fn main() -> Result<()> {
    let keys = Keys::load()?;
    let startup = std::env::current_dir()?;
    let mut fresh = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--fresh" => fresh = true,
            "--help" | "-h" => {
                println!("Usage: tsplit [--fresh]");
                return Ok(());
            }
            _ => return Err(format!("unknown argument: {arg}").into()),
        }
    }
    #[cfg(unix)]
    let shutdown = {
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        for sig in
            [signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP, signal_hook::consts::SIGINT]
        {
            signal_hook::flag::register(sig, flag.clone())?;
        }
        flag
    };
    let mut store = if keys.remember_layout { state::Store::new(&startup) } else { None };
    let restored = if fresh {
        None
    } else {
        store.as_mut().and_then(|s| s.load()).and_then(|s| s.restore(&startup))
    };
    enable_raw_mode()?;
    let _restore = Restore;
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste, EnableMouseCapture)?;
    let mut ui = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut graphics = GraphicsGuard(graphics::Graphics::default());
    let mut pixel_borders = border_pixels::enabled().then(border_pixels::PixelBorders::default);
    let (wake_tx, wake_rx) = std::sync::mpsc::sync_channel(1);
    let input = events::Input::start(wake_tx.clone());
    let (mut layout, paths) = restored.unwrap_or_else(|| {
        let (l, id) = TileLayout::new();
        (l, HashMap::from([(id, startup.clone())]))
    });
    let s = ui.size()?;
    let mut panes = HashMap::new();
    for p in layout.panes(Rect::new(0, 0, s.width, s.height)) {
        let cwd = paths.get(&p.id).unwrap_or(&startup);
        panes.insert(
            p.id,
            Pane::new_with_wake(
                pane_inner(p.rect, Rect::new(0, 0, s.width, s.height)),
                cwd,
                keys.shell.as_deref(),
                Some(wake_tx.clone()),
            )?,
        );
    }
    let mut dirty = true;
    let mut last_size = None;
    let mut last_save = std::time::Instant::now();
    let mut checkpoint_pending = true;
    let mut prefix = false;
    let mut menu: Option<Menu> = None;
    let mut zoom = false;
    let mut selection: Option<selection::Selection> = None;
    let mut border_drag: Option<interaction::BorderDrag> = None;
    let mut last_border: Option<(Vec<bool>, std::time::Instant)> = None;
    let mut app_mouse: Option<PaneId> = None;
    loop {
        #[cfg(unix)]
        if shutdown.load(std::sync::atomic::Ordering::Relaxed) {
            save_layout(&mut store, &layout, &mut panes);
            return Ok(());
        }
        let s = ui.size()?;
        let area = Rect::new(0, 0, s.width, s.height);
        if last_size != Some(area) {
            dirty = true;
            last_size = Some(area);
        }
        let dead: Vec<_> = panes
            .iter_mut()
            .filter_map(|(id, p)| {
                let dead = p.pump();
                let damaged = p.take_damage();
                checkpoint_pending |= damaged;
                if damaged && (!zoom || *id == layout.focused()) {
                    dirty = true
                }
                dead.then_some(*id)
            })
            .collect();
        if checkpoint_pending && last_save.elapsed() >= Duration::from_secs(2) {
            save_layout(&mut store, &layout, &mut panes);
            last_save = std::time::Instant::now();
            checkpoint_pending = false;
        }
        if dead.len() == panes.len() {
            save_layout(&mut store, &layout, &mut panes);
            return Ok(());
        }
        for id in dead {
            dirty = true;
            checkpoint_pending = true;
            if panes.len() == 1 {
                save_layout(&mut store, &layout, &mut panes);
                return Ok(());
            }
            layout.close_pane(id);
            panes.remove(&id);
            menu = None;
            zoom = false;
            selection = None;
            border_drag = None;
            app_mouse = None;
        }
        let rects = visible_panes(&layout, area, zoom);
        for p in &rects {
            panes.get_mut(&p.id).unwrap().resize(p.inner_rect)?;
        }
        if dirty {
            let mut err = None;
            let mut hidden_cursor = None;
            let mut border_cells = Vec::new();
            let overlay = menu.as_ref().map(|m| m.rect(area));
            ui.draw(|f| {
                for p in &rects {
                    if p.rect.width == 0 || p.rect.height == 0 {
                        continue;
                    }
                    match panes.get_mut(&p.id).unwrap().draw(
                        f,
                        p.inner_rect,
                        p.is_focused && menu.is_none(),
                    ) {
                        Ok(Some(pos)) => hidden_cursor = Some(pos),
                        Ok(None) => {}
                        Err(e) => err = Some(e),
                    }
                    if let Some(s) = selection.as_ref().filter(|s| s.pane_id == p.id) {
                        for a in s.visible_rects(p.inner_rect, panes[&p.id].scroll_metrics()) {
                            for y in a.y..a.bottom() {
                                for x in a.x..a.right() {
                                    if let Some(c) = f.buffer_mut().cell_mut((x, y)) {
                                        c.set_style(
                                            Style::default().fg(Color::Black).bg(Color::LightBlue),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if !zoom {
                    let splits = layout.splits(area);
                    draw_borders_with_pixels(
                        f.buffer_mut(),
                        &splits,
                        rects.iter().find(|p| p.is_focused).map(|p| p.rect),
                        pixel_borders.is_some().then_some(&mut border_cells),
                        overlay,
                    );
                }
                if let Some(m) = &menu {
                    let a = m.rect(area);
                    f.render_widget(Clear, a);
                    f.render_widget(Block::default().title(" Split ").borders(Borders::ALL), a);
                    let b = inner(a);
                    for (i, (label, action)) in [
                        ("Split Right", Action::Right),
                        ("Split Down", Action::Down),
                        (if zoom { "Restore Pane" } else { "Maximize Pane" }, Action::Zoom),
                        ("Equalize Panes", Action::Equalize),
                        ("Close Pane", Action::Close),
                        ("Quit tsplit", Action::Quit),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if i >= b.height as usize {
                            break;
                        }
                        let style = if m.selected == i {
                            Style::default().fg(Color::Black).bg(Color::White)
                        } else {
                            Style::default()
                        };
                        f.render_widget(
                            Paragraph::new(menu_line(label, &keys.label(action))).style(style),
                            Rect::new(b.x, b.y + i as u16, b.width, 1),
                        );
                    }
                }
            })?;
            if let Some(e) = err {
                return Err(e);
            }
            let images = rects
                .iter()
                .map(|p| {
                    Ok((
                        p.inner_rect,
                        panes[&p.id].terminal.kitty_image_placements_with_data_filter(|d| {
                            graphics.0.needs_data(p.inner_rect, d)
                        })?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            graphics.0.render(
                &mut io::stdout(),
                images,
                menu.as_ref().map(|m| m.rect(area)),
                terminal::cell_size(),
            )?;
            if let Some(borders) = pixel_borders.as_mut() {
                borders.render(&mut io::stdout(), area, terminal::cell_size(), border_cells)?;
            }
            if let Some((x, y)) = hidden_cursor {
                execute!(io::stdout(), crossterm::cursor::MoveTo(x, y))?;
            }
            dirty = false;
        }
        let Some(ev) = input.next(&wake_rx)? else { continue };
        if !matches!(&ev,Event::Mouse(e) if e.kind==MouseEventKind::Moved) {
            dirty = true;
            checkpoint_pending = true;
        }
        if let Some(m) = menu.as_mut() {
            let mut chosen = None;
            let mut close = false;
            match ev {
                Event::Key(k) if k.kind != KeyEventKind::Release => match k.code {
                    KeyCode::Up => m.selected = (m.selected + 5) % 6,
                    KeyCode::Down | KeyCode::Tab => m.selected = (m.selected + 1) % 6,
                    KeyCode::Enter => chosen = Some(m.selected),
                    KeyCode::Esc => close = true,
                    _ => {}
                },
                Event::Mouse(e) if matches!(e.kind, MouseEventKind::Down(_)) => {
                    let a = inner(m.rect(area));
                    if contains(a, e.column, e.row)
                        && e.kind == MouseEventKind::Down(MouseButton::Left)
                    {
                        chosen = Some((e.row - a.y) as usize)
                    } else {
                        close = true
                    }
                }
                _ => {}
            }
            if let Some(i) = chosen {
                menu = None;
                match i {
                    0 | 1 => {
                        zoom = false;
                        selection = None;
                        split(
                            &mut layout,
                            &mut panes,
                            area,
                            if i == 0 { Direction::Horizontal } else { Direction::Vertical },
                            keys.split_cwd,
                            &startup,
                            keys.shell.as_deref(),
                            &wake_tx,
                        )?;
                    }
                    2 => {
                        zoom = !zoom;
                        selection = None;
                    }
                    3 => {
                        zoom = false;
                        selection = None;
                        interaction::equalize(&mut layout, area);
                    }
                    4 => {
                        if panes.len() == 1 {
                            save_layout(&mut store, &layout, &mut panes);
                            return Ok(());
                        }
                        let focused = layout.focused();
                        layout.close_pane(focused);
                        panes.remove(&focused);
                        zoom = false;
                        selection = None;
                    }
                    5 => {
                        save_layout(&mut store, &layout, &mut panes);
                        return Ok(());
                    }
                    _ => {}
                }
            } else if close {
                menu = None
            }
            continue;
        }
        match ev {
            Event::Mouse(e) => {
                use crossterm::event::KeyModifiers;
                let hit = rects.iter().find(|p| contains(p.rect, e.column, e.row));
                let content = hit.filter(|p| contains(p.inner_rect, e.column, e.row));
                match e.kind {
                    MouseEventKind::Down(MouseButton::Right) => {
                        if let Some(p) = hit {
                            layout.focus_pane(p.id);
                            menu = Some(Menu { x: e.column, y: e.row, selected: 0 });
                            prefix = false;
                            selection = None;
                            border_drag = None;
                            app_mouse = None;
                        }
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        selection = None;
                        app_mouse = None;
                        border_drag = None;
                        if !zoom {
                            if let Some(d) =
                                interaction::BorderDrag::start(&layout, area, e.column, e.row)
                            {
                                let now = std::time::Instant::now();
                                if last_border.as_ref().is_some_and(|(path, at)| {
                                    path.as_slice() == d.path()
                                        && now.duration_since(*at) < Duration::from_millis(350)
                                }) {
                                    d.reset(&mut layout, area);
                                    last_border = None;
                                } else {
                                    last_border = Some((d.path().to_vec(), now));
                                    border_drag = Some(d);
                                }
                                continue;
                            }
                        }
                        last_border = None;
                        if let Some(p) = hit {
                            layout.focus_pane(p.id);
                        }
                        if let Some(p) = content {
                            let a = p.inner_rect;
                            let pane = &panes[&p.id];
                            if pane.mouse_tracking() && !e.modifiers.contains(KeyModifiers::SHIFT) {
                                pane.mouse(e, a)?;
                                app_mouse = Some(p.id);
                            } else {
                                selection = Some(selection::Selection::anchor(
                                    p.id,
                                    e.row - a.y,
                                    e.column - a.x,
                                    pane.scroll_metrics(),
                                ));
                            }
                        }
                    }
                    MouseEventKind::Drag(MouseButton::Left) => {
                        if let Some(d) = &border_drag {
                            d.update(&mut layout, area, e.column, e.row);
                            last_border = None;
                        } else if let Some(id) = app_mouse {
                            if let Some(p) = rects.iter().find(|p| p.id == id) {
                                panes[&id].mouse(e, p.inner_rect)?;
                            }
                        } else if let Some(s) = selection.as_mut().filter(|s| s.is_in_progress()) {
                            if let Some(p) = rects.iter().find(|p| p.id == s.pane_id) {
                                let a = p.inner_rect;
                                s.drag(e.column, e.row, a, panes[&p.id].scroll_metrics());
                            }
                        }
                    }
                    MouseEventKind::Up(MouseButton::Left) => {
                        if let Some(d) = border_drag.take() {
                            d.update(&mut layout, area, e.column, e.row);
                        } else if let Some(id) = app_mouse.take() {
                            if let Some(p) = rects.iter().find(|p| p.id == id) {
                                panes[&id].mouse(e, p.inner_rect)?;
                            }
                        } else if let Some(s) = selection.as_mut() {
                            if let Some(p) = rects.iter().find(|p| p.id == s.pane_id) {
                                s.drag(
                                    e.column,
                                    e.row,
                                    p.inner_rect,
                                    panes[&p.id].scroll_metrics(),
                                );
                            }
                            if s.finish() {
                                let ((r1, c1), (r2, c2)) = s.ordered_cells();
                                if let Some(p) = panes.get(&s.pane_id) {
                                    if let Ok(text) =
                                        p.terminal.read_text_screen((c1, r1), (c2, r2), false)
                                    {
                                        selection::copy_text(&text);
                                    }
                                }
                            } else {
                                selection = None;
                            }
                        }
                    }
                    MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                        if let Some(p) = content {
                            let pane = panes.get_mut(&p.id).unwrap();
                            if pane.mouse_tracking() && !e.modifiers.contains(KeyModifiers::SHIFT) {
                                pane.mouse(e, p.inner_rect)?;
                            } else {
                                pane.scroll(if e.kind == MouseEventKind::ScrollUp {
                                    -3
                                } else {
                                    3
                                });
                            }
                        }
                    }
                    _ => {
                        if let Some(p) = content {
                            let pane = &panes[&p.id];
                            if pane.mouse_tracking() {
                                pane.mouse(e, p.inner_rect)?;
                            }
                        }
                    }
                }
            }
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                border_drag = None;
                last_border = None;
                app_mouse = None;
                let focused = layout.focused();
                if !prefix && keys.is_prefix(k) {
                    prefix = true;
                    continue;
                }
                let action = keys.action(prefix, k);
                let was_prefix = std::mem::take(&mut prefix);
                if let Some(a) = action {
                    match a {
                        Action::Right | Action::Down => {
                            zoom = false;
                            selection = None;
                            split(
                                &mut layout,
                                &mut panes,
                                area,
                                if a == Action::Right {
                                    Direction::Horizontal
                                } else {
                                    Direction::Vertical
                                },
                                keys.split_cwd,
                                &startup,
                                keys.shell.as_deref(),
                                &wake_tx,
                            )?;
                        }
                        Action::Zoom => {
                            zoom = !zoom;
                            selection = None;
                        }
                        Action::Equalize => {
                            zoom = false;
                            selection = None;
                            interaction::equalize(&mut layout, area);
                        }
                        Action::Menu => {
                            if let Some(p) = rects.iter().find(|p| p.id == focused) {
                                menu = Some(Menu { x: p.rect.x + 1, y: p.rect.y + 1, selected: 0 });
                            }
                        }
                        Action::Quit => {
                            save_layout(&mut store, &layout, &mut panes);
                            return Ok(());
                        }
                        Action::Close => {
                            if panes.len() == 1 {
                                save_layout(&mut store, &layout, &mut panes);
                                return Ok(());
                            }
                            layout.close_pane(focused);
                            panes.remove(&focused);
                            zoom = false;
                            selection = None;
                        }
                        Action::FocusLeft
                        | Action::FocusRight
                        | Action::FocusUp
                        | Action::FocusDown => {
                            selection = None;
                            let rects = layout.panes(area);
                            let d = match a {
                                Action::FocusLeft => NavDirection::Left,
                                Action::FocusRight => NavDirection::Right,
                                Action::FocusUp => NavDirection::Up,
                                _ => NavDirection::Down,
                            };
                            if let Some(p) = rects.iter().find(|p| p.id == focused) {
                                if let Some(id) = layout::find_in_direction(p, d, &rects) {
                                    layout.focus_pane(id)
                                }
                            }
                        }
                        _ => {
                            zoom = false;
                            selection = None;
                            let d = match a {
                                Action::ResizeLeft => NavDirection::Left,
                                Action::ResizeRight => NavDirection::Right,
                                Action::ResizeUp => NavDirection::Up,
                                _ => NavDirection::Down,
                            };
                            let before = layout.splits(area);
                            layout.resize_focused(d, 0.05, area);
                            if layout
                                .panes(area)
                                .iter()
                                .any(|p| p.rect.width < 6 || p.rect.height < 4)
                            {
                                for s in before {
                                    layout.set_ratio_at(&s.path, s.ratio);
                                }
                            }
                        }
                    }
                } else if !was_prefix || keys.is_prefix(k) {
                    selection = None;
                    let p = panes.get_mut(&focused).unwrap();
                    p.follow_output();
                    p.send(&input::encode(&p.terminal, k))?;
                }
            }
            Event::Paste(s) => {
                prefix = false;
                selection = None;
                let p = panes.get_mut(&layout.focused()).unwrap();
                p.follow_output();
                if p.terminal.mode_get(ghostty::MODE_BRACKETED_PASTE).unwrap_or(false) {
                    p.send(b"\x1b[200~")?;
                    p.send(s.as_bytes())?;
                    p.send(b"\x1b[201~")?;
                } else {
                    p.send(s.as_bytes())?;
                }
            }
            _ => {}
        }
    }
}
#[cfg(test)]
fn dump_borders(l: &TileLayout, area: Rect) -> String {
    let splits = l.splits(area);
    let mut buf = Buffer::empty(area);
    let focused = l.panes(area).into_iter().find(|p| p.is_focused).map(|p| p.rect);
    draw_borders(&mut buf, &splits, focused);
    let mut out = String::new();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let c = &buf[(x, y)];
            out.push_str(c.symbol());
            out.push(if c.fg == Color::Green { 'G' } else { '.' });
        }
        out.push('\n');
    }
    out
}
#[cfg(test)]
fn render_borders(l: &TileLayout, area: Rect) -> Buffer {
    let mut buf = Buffer::empty(area);
    let focused = l.panes(area).into_iter().find(|p| p.is_focused).map(|p| p.rect);
    draw_borders(&mut buf, &l.splits(area), focused);
    buf
}
#[cfg(test)]
fn grid(buf: &Buffer, area: Rect) -> String {
    // Each cell renders as its glyph plus 'G' when the focused edge colours it.
    (area.y..area.bottom())
        .map(|y| {
            let row: String = (area.x..area.right())
                .map(|x| {
                    let c = &buf[(x, y)];
                    format!("{}{}", c.symbol(), if c.fg == Color::Green { 'G' } else { '.' })
                })
                .collect();
            format!("{row}\n")
        })
        .collect()
}
#[cfg(test)]
#[test]
fn mixed_junctions_keep_their_shape_without_highlight_bleed() {
    let area = Rect::new(0, 0, 12, 6);
    let mut layouts = Vec::new();
    let (mut quad, _) = TileLayout::new();
    quad.split_focused(Direction::Horizontal);
    quad.split_focused(Direction::Vertical);
    quad.focus_pane(quad.panes(area)[0].id);
    quad.split_focused(Direction::Vertical);
    layouts.push(quad);
    let (mut tee, _) = TileLayout::new();
    tee.split_focused(Direction::Horizontal);
    tee.split_focused(Direction::Vertical);
    layouts.push(tee);
    let expected = [
        [
            " . . . . . .│. . . . . .",
            " . . . . . .│. . . . . .",
            " . . . . . .│. . . . . .",
            "─G─G─G─G─G─G┼.─.─.─.─.─.",
            " . . . . . .│G . . . . .",
            " . . . . . .│G . . . . .",
        ],
        [
            " . . . . . .│. . . . . .",
            " . . . . . .│. . . . . .",
            " . . . . . .│. . . . . .",
            " . . . . . .├.─G─G─G─G─G",
            " . . . . . .│G . . . . .",
            " . . . . . .│G . . . . .",
        ],
    ]
    .map(|rows| rows.map(|r| format!("{r}\n")).concat());
    assert_eq!(
        layouts.iter().map(|l| grid(&render_borders(l, area), area)).collect::<Vec<_>>(),
        expected
    );
}

#[cfg(test)]
#[test]
fn junction_highlight_is_correct_for_every_focused_pane() {
    // Exercise both even and odd dimensions, including a nonzero buffer origin.
    for area in [Rect::new(0, 0, 12, 8), Rect::new(3, 2, 15, 9)] {
        for direction in [Direction::Horizontal, Direction::Vertical] {
            for children in [1_u8, 2, 3] {
                let (mut l, first) = TileLayout::new();
                let second = l.split_focused(direction);
                let perpendicular = match direction {
                    Direction::Horizontal => Direction::Vertical,
                    Direction::Vertical => Direction::Horizontal,
                };
                if children & 1 != 0 {
                    l.focus_pane(first);
                    l.split_focused(perpendicular);
                }
                if children & 2 != 0 {
                    l.focus_pane(second);
                    l.split_focused(perpendicular);
                }

                let pos = l.splits(area)[0].pos;
                let mid_x = area.x + area.width.div_ceil(2);
                let mid_y = area.y + area.height.div_ceil(2);
                let (x, y, glyph) = match (direction, children) {
                    (Direction::Horizontal, 1) => (pos, mid_y, "┤"),
                    (Direction::Horizontal, 2) => (pos, mid_y, "├"),
                    (Direction::Vertical, 1) => (mid_x, pos, "┴"),
                    (Direction::Vertical, 2) => (mid_x, pos, "┬"),
                    (Direction::Horizontal, _) => (pos, mid_y, "┼"),
                    (Direction::Vertical, _) => (mid_x, pos, "┼"),
                };

                for pane in l.panes(area) {
                    l.focus_pane(pane.id);
                    let buf = render_borders(&l, area);
                    assert_eq!(buf[(x, y)].symbol(), glyph);
                    assert_eq!(buf[(x, y)].fg, Color::Gray);

                    // The four neighboring cells retain their original
                    // geometry, and highlight only the focused pane's edges.
                    let p = pane.rect;
                    for (nx, ny, exists, on_edge, symbol) in [
                        (x - 1, y, glyph != "├",
                            (y == p.y || y == p.bottom()) && p.x < x && p.right() >= x, "─"),
                        (x + 1, y, glyph != "┤",
                            (y == p.y || y == p.bottom()) && p.x <= x && p.right() > x, "─"),
                        (x, y - 1, glyph != "┬",
                            (x == p.x || x == p.right()) && p.y < y && p.bottom() >= y, "│"),
                        (x, y + 1, glyph != "┴",
                            (x == p.x || x == p.right()) && p.y <= y && p.bottom() > y, "│"),
                    ] {
                        let c = &buf[(nx, ny)];
                        assert_eq!(c.symbol(), if exists { symbol } else { " " });
                        assert_eq!(c.fg, if !exists { Color::Reset } else if on_edge {
                            Color::Green
                        } else {
                            Color::Gray
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn straight_dividers_remain_green_on_both_sides() {
    let area = Rect::new(3, 2, 13, 9);
    for direction in [Direction::Horizontal, Direction::Vertical] {
        let (mut l, first) = TileLayout::new();
        let second = l.split_focused(direction);
        let pos = l.splits(area)[0].pos;
        for id in [first, second] {
            l.focus_pane(id);
            let buf = render_borders(&l, area);
            match direction {
                Direction::Horizontal => {
                    for y in area.y..area.bottom() {
                        assert_eq!(buf[(pos, y)].symbol(), "│");
                        assert_eq!(buf[(pos, y)].fg, Color::Green);
                    }
                }
                Direction::Vertical => {
                    for x in area.x..area.right() {
                        assert_eq!(buf[(x, pos)].symbol(), "─");
                        assert_eq!(buf[(x, pos)].fg, Color::Green);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn pixel_border_cells_exclude_menu_and_preserve_independent_arms() {
    let area = Rect::new(0, 0, 12, 8);
    let (mut l, left) = TileLayout::new();
    l.split_focused(Direction::Horizontal);
    l.split_focused(Direction::Vertical);
    l.focus_pane(left);
    l.split_focused(Direction::Vertical);
    let focus = l.panes(area).into_iter().find(|p| p.is_focused).map(|p| p.rect);
    let mut buf = Buffer::empty(area);
    let mut pixels = Vec::new();
    draw_borders_with_pixels(&mut buf, &l.splits(area), focus, Some(&mut pixels), None);
    let center = pixels.iter().find(|c| (c.x, c.y) == (6, 4)).unwrap();
    assert_eq!(center.arms, 15);
    assert_eq!(center.active, 9); // left and down, not up or right
    assert_eq!(buf[(6, 4)].symbol(), " ");
    pixels.clear();
    draw_borders_with_pixels(
        &mut buf, &l.splits(area), focus, Some(&mut pixels), Some(Rect::new(5, 3, 3, 3)),
    );
    assert!(!pixels.iter().any(|c| contains(Rect::new(5, 3, 3, 3), c.x, c.y)));
    assert_eq!(buf[(6, 4)].symbol(), "┼");
}

use super::*;

#[test]
fn pane_content_reserves_only_internal_edges() {
    let area = Rect::new(0, 0, 100, 40);
    assert_eq!(pane_inner(area, area), area);
    assert_eq!(pane_inner(Rect::new(50, 20, 50, 20), area), Rect::new(51, 21, 49, 19));
    assert_eq!(pane_inner(Rect::new(50, 20, 0, 0), area), Rect::new(50, 20, 0, 0));
}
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
fn render_borders(l: &TileLayout, area: Rect) -> Buffer {
    let mut buf = Buffer::empty(area);
    let focused = l.panes(area).into_iter().find(|p| p.is_focused).map(|p| p.rect);
    draw_borders(&mut buf, &l.splits(area), focused);
    buf
}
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
                        (
                            x - 1,
                            y,
                            glyph != "├",
                            (y == p.y || y == p.bottom()) && p.x < x && p.right() >= x,
                            "─",
                        ),
                        (
                            x + 1,
                            y,
                            glyph != "┤",
                            (y == p.y || y == p.bottom()) && p.x <= x && p.right() > x,
                            "─",
                        ),
                        (
                            x,
                            y - 1,
                            glyph != "┬",
                            (x == p.x || x == p.right()) && p.y < y && p.bottom() >= y,
                            "│",
                        ),
                        (
                            x,
                            y + 1,
                            glyph != "┴",
                            (x == p.x || x == p.right()) && p.y <= y && p.bottom() > y,
                            "│",
                        ),
                    ] {
                        let c = &buf[(nx, ny)];
                        assert_eq!(c.symbol(), if exists { symbol } else { " " });
                        assert_eq!(
                            c.fg,
                            if !exists {
                                Color::Reset
                            } else if on_edge {
                                Color::Green
                            } else {
                                Color::Gray
                            }
                        );
                    }
                }
            }
        }
    }
}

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
        &mut buf,
        &l.splits(area),
        focus,
        Some(&mut pixels),
        Some(Rect::new(5, 3, 3, 3)),
    );
    assert!(!pixels.iter().any(|c| contains(Rect::new(5, 3, 3, 3), c.x, c.y)));
    assert_eq!(buf[(6, 4)].symbol(), "┼");
}

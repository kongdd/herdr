//! Cell-aligned, two-color separators for Kitty-graphics-capable terminals.
//! The character renderer remains the fallback for unknown/legacy terminals.

use crate::graphics::Graphics;
use ghostty_vt::{KittyImageFormat, KittyImagePlacement, KittyPlacementRenderInfo};
use ratatui::layout::Rect;
use std::{
    collections::{hash_map::DefaultHasher, HashMap},
    hash::{Hash, Hasher},
    io::{self, Write},
};

const GREEN: [u8; 4] = [0, 160, 112, 255];
const GRAY: [u8; 4] = [176, 176, 176, 255];
const MAX_RUN: usize = 64;

pub fn enabled() -> bool {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    supported(
        &var("TSPLIT_PIXEL_BORDERS"),
        &var("TERM"),
        &var("TERM_PROGRAM"),
        !var("TMUX").is_empty() || !var("STY").is_empty(),
    )
}

fn supported(mode: &str, term: &str, program: &str, multiplexer: bool) -> bool {
    match mode {
        "0" => return false,
        "1" => return true,
        _ => {}
    }
    if multiplexer || term.starts_with("screen") || term.starts_with("tmux") || term == "dumb" {
        return false;
    }
    matches!(term, "xterm-kitty" | "xterm-ghostty")
        || program.eq_ignore_ascii_case("ghostty")
        || program.eq_ignore_ascii_case("wezterm")
        || program.eq_ignore_ascii_case("kitty")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorderCell {
    pub x: u16,
    pub y: u16,
    pub arms: u8,
    pub active: u8,
}

#[derive(PartialEq, Eq)]
struct Frame {
    area: Rect,
    size: (u32, u32),
    cells: Vec<BorderCell>,
}

pub struct PixelBorders {
    graphics: Graphics,
    previous: Option<Frame>,
}

impl Default for PixelBorders {
    fn default() -> Self {
        Self { graphics: Graphics::cell_aligned(), previous: None }
    }
}

impl Drop for PixelBorders {
    fn drop(&mut self) {
        let _ = self.graphics.clear(&mut io::stdout());
    }
}

impl PixelBorders {
    pub fn render(
        &mut self,
        out: &mut impl Write,
        area: Rect,
        size: (u32, u32),
        cells: Vec<BorderCell>,
    ) -> io::Result<()> {
        // Bound allocations for malformed pixel geometry; explicit c/r
        // placement scales the source to the actual terminal cell span.
        let size = (size.0.clamp(4, 64), size.1.clamp(4, 128));
        let frame = Frame { area, size, cells };
        if self.previous.as_ref() == Some(&frame) {
            return Ok(());
        }
        if self.previous.as_ref().is_some_and(|p| p.area != area || p.size != size) {
            self.graphics.clear(out)?;
        }
        self.graphics.render(out, images(&frame.cells, size), None, size)?;
        self.previous = Some(frame);
        Ok(())
    }
}

// Straight separators are batched into runs, not a placement per cell.
// Junctions occupy their own cell, preventing one line from overdrawing another.
fn axis(c: BorderCell) -> u8 {
    if c.arms & 12 == 0 { 1 } else if c.arms & 3 == 0 { 2 } else { 0 }
}

fn images(cells: &[BorderCell], size: (u32, u32)) -> Vec<(Rect, Vec<KittyImagePlacement>)> {
    let mut remaining: HashMap<_, _> = cells.iter().map(|c| ((c.x, c.y), *c)).collect();
    let mut result = Vec::new();
    for first in cells {
        let Some(first) = remaining.remove(&(first.x, first.y)) else { continue };
        let direction = axis(first);
        let mut run = vec![first];
        while direction != 0 && run.len() < MAX_RUN {
            let last = run.last().unwrap();
            let next = if direction == 1 {
                (last.x.saturating_add(1), last.y)
            } else {
                (last.x, last.y.saturating_add(1))
            };
            if remaining.get(&next).is_none_or(|c| axis(*c) != direction) {
                break;
            }
            run.push(remaining.remove(&next).unwrap());
        }
        let cols = if direction == 1 { run.len() as u16 } else { 1 };
        let rows = if direction == 2 { run.len() as u16 } else { 1 };
        let area = Rect::new(first.x, first.y, cols, rows);
        let (w, h) = (u32::from(cols) * size.0, u32::from(rows) * size.1);
        let mut data = vec![0; (w * h * 4) as usize];
        for c in run {
            let ox = u32::from(c.x - area.x) * size.0;
            let oy = u32::from(c.y - area.y) * size.1;
            raster(c, size, |x, y, rgba| {
                let i = (((oy + y) * w + ox + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&rgba);
            });
        }
        let mut hasher = DefaultHasher::new();
        data.hash(&mut hasher);
        let p = KittyImagePlacement {
            image_id: 1,
            placement_id: 1,
            z: 1,
            x_offset: 0,
            y_offset: 0,
            image_width: w,
            image_height: h,
            format: KittyImageFormat::Rgba,
            data_len: data.len(),
            data_fingerprint: hasher.finish(),
            data,
            source_file: None,
            render: KittyPlacementRenderInfo {
                pixel_width: w,
                pixel_height: h,
                grid_cols: u32::from(cols),
                grid_rows: u32::from(rows),
                viewport_col: 0,
                viewport_row: 0,
                source_x: 0,
                source_y: 0,
                source_width: w,
                source_height: h,
            },
        };
        result.push((area, vec![p]));
    }
    result
}

fn raster(mut c: BorderCell, (w, h): (u32, u32), mut put: impl FnMut(u32, u32, [u8; 4])) {
    // The legacy endpoint glyphs extend to the viewport edge. Match them.
    if c.arms.count_ones() == 1 {
        let original = c.arms;
        c.arms = if original & 3 != 0 { 3 } else { 12 };
        if c.active == original {
            c.active = c.arms;
        }
    }
    let stroke = ((w.min(h) + 4) / 8).max(1);
    let (x0, y0) = ((w - stroke) / 2, (h - stroke) / 2);
    let (x1, y1) = (x0 + stroke, y0 + stroke);
    for y in 0..h {
        for x in 0..w {
            let mask = if y >= y0 && y < y1 && x < x0 { 1 }
                else if y >= y0 && y < y1 && x >= x1 { 2 }
                else if x >= x0 && x < x1 && y < y0 { 4 }
                else if x >= x0 && x < x1 && y >= y1 { 8 }
                else if x >= x0 && x < x1 && y >= y0 && y < y1 { c.arms }
                else { 0 };
            if c.arms & mask != 0 {
                put(x, y, if c.active & mask != 0 { GREEN } else { GRAY });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_terminals_do_not_get_graphics() {
        assert!(!supported("", "xterm-256color", "", false));
        assert!(!supported("", "screen-256color", "WezTerm", true));
        assert!(!supported("0", "xterm-kitty", "", false));
        assert!(supported("", "xterm-kitty", "", false));
        assert!(supported("", "xterm-ghostty", "", false));
        assert!(supported("", "xterm-256color", "WezTerm", false));
        assert!(supported("1", "xterm-256color", "", false));
    }

    #[test]
    fn all_mixed_junction_arms_have_independent_colors() {
        for arms in [7u8, 11, 13, 14, 15] {
            for active in 0..16 {
                if active & arms != active { continue; }
                for size in [(8, 16), (9, 19)] {
                    let c = BorderCell { x: 0, y: 0, arms, active };
                    let p = &images(&[c], size)[0].1[0];
                    let (w, h) = size;
                    let stroke = ((w.min(h) + 4) / 8).max(1);
                    let (cx, cy) = ((w - stroke) / 2, (h - stroke) / 2);
                    for (bit, x, y) in [(1, 0, cy), (2, w-1, cy), (4, cx, 0), (8, cx, h-1)] {
                        let i = ((y*w+x)*4) as usize;
                        let expected = if arms & bit == 0 { [0; 4] }
                            else if active & bit != 0 { GREEN } else { GRAY };
                        assert_eq!(&p.data[i..i+4], &expected);
                    }
                    let center = ((cy*w+cx)*4) as usize;
                    assert_eq!(&p.data[center..center+4], if active != 0 { &GREEN } else { &GRAY });
                    assert_eq!(&p.data[..4], &[0; 4]); // transparent background
                }
            }
        }
    }

    #[test]
    fn batches_straight_lines_and_keeps_junction_separate() {
        let cells = [
            BorderCell { x: 2, y: 0, arms: 8, active: 0 },
            BorderCell { x: 2, y: 1, arms: 12, active: 0 },
            BorderCell { x: 0, y: 2, arms: 2, active: 2 },
            BorderCell { x: 1, y: 2, arms: 3, active: 3 },
            BorderCell { x: 2, y: 2, arms: 15, active: 9 },
            BorderCell { x: 3, y: 2, arms: 1, active: 0 },
            BorderCell { x: 2, y: 3, arms: 4, active: 4 },
        ];
        let runs = images(&cells, (8, 16));
        assert_eq!(runs.len(), 5);
        assert_eq!(runs[0].0, Rect::new(2, 0, 1, 2));
        assert_eq!(runs[1].0, Rect::new(0, 2, 2, 1));
        assert_eq!(runs[2].0, Rect::new(2, 2, 1, 1));
    }

    #[test]
    fn unchanged_frame_sends_nothing_and_zoom_cleans_up() {
        let mut borders = PixelBorders::default();
        let mut out = Vec::new();
        let area = Rect::new(0, 0, 20, 10);
        let mut cells = vec![BorderCell { x: 5, y: 5, arms: 15, active: 9 }];
        borders.render(&mut out, area, (8, 16), cells.clone()).unwrap();
        let first = String::from_utf8(std::mem::take(&mut out)).unwrap();
        assert!(first.contains("a=t,t=d,f=32"));
        assert!(first.contains(",c=1,r=1"));
        borders.render(&mut out, area, (8, 16), cells.clone()).unwrap();
        assert!(out.is_empty());
        cells[0].active = 6;
        borders.render(&mut out, area, (8, 16), cells).unwrap();
        let changed = String::from_utf8(std::mem::take(&mut out)).unwrap();
        assert!(changed.contains("a=d,d=I"));
        assert!(changed.contains("a=t,t=d,f=32"));
        borders.render(&mut out, area, (8, 16), Vec::new()).unwrap();
        assert!(String::from_utf8(out).unwrap().contains("a=d,d=I"));
    }
}

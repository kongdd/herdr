//! Standalone mouse split resizing adapted from Herdr's client/shell/mouse.rs.
use crate::layout::{SplitBorder, TileLayout};
use ratatui::layout::{Direction, Rect};
fn pane_split_ratio(hit: &SplitBorder, grab_offset: i32, point: (u16, u16)) -> f32 {
    let (pointer, origin, length) = match hit.direction {
        Direction::Horizontal => (i32::from(point.0), i32::from(hit.area.x), hit.area.width),
        Direction::Vertical => (i32::from(point.1), i32::from(hit.area.y), hit.area.height),
    };
    ((pointer + grab_offset - origin) as f32 / f32::from(length.max(1))).clamp(0.1, 0.9)
}
pub struct BorderDrag {
    path: Vec<bool>,
    grab_offset: i32,
}
impl BorderDrag {
    pub fn start(layout: &TileLayout, area: Rect, x: u16, y: u16) -> Option<Self> {
        let hit = layout
            .splits(area)
            .into_iter()
            .filter(|s| match s.direction {
                Direction::Horizontal => x == s.pos && y >= s.area.y && y < s.area.bottom(),
                Direction::Vertical => y == s.pos && x >= s.area.x && x < s.area.right(),
            })
            .min_by_key(|s| s.path.len())?;
        let pointer = if hit.direction == Direction::Horizontal { x } else { y };
        Some(Self { path: hit.path, grab_offset: i32::from(hit.pos) - i32::from(pointer) })
    }
    pub fn update(&self, layout: &mut TileLayout, area: Rect, x: u16, y: u16) {
        if let Some(hit) = layout.splits(area).into_iter().find(|s| s.path == self.path) {
            set_ratio(layout, area, &self.path, pane_split_ratio(&hit, self.grab_offset, (x, y)));
        }
    }
    pub fn reset(&self, layout: &mut TileLayout, area: Rect) {
        set_ratio(layout, area, &self.path, 0.5);
    }
    pub fn path(&self) -> &[bool] {
        &self.path
    }
}
fn set_ratio(layout: &mut TileLayout, area: Rect, path: &[bool], ratio: f32) {
    let Some(before) = layout.splits(area).into_iter().find(|s| s.path == path) else { return };
    layout.set_ratio_at(path, ratio);
    if layout.panes(area).iter().any(|p| p.rect.width < 6 || p.rect.height < 4) {
        layout.set_ratio_at(path, before.ratio);
    }
}
pub fn equalize(layout: &mut TileLayout, area: Rect) {
    let old = layout.splits(area);
    for s in &old {
        layout.set_ratio_at(&s.path, 0.5);
    }
    if layout.panes(area).iter().any(|p| p.rect.width < 6 || p.rect.height < 4) {
        for s in old {
            layout.set_ratio_at(&s.path, s.ratio);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_and_reset() {
        let (mut l, _) = TileLayout::new();
        l.split_focused(Direction::Horizontal);
        let area = Rect::new(0, 0, 80, 24);
        assert!(BorderDrag::start(&l, area, 39, 10).is_none());
        let d = BorderDrag::start(&l, area, 40, 10).unwrap();
        d.update(&mut l, area, 60, 10);
        assert!((l.splits(area)[0].ratio - 0.75).abs() < 0.001);
        d.reset(&mut l, area);
        assert_eq!(l.splits(area)[0].ratio, 0.5);
    }
}

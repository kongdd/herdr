use super::*;

impl Selection {
    /// Whether this selection was already finalized.
    pub fn is_finalized(&self) -> bool {
        self.phase == Phase::Done
    }
}

#[test]
fn selection_stays_on_absolute_rows_when_scrolled() {
    let metrics = |offset| {
        Some(ScrollMetrics {
            offset_from_bottom: offset,
            max_offset_from_bottom: 20,
            viewport_rows: 8,
        })
    };
    let rect = Rect::new(2, 3, 10, 8);
    let mut s = Selection::anchor(PaneId::from_raw(0), 1, 2, metrics(5));
    s.drag(7, 6, rect, metrics(5));
    assert!(s.finish());
    assert_eq!(s.ordered_cells(), ((16, 2), (18, 5)));
    assert!(s.contains(3, 2, metrics(7)));
    assert!(!s.contains(2, 2, metrics(7)));
}
#[test]
fn osc52_unicode() {
    assert_eq!(osc52_sequence("你好".as_bytes()), "\x1b]52;c;5L2g5aW9\x07");
}

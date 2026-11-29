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

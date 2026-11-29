use super::*;
#[test]
fn nested_layout_roundtrip_and_directory_fallback() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let sub = root.join("nested");
    fs::create_dir(&sub).unwrap();
    let (mut l, a) = TileLayout::new();
    let b = l.split_focused_with_ratio(Direction::Horizontal, 0.35);
    l.split_focused(Direction::Vertical);
    l.focus_pane(b);
    let snap = Snapshot::capture(&l, |id| if id == a { sub.clone() } else { root.to_path_buf() });
    let mut store = Store { file: root.join("state.json"), last: None };
    store.save(&snap).unwrap();
    store.save(&snap).unwrap();
    let area = ratatui::layout::Rect::new(0, 0, 100, 40);
    let (old, paths) = store.load().unwrap().restore(root).unwrap();
    assert_eq!(
        l.panes(area).iter().map(|p| (p.rect, p.is_focused)).collect::<Vec<_>>(),
        old.panes(area).iter().map(|p| (p.rect, p.is_focused)).collect::<Vec<_>>()
    );
    assert!(paths.values().any(|p| p == &sub));
    fs::remove_dir(&sub).unwrap();
    let (_, paths) = store.load().unwrap().restore(root).unwrap();
    assert!(paths.values().all(|p| p == root));
}

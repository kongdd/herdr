use super::*;
use ghostty_vt::KittyPlacementRenderInfo;

fn placement() -> KittyImagePlacement {
    KittyImagePlacement {
        image_id: 7,
        placement_id: 3,
        z: 0,
        x_offset: 0,
        y_offset: 0,
        image_width: 30,
        image_height: 30,
        format: KittyImageFormat::Rgba,
        data_len: 3600,
        data_fingerprint: 42,
        data: vec![255; 3600],
        source_file: None,
        render: KittyPlacementRenderInfo {
            pixel_width: 30,
            pixel_height: 30,
            grid_cols: 3,
            grid_rows: 3,
            viewport_col: 0,
            viewport_row: 0,
            source_x: 0,
            source_y: 0,
            source_width: 0,
            source_height: 0,
        },
    }
}

#[test]
fn frame_updates_overlay_and_cleanup() {
    let area = Rect::new(2, 3, 10, 10);
    let mut renderer = Graphics::default();
    let mut out = Vec::new();
    renderer.render(&mut out, [(area, vec![placement()])], None, (10, 10)).unwrap();
    let first = String::from_utf8(out.clone()).unwrap();
    assert!(first.contains("a=t,t=d,f=32"));
    assert!(first.contains("a=p,"));
    assert!(first.contains("m=1;"));
    out.clear();
    renderer.render(&mut out, [(area, vec![placement()])], None, (10, 10)).unwrap();
    assert!(out.is_empty());
    renderer
        .render(&mut out, [(area, vec![placement()])], Some(Rect::new(3, 4, 1, 1)), (10, 10))
        .unwrap();
    assert!(String::from_utf8(out.clone()).unwrap().contains("a=d,d=I"));
    out.clear();
    renderer.render(&mut out, [(area, vec![placement()])], None, (10, 10)).unwrap();
    assert!(String::from_utf8(out.clone()).unwrap().contains("a=t"));
    out.clear();
    renderer.clear(&mut out).unwrap();
    assert!(String::from_utf8(out).unwrap().contains("a=d,d=I"));
}

#[test]
fn terminal_image_lifecycle() {
    let mut terminal = ghostty_vt::Terminal::new(10, 5, 0).unwrap();
    terminal.enable_kitty_graphics().unwrap();
    terminal.resize(10, 5, 10, 10).unwrap();
    terminal.write(b"\x1b_Ga=T,f=32,i=7,p=3,s=1,v=1,c=1,r=1,q=2;/wAA/w==\x1b\\");
    let area = Rect::new(0, 0, 10, 5);
    let mut graphics = Graphics::default();
    let mut out = Vec::new();
    graphics
        .render(&mut out, [(area, terminal.kitty_image_placements().unwrap())], None, (10, 10))
        .unwrap();
    assert!(String::from_utf8_lossy(&out).contains("a=p,"));
    terminal.write(b"\x1b_Ga=d,d=I,i=7,q=2;\x1b\\");
    out.clear();
    graphics
        .render(&mut out, [(area, terminal.kitty_image_placements().unwrap())], None, (10, 10))
        .unwrap();
    assert!(String::from_utf8_lossy(&out).contains("a=d,d=I"));
}

#[test]
fn clips_partial_cell_image() {
    let mut p = placement();
    p.render.pixel_width = 25;
    p.render.viewport_col = -1;
    let d = clip(Rect::new(0, 0, 10, 10), &p, (10, 10)).unwrap();
    assert_eq!((d.source_x, d.source_width), (12, 18));
}

#[test]
fn natural_pixel_size_does_not_force_cell_scaling() {
    let area = Rect::new(0, 0, 10, 10);
    let mut p = placement();
    p.image_width = 25;
    p.image_height = 25;
    p.render.pixel_width = 25;
    p.render.pixel_height = 25;
    for viewport_col in [0, -1] {
        p.render.viewport_col = viewport_col;
        let d = clip(area, &p, (10, 10)).unwrap();
        let mut out = Vec::new();
        show(&mut out, 1, 2, d);
        let output = String::from_utf8(out).unwrap();
        assert!(!output.contains(",c="));
        assert!(!output.contains(",r="));
    }
    p.render.pixel_width = 30;
    let d = clip(area, &p, (10, 10)).unwrap();
    let mut out = Vec::new();
    show(&mut out, 1, 2, d);
    assert!(String::from_utf8(out).unwrap().contains(",c=2,r=3"));
}

#[test]
fn clips_negative_viewport() {
    let mut p = placement();
    p.render.viewport_col = -1;
    let d = clip(Rect::new(2, 3, 10, 10), &p, (10, 10)).unwrap();
    assert_eq!((d.x, d.y, d.cols, d.rows), (2, 3, 2, 3));
    assert_eq!((d.source_x, d.source_width), (10, 20));
}

#[test]
fn fallback_crop_respects_source_origin_when_clipped() {
    let mut p = placement();
    p.render.source_x = 6;
    p.render.source_y = 9;
    p.render.viewport_col = -1;
    p.render.viewport_row = -1;
    let d = clip(Rect::new(0, 0, 10, 10), &p, (10, 10)).unwrap();
    assert_eq!((d.source_x, d.source_y), (14, 16));
    assert_eq!((d.source_width, d.source_height), (16, 14));
}

#[test]
fn crops_using_actual_pixel_size() {
    let mut p = placement();
    p.render.pixel_width = 40;
    p.render.pixel_height = 60;
    p.render.viewport_col = -1;
    p.render.viewport_row = -1;
    let d = clip(Rect::new(0, 0, 1, 1), &p, (10, 10)).unwrap();
    assert_eq!((d.source_x, d.source_y), (7, 5));
    assert_eq!((d.source_width, d.source_height), (8, 5));
}

#[test]
fn moving_a_placement_deletes_it_and_restores_cursor() {
    let area = Rect::new(0, 0, 10, 10);
    let mut renderer = Graphics::default();
    let mut out = Vec::new();
    let mut p = placement();
    renderer.render(&mut out, [(area, vec![p.clone()])], None, (10, 10)).unwrap();
    let first = String::from_utf8(std::mem::take(&mut out)).unwrap();
    assert!(first.contains("\x1b7\x1b[1;1H"));
    assert!(first.ends_with("\x1b8"));
    p.render.viewport_col = 1;
    renderer.render(&mut out, [(area, vec![p])], None, (10, 10)).unwrap();
    let output = String::from_utf8(out).unwrap();
    assert!(output.find("a=d,d=i,").unwrap() < output.find("a=p,").unwrap());
    assert!(output.contains("\x1b7\x1b[1;2H"));
    assert!(output.ends_with("\x1b8"));
}

#[test]
fn image_and_placement_ids_are_unique_across_renderers() {
    let area = Rect::new(0, 0, 10, 10);
    let mut ids = HashSet::new();
    for _ in 0..2 {
        let mut renderer = Graphics::default();
        renderer.render(&mut Vec::new(), [(area, vec![placement()])], None, (10, 10)).unwrap();
        assert!(ids.insert(renderer.images.values().next().unwrap().id));
        assert!(ids.insert(renderer.placements.values().next().unwrap().id));
    }
    assert_eq!(ids.len(), 4);
}

#[test]
fn failed_output_is_cleaned_up_on_retry() {
    struct Fail;
    impl Write for Fail {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut renderer = Graphics::default();
    let area = Rect::new(0, 0, 10, 10);
    assert!(renderer.render(&mut Fail, [(area, vec![placement()])], None, (10, 10)).is_err());
    let mut out = Vec::new();
    renderer.render(&mut out, [(area, vec![placement()])], None, (10, 10)).unwrap();
    let output = String::from_utf8(out).unwrap();
    assert!(output.find("a=d,d=I").unwrap() < output.find("a=t").unwrap());
}

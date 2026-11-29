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
            if active & arms != active {
                continue;
            }
            for size in [(8, 16), (9, 19)] {
                let c = BorderCell { x: 0, y: 0, arms, active };
                let p = &images(&[c], size)[0].1[0];
                let (w, h) = size;
                let stroke = ((w.min(h) + 4) / 8).max(1);
                let (cx, cy) = ((w - stroke) / 2, (h - stroke) / 2);
                for (bit, x, y) in [(1, 0, cy), (2, w - 1, cy), (4, cx, 0), (8, cx, h - 1)] {
                    let i = ((y * w + x) * 4) as usize;
                    let expected = if arms & bit == 0 {
                        [0; 4]
                    } else if active & bit != 0 {
                        GREEN
                    } else {
                        GRAY
                    };
                    assert_eq!(&p.data[i..i + 4], &expected);
                }
                let center = ((cy * w + cx) * 4) as usize;
                assert_eq!(&p.data[center..center + 4], if active != 0 { &GREEN } else { &GRAY });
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

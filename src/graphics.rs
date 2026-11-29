use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD, Engine};
use ghostty_vt::{KittyImageDescriptor, KittyImageFormat, KittyImagePlacement};
use ratatui::layout::Rect;

const CHUNK_BYTES: usize = 3072;

type Source = (Rect, u32);
type Placement = (Source, u32);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ImageSignature {
    width: u32,
    height: u32,
    format: KittyImageFormat,
    len: usize,
    fingerprint: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Display {
    x: u16,
    y: u16,
    cols: u32,
    rows: u32,
    source_x: u32,
    source_y: u32,
    source_width: u32,
    source_height: u32,
    x_offset: u32,
    y_offset: u32,
    z: i32,
    natural_size: bool,
}

#[derive(Clone)]
struct Image {
    id: u32,
    signature: ImageSignature,
}

#[derive(Clone)]
struct Visible {
    id: u32,
    image_id: u32,
    display: Display,
}

/// Stateful Kitty graphics renderer. Each call describes the complete frame.
#[derive(Default, Clone)]
pub struct Graphics {
    // UI overlays are anchored to exact cell spans, even over SSH when
    // the physical pixel dimensions reported by the PTY are unavailable.
    cell_aligned: bool,
    images: HashMap<Source, Image>,
    placements: HashMap<Placement, Visible>,
    // IDs possibly sent before an output error must be deleted on retry.
    uncertain: HashSet<u32>,
}

impl Graphics {
    pub fn cell_aligned() -> Self {
        Self { cell_aligned: true, ..Self::default() }
    }

    fn id(&mut self) -> u32 {
        static NEXT_ID: OnceLock<AtomicU32> = OnceLock::new();
        let next = NEXT_ID.get_or_init(|| {
            let seed =
                SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos()
                    ^ std::process::id();
            AtomicU32::new(seed | 0x8000_0000)
        });
        loop {
            let id = next.fetch_add(1, Ordering::Relaxed);
            if id != 0
                && !self.images.values().any(|image| image.id == id)
                && !self.placements.values().any(|placement| placement.id == id)
                && !self.uncertain.contains(&id)
            {
                return id;
            }
        }
    }

    pub fn needs_data(&self, area: Rect, descriptor: KittyImageDescriptor) -> bool {
        !self.images.get(&(area, descriptor.image_id)).is_some_and(|image| {
            image.signature
                == ImageSignature {
                    width: descriptor.image_width,
                    height: descriptor.image_height,
                    format: descriptor.format,
                    len: descriptor.data_len,
                    fingerprint: descriptor.data_fingerprint,
                }
        })
    }

    /// Render a complete frame. Placements intersecting `overlay` are hidden.
    /// Pane rectangles identify image sources; provide image data after a rectangle changes.
    pub fn render(
        &mut self,
        out: &mut impl Write,
        panes: impl IntoIterator<Item = (Rect, Vec<KittyImagePlacement>)>,
        overlay: Option<Rect>,
        cell_size: (u32, u32),
    ) -> io::Result<()> {
        let mut next = self.clone();
        let mut bytes = Vec::new();
        if !next.uncertain.is_empty() {
            next.clear_into(&mut bytes);
        }
        let mut sources = HashSet::new();
        let mut placements = HashSet::new();

        for (area, images) in panes {
            for placement in images {
                let Some(mut display) = clip(area, &placement, cell_size) else {
                    continue;
                };
                if self.cell_aligned {
                    display.natural_size = false;
                }
                let bounds =
                    Rect::new(display.x, display.y, display.cols as u16, display.rows as u16);
                if overlay.is_some_and(|overlay| overlay.intersects(bounds)) {
                    continue;
                }
                let source = (area, placement.image_id);
                let key = (source, placement.placement_id);
                let signature = ImageSignature {
                    width: placement.image_width,
                    height: placement.image_height,
                    format: placement.format,
                    len: placement.data_len,
                    fingerprint: placement.data_fingerprint,
                };
                let current =
                    next.images.get(&source).is_some_and(|image| image.signature == signature);
                if !current && placement.data.is_empty() && placement.source_file.is_none() {
                    // Keep the previous image until its replacement data arrives.
                    if next.images.contains_key(&source) {
                        sources.insert(source);
                        if next.placements.contains_key(&key) {
                            placements.insert(key);
                        }
                    }
                    continue;
                }
                if !current {
                    if let Some(old) = next.images.remove(&source) {
                        delete_image(&mut bytes, old.id);
                        next.placements.retain(|(s, _), _| *s != source);
                    }
                    let id = next.id();
                    next.uncertain.insert(id);
                    let format = match placement.format {
                        KittyImageFormat::Rgb => 24,
                        KittyImageFormat::Rgba => 32,
                        KittyImageFormat::Png => 100,
                    };
                    let control = format!(
                        "a=t,t=d,f={format},s={},v={},i={id},q=2",
                        signature.width, signature.height
                    );
                    let data = match &placement.source_file {
                        Some(file) if placement.data.is_empty() => file.copy_rgba()?,
                        _ => placement.data,
                    };
                    upload(&mut bytes, &control, &data);
                    next.images.insert(source, Image { id, signature });
                }
                sources.insert(source);
                placements.insert(key);
                let image_id = next.images[&source].id;
                if next
                    .placements
                    .get(&key)
                    .is_some_and(|old| old.image_id == image_id && old.display == display)
                {
                    continue;
                }
                let id = match next.placements.get(&key) {
                    Some(old) => {
                        delete_placement(&mut bytes, old.image_id, old.id);
                        old.id
                    }
                    None => next.id(),
                };
                show(&mut bytes, image_id, id, display);
                next.placements.insert(key, Visible { id, image_id, display });
            }
        }
        next.placements.retain(|key, visible| {
            if placements.contains(key) {
                return true;
            }
            delete_placement(&mut bytes, visible.image_id, visible.id);
            false
        });
        next.images.retain(|source, image| {
            if sources.contains(source) {
                return true;
            }
            delete_image(&mut bytes, image.id);
            false
        });
        if let Err(error) = out.write_all(&bytes).and_then(|_| out.flush()) {
            self.uncertain.extend(next.uncertain);
            self.uncertain.extend(next.images.values().map(|image| image.id));
            self.uncertain.extend(self.images.values().map(|image| image.id));
            return Err(error);
        }
        next.uncertain.clear();
        *self = next;
        Ok(())
    }

    pub fn clear(&mut self, out: &mut impl Write) -> io::Result<()> {
        let mut next = self.clone();
        let mut bytes = Vec::new();
        next.clear_into(&mut bytes);
        out.write_all(&bytes)?;
        out.flush()?;
        *self = next;
        Ok(())
    }

    fn clear_into(&mut self, out: &mut Vec<u8>) {
        let mut ids: HashSet<_> = self.images.values().map(|image| image.id).collect();
        ids.extend(self.uncertain.drain());
        for id in ids {
            delete_image(out, id);
        }
        self.images.clear();
        self.placements.clear();
    }
}

fn delete_image(out: &mut Vec<u8>, id: u32) {
    let _ = write!(out, "\x1b_Ga=d,d=I,i={id},q=2;\x1b\\");
}

fn delete_placement(out: &mut Vec<u8>, image: u32, id: u32) {
    let _ = write!(out, "\x1b_Ga=d,d=i,i={image},p={id},q=2;\x1b\\");
}

fn upload(out: &mut Vec<u8>, control: &str, data: &[u8]) {
    let mut chunks = data.chunks(CHUNK_BYTES).peekable();
    if let Some(first) = chunks.next() {
        let _ = write!(
            out,
            "\x1b_G{control},m={};{}\x1b\\",
            u8::from(chunks.peek().is_some()),
            STANDARD.encode(first)
        );
    }
    while let Some(chunk) = chunks.next() {
        let _ = write!(
            out,
            "\x1b_Gm={};{}\x1b\\",
            u8::from(chunks.peek().is_some()),
            STANDARD.encode(chunk)
        );
    }
}

fn show(out: &mut Vec<u8>, image: u32, id: u32, d: Display) {
    let _ = write!(
        out,
        "\x1b7\x1b[{};{}H\x1b_Ga=p,i={image},p={id}",
        u32::from(d.y) + 1,
        u32::from(d.x) + 1
    );
    if !d.natural_size {
        let _ = write!(out, ",c={},r={}", d.cols, d.rows);
    }
    let _ = write!(
        out,
        ",z={},C=1,q=2,x={},y={},w={},h={},X={},Y={};\x1b\\\x1b8",
        d.z, d.source_x, d.source_y, d.source_width, d.source_height, d.x_offset, d.y_offset
    );
}

fn clip(area: Rect, p: &KittyImagePlacement, cell_size: (u32, u32)) -> Option<Display> {
    let r = p.render;
    if area.width == 0 || area.height == 0 || r.grid_cols == 0 || r.grid_rows == 0 {
        return None;
    }
    let left = r.viewport_col.unsigned_abs() * u32::from(r.viewport_col < 0);
    let top = r.viewport_row.unsigned_abs() * u32::from(r.viewport_row < 0);
    let x = r.viewport_col.max(0) as u32;
    let y = r.viewport_row.max(0) as u32;
    if x >= u32::from(area.width) || y >= u32::from(area.height) {
        return None;
    }
    let cols = r.grid_cols.saturating_sub(left).min(u32::from(area.width) - x);
    let rows = r.grid_rows.saturating_sub(top).min(u32::from(area.height) - y);
    if cols == 0 || rows == 0 {
        return None;
    }
    let width =
        if r.source_width == 0 { p.image_width.saturating_sub(r.source_x) } else { r.source_width };
    let height = if r.source_height == 0 {
        p.image_height.saturating_sub(r.source_y)
    } else {
        r.source_height
    };
    let scale = |cells: u32, pixels: u32, total: u32| -> u32 {
        (u64::from(cells) * u64::from(pixels) / u64::from(total)) as u32
    };
    let pixel_width = if r.pixel_width > 0 {
        r.pixel_width
    } else {
        r.grid_cols.saturating_mul(cell_size.0).max(1)
    };
    let pixel_height = if r.pixel_height > 0 {
        r.pixel_height
    } else {
        r.grid_rows.saturating_mul(cell_size.1).max(1)
    };
    let crop_x = left.saturating_mul(cell_size.0).saturating_sub(p.x_offset).min(pixel_width);
    let crop_y = top.saturating_mul(cell_size.1).saturating_sub(p.y_offset).min(pixel_height);
    let end_x = left
        .saturating_add(cols)
        .saturating_mul(cell_size.0)
        .saturating_sub(p.x_offset)
        .min(pixel_width);
    let end_y = top
        .saturating_add(rows)
        .saturating_mul(cell_size.1)
        .saturating_sub(p.y_offset)
        .min(pixel_height);
    if end_x <= crop_x || end_y <= crop_y {
        return None;
    }
    let source_x = r.source_x.saturating_add(scale(crop_x, width, pixel_width));
    let source_y = r.source_y.saturating_add(scale(crop_y, height, pixel_height));
    let source_width = scale(end_x, width, pixel_width)
        .saturating_sub(scale(crop_x, width, pixel_width))
        .max(1)
        .min(p.image_width.saturating_sub(source_x));
    let source_height = scale(end_y, height, pixel_height)
        .saturating_sub(scale(crop_y, height, pixel_height))
        .max(1)
        .min(p.image_height.saturating_sub(source_y));
    if source_width == 0 || source_height == 0 {
        return None;
    }
    Some(Display {
        x: area.x.checked_add(x as u16)?,
        y: area.y.checked_add(y as u16)?,
        cols,
        rows,
        source_x,
        source_y,
        source_width,
        source_height,
        x_offset: if left == 0 { p.x_offset } else { 0 },
        y_offset: if top == 0 { p.y_offset } else { 0 },
        z: p.z,
        natural_size: source_width == end_x - crop_x && source_height == end_y - crop_y,
    })
}

#[cfg(test)]
mod tests {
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
}

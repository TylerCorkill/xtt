//! Turned titles on a real GPU: a PNG export has the title's ink inside its band, as sharp as
//! upright text. Ignored by default and fails without a graphics adapter.
//! Run: `cargo test -p xtt-client --release render::turned_gpu -- --ignored --nocapture`

use super::*;
use xtt_doc::{ElementKind, Transform};

const INK: Color = Color([0, 0, 0, 255]);

fn shape(id: &str, w: f32, h: f32) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = id.into();
    e.transform = Transform { x: 0.0, y: 0.0, w, h, rotation: 0.0 };
    e.stroke_color = INK;
    e.fill_color = Color::TRANSPARENT;
    // Only the title is drawn.
    e.stroke_width = 0.0;
    e.font_size = 20.0;
    e.text = "Warehouse team".into();
    e
}

/// `e`'s box exported at `zoom`: how dark each pixel is, 0 for the background to 1 for ink.
fn export(h: &mut Headless, e: &Element, zoom: f32) -> (usize, usize, Vec<f32>) {
    let t = e.transform;
    let bounds = Rect { x: t.x, y: t.y, w: t.w, h: t.h };
    let png = pollster::block_on(h.gpu.export_png(&[e], bounds, zoom, Theme::Light)).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    let (w, height) = (info.width as usize, info.height as usize);
    let light = |p: &[u8]| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0;
    // The last pixel is background, clear of every title here.
    let paper = light(&data[(w * height - 1) * 4..]);
    let ink = light(&Theme::Light.color(INK).0);
    let dark = data.as_chunks::<4>().0.iter().take(w * height).map(|p| ((paper - light(p)) / (paper - ink)).clamp(0.0, 1.0));
    (w, height, dark.collect())
}

/// The share of inked pixels that are only partly covered.
fn partly(dark: &[f32]) -> f32 {
    let inked: Vec<f32> = dark.iter().copied().filter(|&d| d > 0.04).collect();
    inked.iter().filter(|&&d| d < 0.96).count() as f32 / inked.len() as f32
}

#[test]
#[ignore]
fn an_exported_turned_title_is_inside_its_band_and_as_sharp_as_an_upright_one() {
    let mut h = pollster::block_on(Headless::new(64, 64)).expect("a graphics adapter");
    for zoom in [0.25, 1.0, 4.0] {
        let (w, height, dark) = export(&mut h, &shape("test.turned", 400.0, 240.0), zoom);
        let (mut inside, mut outside) = (0, 0);
        for y in 0..height {
            for x in 0..w {
                if dark[y * w + x] > 0.04 {
                    if (x as f32 + 0.5) / zoom <= 44.0 { inside += 1 } else { outside += 1 }
                }
            }
        }
        let upright = export(&mut h, &shape("test.title", 400.0, 240.0), zoom).2;
        let (turned, upright) = (partly(&dark), partly(&upright));
        eprintln!("zoom {zoom}: {inside} inked in the band, {outside} outside; partly covered {turned:.3} turned, {upright:.3} upright");
        assert!(inside > 0 && outside == 0, "{zoom}");
        assert!(turned <= 1.5 * upright, "{zoom}: {turned} > 1.5 * {upright}");
    }
}


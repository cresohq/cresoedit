//! A font or glyph that cannot be used costs what it draws, not the rest of the line or the
//! application.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::anyhow;

use crate::{
    AppContext as _, Bounds, Context, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId,
    IntoElement, LineLayout, NoopTextSystem, ParentElement as _, Pixels, PlatformTextSystem,
    Render, RenderGlyphParams, Result, Size, Styled as _, TestAppContext, TestDispatcher,
    TextRenderingMode, TextSystem, Window, div, font, point, px, size,
};

/// Only the family "Odd" loads. The glyph of `x` has no bounds, and that of `y` no pixels.
#[derive(Default)]
struct BrokenFonts {
    failures: AtomicUsize,
}

impl BrokenFonts {
    fn fail<T>(&self) -> Result<T> {
        self.failures.fetch_add(1, Ordering::SeqCst);
        Err(anyhow!("the glyph is damaged"))
    }
}

impl PlatformTextSystem for BrokenFonts {
    fn add_fonts(&self, _: Vec<Cow<'static, [u8]>>) -> Result<()> {
        Ok(())
    }

    fn all_font_names(&self) -> Vec<String> {
        vec!["Damaged".into(), "Odd".into()]
    }

    fn font_id(&self, font: &Font) -> Result<FontId> {
        match font.family.as_ref() {
            "Odd" => Ok(FontId(7)),
            _ => Err(anyhow!("no font found")),
        }
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        NoopTextSystem.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, _: FontId, ch: char) -> Option<GlyphId> {
        Some(GlyphId(ch.into()))
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        if params.glyph_id == GlyphId('x'.into()) {
            return self.fail();
        }
        Ok(Bounds::new(
            point(DevicePixels(0), DevicePixels(-8)),
            size(DevicePixels(6), DevicePixels(8)),
        ))
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        if params.glyph_id == GlyphId('y'.into()) {
            return self.fail();
        }
        Ok((bounds.size, vec![0xff; 48]))
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut line = NoopTextSystem.layout_line(text, font_size, runs);
        for run in &mut line.runs {
            let named = run.glyphs.iter().zip(text.chars()).map(|(glyph, ch)| {
                let mut glyph = glyph.clone();
                glyph.id = GlyphId(ch.into());
                glyph
            });
            run.glyphs = named.collect();
        }
        line
    }

    fn recommended_rendering_mode(&self, _: FontId, _: Pixels) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}

#[test]
fn any_installed_font_is_better_than_none() {
    let text_system = TextSystem::new(Arc::new(BrokenFonts::default()));
    assert_eq!(text_system.resolve_font(&font("Missing")), FontId(7));
}

struct Line;

impl Render for Line {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(200.)).child("axbyc")
    }
}

#[test]
fn a_glyph_that_cannot_be_drawn_is_tried_once_and_the_line_goes_on() -> Result<()> {
    let fonts = Arc::new(BrokenFonts::default());
    let mut cx =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, fonts.clone());
    let window = cx.add_window(|_, _| Line);
    for frame in 1..=3 {
        let sprites = cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.rendered_frame.scene.monochrome_sprites.len()
        })?;
        assert_eq!(sprites, 3, "frame {frame}");
        assert_eq!(fonts.failures.load(Ordering::SeqCst), 2, "frame {frame}");
    }
    Ok(())
}

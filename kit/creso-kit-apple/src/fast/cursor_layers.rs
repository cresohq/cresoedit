//! Layers above a resting window for its blinking text cursor (see [`super::rest`]).
//!
//! macOS shows and hides them without a frame of the window. Each is a `CAMetalLayer` that is
//! cleared to the cursor's color once, so the color is exactly the one a frame would have.

use anyhow::{Context as _, Result};
use gpui::Rgba;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_metal::{
    MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLDrawable, MTLLoadAction,
    MTLRenderPassDescriptor, MTLStoreAction,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer, CATransaction};

use super::layers::raster::clear_color;
use super::rest::{Cursor, Cursors};
use crate::metal_renderer::MetalRenderer;

#[derive(Default)]
pub(crate) struct CursorLayers {
    /// Each layer with the cursor it is drawn as. They are kept for the next blink.
    layers: Vec<(Retained<CAMetalLayer>, Cursor)>,
    visible: bool,
}

impl CursorLayers {
    /// Hides all cursors, for a frame that has its own.
    pub(crate) fn hide(&mut self) {
        if std::mem::take(&mut self.visible) {
            without_animation(|| {
                for (layer, _) in &self.layers {
                    layer.setHidden(true);
                }
            });
        }
    }

    /// Removes the layers, once the window no longer rests.
    pub(crate) fn clear(&mut self) {
        self.visible = false;
        if !self.layers.is_empty() {
            without_animation(|| {
                for (layer, _) in self.layers.drain(..) {
                    layer.removeFromSuperlayer();
                }
            });
        }
    }
}

/// Shows `cursors` above what the window shows, and no others.
pub(crate) fn show(renderer: &mut MetalRenderer, cursors: &Cursors) -> Result<()> {
    if cursors.is_empty() {
        renderer.cursor_layers.hide();
        return Ok(());
    }
    let shown = &renderer.cursor_layers.layers;
    if !shown.iter().map(|(_, cursor)| cursor).eq(cursors) {
        renderer.cursor_layers.clear();
        for cursor in cursors {
            let layer = new_layer(renderer, cursor)?;
            renderer.cursor_layers.layers.push((layer, *cursor));
        }
    }
    without_animation(|| {
        for (layer, _) in &renderer.cursor_layers.layers {
            layer.setHidden(false);
        }
    });
    renderer.cursor_layers.visible = true;
    Ok(())
}

fn new_layer(renderer: &MetalRenderer, cursor: &Cursor) -> Result<Retained<CAMetalLayer>> {
    let window = renderer.layer.as_ref().context("a window's layer")?;
    let layer = CAMetalLayer::new();
    MetalRenderer::configure_layer(&layer, &renderer.device, false, false);
    layer.setColorspace(window.colorspace().as_deref());
    // Drawn before it is shown.
    layer.setPresentsWithTransaction(true);
    layer.setAutoresizingMask(objc2_quartz_core::CAAutoresizingMask::empty());
    let scale = window.contentsScale();
    let bounds = cursor.bounds;
    let (width, height) = (
        f64::from(bounds.size.width.0),
        f64::from(bounds.size.height.0),
    );
    layer.setContentsScale(scale);
    layer.setDrawableSize(CGSize::new(width, height));
    let top = f64::from(bounds.top().0) / scale;
    let y = if window.contentsAreFlipped() {
        top
    } else {
        window.bounds().size.height - top - height / scale
    };
    layer.setFrame(CGRect::new(
        CGPoint::new(f64::from(bounds.left().0) / scale, y),
        CGSize::new(width / scale, height / scale),
    ));

    let drawable = layer.nextDrawable().context("a cursor's image")?;
    let pass = MTLRenderPassDescriptor::new();
    // SAFETY: Index zero is within the render pass's color attachment array.
    let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    color.setTexture(Some(&drawable.texture()));
    color.setLoadAction(MTLLoadAction::Clear);
    color.setStoreAction(MTLStoreAction::Store);
    color.setClearColor(clear_color(Rgba::from(cursor.color)));
    let commands = renderer
        .command_queue
        .commandBuffer()
        .context("creating command buffer")?;
    commands
        .renderCommandEncoderWithDescriptor(&pass)
        .context("creating render command encoder")?
        .endEncoding();
    commands.commit();
    commands.waitUntilScheduled();
    ProtocolObject::<dyn MTLDrawable>::from_ref(&*drawable).present();
    without_animation(|| window.addSublayer(&layer));
    Ok(layer)
}

/// Layers fade in and out by themselves otherwise.
fn without_animation(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}

//! Giving back what a hidden window needs only to draw.

use objc2_core_foundation::CGSize;

use crate::metal_renderer::MetalRenderer;

impl MetalRenderer {
    /// Releases the spare images of the window, its scroll layers and the unused buffers of all
    /// windows. The next frame makes them again. The image the window shows stays: Mission
    /// Control and the Dock show it of hidden windows too.
    pub fn release_hidden(&mut self) {
        self.resting.reset();
        self.cursor_layers.clear();
        self.fast_layers.clear();
        self.instance_buffer_pool.lock().release_unused();
        let Some(layer) = &self.layer else {
            return;
        };
        let size = layer.drawableSize();
        if size.width < 1. || size.height < 1. {
            return;
        }
        // A layer drops its images of another size when it is asked for the next one, and only
        // then. That one is not presented.
        objc2::rc::autoreleasepool(|_| {
            layer.setDrawableSize(CGSize::new(1., 1.));
            drop(layer.nextDrawable());
        });
        layer.setDrawableSize(size);
    }
}

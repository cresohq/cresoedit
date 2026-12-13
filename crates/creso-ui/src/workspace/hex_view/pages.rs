//! Reading the visible rows from the page cache and loading missing pages off the UI thread.

use creso_core::hex::{BYTES_PER_ROW, Missing};
use gpui_kit::Context;

use super::{Banner, HexView};

impl HexView {
    /// The bytes of the rows on screen (`None` while pages load; the load starts here).
    pub(super) fn visible_bytes(&mut self, cx: &Context<'_, Self>) -> Option<Vec<u8>> {
        let buffer = self.buffer.as_ref()?;
        let start = self.top_row.saturating_mul(BYTES_PER_ROW);
        let len = self
            .visible_rows()
            .saturating_add(1)
            .saturating_mul(BYTES_PER_ROW);
        match buffer.read_cached(start, len, &self.cache) {
            Ok(bytes) => Some(bytes),
            Err(missing) => {
                self.load_pages(missing, cx);
                None
            }
        }
    }

    /// The byte at `offset`, if its page is loaded (a missing page starts loading).
    pub(super) fn byte_at(&mut self, offset: u64, cx: &Context<'_, Self>) -> Option<u8> {
        let buffer = self.buffer.as_ref()?;
        match buffer.read_cached(offset, 1, &self.cache) {
            Ok(bytes) => bytes.first().copied(),
            Err(missing) => {
                self.load_pages(missing, cx);
                None
            }
        }
    }

    /// Reads each missing page once in the background and redraws when it arrives.
    fn load_pages(&mut self, missing: Vec<Missing>, cx: &Context<'_, Self>) {
        if self.load_failed {
            return;
        }
        for page in missing {
            let key = page.key();
            if !self.loading.insert(key) {
                continue;
            }
            cx.spawn(async move |this, cx| {
                let Missing { source, page } = page;
                let result = cx
                    .background_executor()
                    .spawn(async move { source.read_page(page) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    // A reload drops pending loads; ignore pages that arrive afterwards.
                    if !view.loading.remove(&key) {
                        return;
                    }
                    match result {
                        Ok(data) => view.cache.insert(key, data),
                        Err(error) => {
                            // Stop asking for pages until the file is read again.
                            view.load_failed = true;
                            let mut banner = Banner::error(error.to_string());
                            banner.offer_reload = true;
                            banner.offer_save_as = view.is_dirty();
                            view.banner = Some(banner);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

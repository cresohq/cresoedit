//! Which tiles a canvas tab draws and requests in one frame, without GPUI.

use super::CanvasState;
use super::layout::{CanvasLayout, PlannedTile, TILE_SIDE, TileKey};

/// Decoded bytes of a full tile.
const TILE_BYTES: usize = (TILE_SIDE as usize) * (TILE_SIDE as usize) * 4;

/// The tiles of one frame.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// Tiles on screen, in content coordinates.
    pub(crate) visible: Vec<PlannedTile>,
    /// Tiles of the screen ahead.
    ahead: Vec<PlannedTile>,
    /// Tiles to have, most important first: every visible one from the middle outwards, then
    /// as much of the screen ahead as the cache holds besides them.
    pub(crate) wanted: Vec<TileKey>,
}

impl Plan {
    /// The planned tile for `key`.
    pub(crate) fn tile(&self, key: TileKey) -> Option<&PlannedTile> {
        self.visible
            .iter()
            .chain(&self.ahead)
            .find(|tile| tile.key == key)
    }
}

/// Plans the tiles for `state` as it is now.
pub(crate) fn plan(state: &mut CanvasState) -> Plan {
    // Room for the screen and the screen ahead, also on very large displays.
    let on_screen = state.on_screen.len().max(1);
    state
        .cache
        .ensure_budget(on_screen.saturating_mul(2 * TILE_BYTES));
    plan_tiles(
        &state.layout(),
        state.scroll,
        state.viewport_size(),
        state.scale_milli(),
        state.ahead_down,
        state.cache.capacity(TILE_BYTES),
    )
}

/// Plans the tiles of `layout` scrolled to `scroll` in a viewport of `viewport`, with one screen
/// of lookahead in the scroll direction, at most `capacity` tiles in all.
pub(crate) fn plan_tiles(
    layout: &CanvasLayout,
    scroll: (f32, f32),
    viewport: (f32, f32),
    scale_milli: u32,
    ahead_down: bool,
    capacity: usize,
) -> Plan {
    if viewport.0 <= 0.0 || viewport.1 <= 0.0 {
        return Plan::default();
    }
    let area = [scroll.0, scroll.1, viewport.0, viewport.1];
    let mut visible = layout.tiles(area, scale_milli);
    let center = (
        viewport.0.mul_add(0.5, scroll.0),
        viewport.1.mul_add(0.5, scroll.1),
    );
    let distance = |tile: &PlannedTile| {
        let [x, y, w, h] = tile.content;
        let (dx, dy) = (w.mul_add(0.5, x) - center.0, h.mul_add(0.5, y) - center.1);
        dx.mul_add(dx, dy * dy)
    };
    visible.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    let shift = if ahead_down { viewport.1 } else { -viewport.1 };
    let ahead_area = [scroll.0, scroll.1 + shift, viewport.0, viewport.1];
    let ahead: Vec<PlannedTile> = layout
        .tiles(ahead_area, scale_milli)
        .into_iter()
        .filter(|tile| !visible.iter().any(|seen| seen.key == tile.key))
        .collect();
    let room = capacity.saturating_sub(visible.len());
    let wanted = visible
        .iter()
        .map(|tile| tile.key)
        .chain(ahead.iter().take(room).map(|tile| tile.key))
        .collect();
    Plan {
        visible,
        ahead,
        wanted,
    }
}

#[cfg(test)]
mod tests;

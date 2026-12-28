//! Behavior and infrastructure foundations for GPUI applications.
//!
//! Primitives deliberately avoid presentation styles. Layout, positioning,
//! colors, sizing, and motion belong to applications or the
//! `gpui-component` façade.

mod a11y_disabled;
pub mod actions;
pub mod animation;
#[doc(hidden)]
pub mod async_util;
mod auto_scroll;
mod button;
mod checkbox;
mod color_picker;
pub mod component_traits;
mod dialog;
mod element_ext;
mod event;
mod focus_trap;
mod geometry;
mod global_state;
mod index_path;
pub mod input;
mod layout_direction;
mod list_settings;
#[cfg(all(target_os = "macos", not(test)))]
mod macos_accessibility;
mod measure;
pub mod motion;
mod observe;
mod overscroll;
pub mod plot;
mod popover;
mod popup;
mod positioner;
mod progress;
mod reduce_motion;
mod reveal_tab_focus;
mod root;
mod scroll_bounce;
mod scrollable_mask;
mod scrollbar;
mod selectable_text;
pub mod selection;
pub mod slider;
mod state_style;
mod styled;
mod switch;
mod table;
pub mod text;
mod text_boundary;
mod text_selection;
mod theme;
pub mod theme_tokens;
mod tooltip;
mod touch_selection;
mod virtual_list;

pub use auto_scroll::AutoScroll;
pub use button::{Button, ButtonStyles};
pub use checkbox::{
    Checkbox, CheckboxIndicator, CheckboxIndicatorStyles, CheckboxState, CheckboxStyles,
};
pub use color_picker::{ColorPickerEvent, ColorPickerState, HslaSliders};
pub use component_traits::FocusableExt;
pub use component_traits::{Disableable, Selectable};
pub use dialog::{
    Dialog, DialogBackdrop, DialogChangeReason, DialogClose, DialogHandle, DialogPopup, DialogTitle,
};
pub use element_ext::ElementExt;
// Shared with `gpui-component`'s rows (menu items, command palette); not a
// public API.
#[doc(hidden)]
pub use a11y_disabled::A11yDisabledExt;
pub use event::{InteractiveElementExt, OngoingScrollExt};
pub use focus_trap::FocusTrapElement;
#[doc(hidden)]
pub use focus_trap::active_focus_trap;
pub use geometry::*;
pub use global_state::{DeferredPopover, GlobalState};
pub use index_path::IndexPath;
pub use input::{Editor, InputBase, InputStyles};
pub use layout_direction::{LayoutDirection, LogicalStyledExt};
pub use list_settings::ListSettings;
#[cfg(all(target_os = "macos", not(test)))]
#[doc(hidden)]
pub use macos_accessibility::install_window_hit_test_forwarder;
#[doc(hidden)]
pub use measure::measurement_enabled;
pub use measure::{Measure, measure, measure_if};
pub use motion::{
    Easing, EasingError, Interpolate, IterationCount, MotionPhase, MotionStatus, MotionValue,
    PlaybackDirection, Presence, PresencePhase, PresenceSample, ReducedMotion, Sequence,
    SequenceSample, SequenceStep, SignedDuration, Spring, SpringError, StepPosition, Timing,
    TimingSample, Transition, TransitionId, spring, transition, transition_with_status,
};
pub use observe::{ObservedElement, ObservedTextElement, TestSupportExt, TestTextExt};
pub use popover::{Popover, PopoverState};
pub use popup::{POPUP_PRIORITY, Popup, TOP_PRIORITY, layer_priority, logical_anchor};
pub use positioner::{Align, Positioner, ResolvedPosition};
pub use progress::{Progress, ProgressIndicator, ProgressTrack};
pub use reduce_motion::apply_system_reduce_motion;
pub use root::{Root, RootPlugin};
pub use scroll_bounce::{ScrollBounce, ScrollBounceMotion};
pub use scrollable_mask::{RoundedFrameCover, ScrollableMask};
pub use scrollbar::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarPlacement, ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
pub use selectable_text::SelectableText;
pub use selection::{SelectionChange, SelectionEvents, SelectionKey};
#[doc(hidden)]
pub use selection::{SelectionModel, SelectionSource};
pub use slider::{Slider, SliderIndicator, SliderThumb, SliderTrack};
pub use state_style::StateStyle;
pub use styled::{RoleOverride, StyledExt, h_flex, v_flex};
pub use switch::{
    Switch, SwitchStyles, SwitchThumb, SwitchThumbStyles, SwitchTrack, SwitchTrackStyles,
};
pub use table::{TableBody, TableCell, TableHead, TableHeader, TableRow};
pub use text::{
    CaretAffinity, InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin, RangeHighlight, RangeHighlightError, RenderedText,
    SelectionFormat, SourceHit, TableData, TaskToggleEvent, Text, TextView, TextViewDefaults,
    TextViewMotion, TextViewPlugin, TextViewSelection, TextViewState, TextViewStyle, html,
    markdown, markdown_ast,
};
pub use text_selection::{
    TextSelection, TextSelectionContentKey, TextSelectionCoverage, TextSelectionEndpoint,
    TextSelectionEvent, TextSelectionHandle, TextSelectionLayer, TextSelectionProjection,
    TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId, TextSelectionSnapshot,
    TextSelectionWindowPoints, TouchHandleLayout,
};
pub use theme::{ScrollbarTheme, Theme, ThemeAppearance};
pub use theme_tokens::{
    ColorTokens, RadiusTokens, SemanticThemeTokens, ShadowTokens, SpacingTokens, TextStyleToken,
    TypographyTokens,
};
pub use tooltip::{
    Tooltip, TooltipDefaults, TooltipOverlay, TooltipPositioner, TooltipRequest, TooltipTransition,
};
pub use touch_selection::{SelectionEdge, TouchHandle, TouchSelectionSnapshot};
#[doc(hidden)]
pub use virtual_list::virtual_list;
pub use virtual_list::{VirtualList, VirtualListScrollHandle, v_virtual_list};

use gpui::App;

/// Initializes global infrastructure owned by the base layer.
pub fn init(cx: &mut App) {
    let _ = Theme::global_mut(cx);
    GlobalState::init(cx);
    reduce_motion::init(cx);
    layout_direction::init(cx);
    dialog::init(cx);
    focus_trap::init(cx);
    popover::init(cx);
    color_picker::init(cx);
    input::init(cx);
    text::init(cx);
    root::init(cx);
}

#[cfg(test)]
mod test_frame;
#[cfg(feature = "test-support")]
pub mod test_support;

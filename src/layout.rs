//! Pure layout math for chrome, vertical tabs, and split view.
//!
//! These helpers do not touch native windows, so unit tests can assert bounds
//! for horizontal and vertical tab layouts, collapsed rails, and split panes.

use crate::config::TabLayout;

/// Height of the tab strip in CSS px (horizontal layout only).
pub const TAB_STRIP_HEIGHT: f64 = 44.0;
/// Height of the toolbar in CSS px.
pub const TOOLBAR_HEIGHT: f64 = 48.0;
/// Height of the bookmarks bar in CSS px.
pub const BOOKMARKS_BAR_HEIGHT: f64 = 32.0;
/// Height of the find-in-page bar in CSS px.
pub const FIND_BAR_HEIGHT: f64 = 42.0;
/// Height of the split-view control bar in CSS px.
pub const SPLIT_BAR_HEIGHT: f64 = 28.0;
/// Height of the reader toolbar in CSS px.
pub const READER_BAR_HEIGHT: f64 = 40.0;
/// Expanded vertical-tabs sidebar width in CSS px.
pub const VERTICAL_SIDEBAR_WIDTH: f64 = 232.0;
/// Collapsed vertical-tabs icon rail width in CSS px.
pub const VERTICAL_RAIL_WIDTH: f64 = 52.0;
/// Draggable split divider width in CSS px.
pub const SPLIT_DIVIDER_WIDTH: f64 = 6.0;
/// Smallest live-page strip worth keeping under a toolbar popover.
pub const MIN_INSET_CONTENT_HEIGHT: f64 = 24.0;
/// Active-pane indicator thickness in CSS px.
pub const SPLIT_INDICATOR_HEIGHT: f64 = 2.0;
/// Smallest allowed split ratio (primary pane share).
pub const MIN_SPLIT_RATIO: f64 = 0.25;
/// Largest allowed split ratio (primary pane share).
pub const MAX_SPLIT_RATIO: f64 = 0.75;
/// Default 50/50 split.
pub const DEFAULT_SPLIT_RATIO: f64 = 0.5;

/// Axis-aligned rectangle in logical (CSS) pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl LayoutRect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width: width.max(1.0),
            height: height.max(1.0),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn right(self) -> f64 {
        self.x + self.width
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    /// True if the two rectangles share any interior area.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// Inputs that affect chrome and content bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutInput {
    pub window_width: f64,
    pub window_height: f64,
    pub tab_layout: TabLayout,
    pub sidebar_collapsed: bool,
    pub bookmarks_bar: bool,
    pub find_open: bool,
    pub split: bool,
    pub split_ratio: f64,
    pub reader_bar: bool,
    /// Active tab is a web page (tab webview visible).
    pub show_content: bool,
    /// A chrome overlay is open (popover, menu, modal, palette, or theme editor).
    pub overlay: bool,
    /// Full-window overlay: hide native tab webviews so they cannot paint over chrome.
    /// Toolbar popovers leave this false and keep the live page visible.
    pub overlay_full: bool,
    /// Bottom edge of a toolbar popover/menu in CSS px from the top of the window.
    /// Used to inset tab webviews so the popover can paint on the chrome underneath.
    pub overlay_bottom: f64,
}

impl Default for LayoutInput {
    fn default() -> Self {
        Self {
            window_width: 1280.0,
            window_height: 820.0,
            tab_layout: TabLayout::Horizontal,
            sidebar_collapsed: false,
            bookmarks_bar: true,
            find_open: false,
            split: false,
            split_ratio: DEFAULT_SPLIT_RATIO,
            reader_bar: false,
            show_content: true,
            overlay: false,
            overlay_full: false,
            overlay_bottom: 0.0,
        }
    }
}

/// Computed chrome and pane rectangles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutResult {
    pub chrome: LayoutRect,
    pub chrome_full_window: bool,
    pub top_height: f64,
    pub sidebar_width: f64,
    pub content: LayoutRect,
    pub primary: LayoutRect,
    pub secondary: Option<LayoutRect>,
    pub divider: Option<LayoutRect>,
}

/// Clamps a split ratio into `0.25..=0.75`. Non-finite values become `0.5`.
pub fn clamp_split_ratio(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        DEFAULT_SPLIT_RATIO
    }
}

/// Sidebar width for the current tab layout.
pub fn sidebar_width(layout: TabLayout, collapsed: bool) -> f64 {
    match layout {
        TabLayout::Horizontal => 0.0,
        TabLayout::Vertical if collapsed => VERTICAL_RAIL_WIDTH,
        TabLayout::Vertical => VERTICAL_SIDEBAR_WIDTH,
    }
}

/// Height of the top chrome (toolbar row stack). Horizontal layout includes the tab strip.
pub fn chrome_top_height(
    layout: TabLayout,
    bookmarks_bar: bool,
    find_open: bool,
    split: bool,
    reader_bar: bool,
) -> f64 {
    let mut h = TOOLBAR_HEIGHT;
    if layout == TabLayout::Horizontal {
        h += TAB_STRIP_HEIGHT;
    }
    if bookmarks_bar {
        h += BOOKMARKS_BAR_HEIGHT;
    }
    if find_open {
        h += FIND_BAR_HEIGHT;
    }
    if split {
        h += SPLIT_BAR_HEIGHT + SPLIT_INDICATOR_HEIGHT;
    }
    if reader_bar {
        h += READER_BAR_HEIGHT;
    }
    h
}

/// Chrome always fills the window.
///
/// Horizontal tabs used to shrink the chrome webview to the toolbar strip and grow it
/// again when a popover opened. On Windows WebView2 that resize paints the newly
/// exposed region white and often fails to composite the popover. Keeping chrome
/// full-window (the same arrangement vertical tabs already use) avoids the resize.
pub fn chrome_covers_full_window(_input: &LayoutInput) -> bool {
    true
}

/// True when remaining live-page height is too small to keep a tab webview visible.
pub fn inset_content_too_short(remaining_height: f64) -> bool {
    remaining_height < MIN_INSET_CONTENT_HEIGHT
}

/// Remaining live-page height after applying a toolbar-popover inset.
pub fn remaining_inset_content_height(input: &LayoutInput) -> f64 {
    let h = input.window_height.max(1.0);
    let top = chrome_top_height(
        input.tab_layout,
        input.bookmarks_bar,
        input.find_open,
        input.split,
        input.reader_bar,
    )
    .min(h - 1.0)
    .max(1.0);
    let y = content_origin_y(top, input);
    (h - y).max(1.0)
}

/// True when native tab webviews must be hidden so a full-window chrome overlay can paint,
/// or when a toolbar popover would leave only a tiny sliver of the live page.
pub fn hides_tab_webviews(input: &LayoutInput) -> bool {
    if input.overlay && input.overlay_full {
        return true;
    }
    popover_insets_tabs(input) && inset_content_too_short(remaining_inset_content_height(input))
}

/// True when a toolbar popover should inset tab webviews instead of hiding them.
pub fn popover_insets_tabs(input: &LayoutInput) -> bool {
    input.overlay && !input.overlay_full
}

/// Top of the live tab webview after applying an optional popover inset.
pub fn content_origin_y(top_height: f64, input: &LayoutInput) -> f64 {
    let top = top_height.max(1.0);
    if !popover_insets_tabs(input) || !input.overlay_bottom.is_finite() {
        return top;
    }
    let window_h = input.window_height.max(1.0);
    let bottom = input.overlay_bottom.max(0.0);
    if bottom > top {
        bottom.min(window_h - 1.0).max(top)
    } else {
        top
    }
}

/// Recomputes pane Y/height after the chrome reports a top height, including popover inset.
pub fn apply_content_origin(result: &mut LayoutResult, input: &LayoutInput, window_height: f64) {
    let y = content_origin_y(result.top_height, input);
    let h = (window_height.max(1.0) - y).max(1.0);
    result.content.y = y;
    result.content.height = h;
    result.primary.y = y;
    result.primary.height = h;
    if let Some(sec) = result.secondary.as_mut() {
        sec.y = y;
        sec.height = h;
    }
    if let Some(div) = result.divider.as_mut() {
        div.y = y;
        div.height = h;
    }
}

/// Computes chrome and tab-webview bounds for one window.
pub fn compute_layout(input: LayoutInput) -> LayoutResult {
    let w = input.window_width.max(1.0);
    let h = input.window_height.max(1.0);
    let sidebar = sidebar_width(input.tab_layout, input.sidebar_collapsed);
    let top = chrome_top_height(
        input.tab_layout,
        input.bookmarks_bar,
        input.find_open,
        input.split,
        input.reader_bar,
    )
    .min(h - 1.0)
    .max(1.0);
    let full = chrome_covers_full_window(&input);
    let chrome = if full {
        LayoutRect::new(0.0, 0.0, w, h)
    } else {
        LayoutRect::new(0.0, 0.0, w, top)
    };

    let content_x = sidebar;
    let content_y = content_origin_y(top, &input);
    let content_w = (w - sidebar).max(1.0);
    let content_h = (h - content_y).max(1.0);
    let content = LayoutRect::new(content_x, content_y, content_w, content_h);

    if input.split && input.show_content && !hides_tab_webviews(&input) {
        let ratio = clamp_split_ratio(input.split_ratio);
        let usable = (content_w - SPLIT_DIVIDER_WIDTH).max(2.0);
        let primary_w = (usable * ratio).max(1.0);
        let secondary_w = (usable - primary_w).max(1.0);
        let primary = LayoutRect::new(content_x, content_y, primary_w, content_h);
        let divider = LayoutRect::new(content_x + primary_w, content_y, SPLIT_DIVIDER_WIDTH, content_h);
        let secondary = LayoutRect::new(
            content_x + primary_w + SPLIT_DIVIDER_WIDTH,
            content_y,
            secondary_w,
            content_h,
        );
        LayoutResult {
            chrome,
            chrome_full_window: full,
            top_height: top,
            sidebar_width: sidebar,
            content,
            primary,
            secondary: Some(secondary),
            divider: Some(divider),
        }
    } else {
        LayoutResult {
            chrome,
            chrome_full_window: full,
            top_height: top,
            sidebar_width: sidebar,
            content,
            primary: content,
            secondary: None,
            divider: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_split_ratio_bounds_and_nan() {
        assert_eq!(clamp_split_ratio(0.5), 0.5);
        assert_eq!(clamp_split_ratio(0.1), MIN_SPLIT_RATIO);
        assert_eq!(clamp_split_ratio(0.9), MAX_SPLIT_RATIO);
        assert_eq!(clamp_split_ratio(f64::NAN), DEFAULT_SPLIT_RATIO);
        assert_eq!(clamp_split_ratio(f64::INFINITY), DEFAULT_SPLIT_RATIO);
    }

    #[test]
    fn horizontal_single_pane_matches_classic_chrome() {
        let r = compute_layout(LayoutInput {
            bookmarks_bar: true,
            find_open: false,
            show_content: true,
            overlay: false,
            ..LayoutInput::default()
        });
        assert_eq!(r.sidebar_width, 0.0);
        assert_eq!(r.top_height, TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + BOOKMARKS_BAR_HEIGHT);
        assert!(r.chrome_full_window);
        assert_eq!(r.chrome.height, 820.0);
        assert_eq!(r.chrome.width, 1280.0);
        assert_eq!(r.primary.x, 0.0);
        assert_eq!(r.primary.y, r.top_height);
        assert_eq!(r.primary.width, 1280.0);
        assert!(r.secondary.is_none());
        assert!(!r.primary.overlaps(LayoutRect::new(0.0, 0.0, 1280.0, r.top_height)));
    }

    #[test]
    fn vertical_sidebar_offsets_content_without_overlap() {
        let r = compute_layout(LayoutInput {
            tab_layout: TabLayout::Vertical,
            sidebar_collapsed: false,
            bookmarks_bar: false,
            show_content: true,
            ..LayoutInput::default()
        });
        assert_eq!(r.sidebar_width, VERTICAL_SIDEBAR_WIDTH);
        assert_eq!(r.top_height, TOOLBAR_HEIGHT);
        assert!(r.chrome_full_window);
        assert_eq!(r.primary.x, VERTICAL_SIDEBAR_WIDTH);
        assert_eq!(r.primary.y, TOOLBAR_HEIGHT);
        assert_eq!(r.primary.width, 1280.0 - VERTICAL_SIDEBAR_WIDTH);
        let sidebar = LayoutRect::new(0.0, 0.0, VERTICAL_SIDEBAR_WIDTH, 820.0);
        assert!(!r.primary.overlaps(sidebar));
        let toolbar = LayoutRect::new(0.0, 0.0, 1280.0, TOOLBAR_HEIGHT);
        assert!(!r.primary.overlaps(toolbar));
    }

    #[test]
    fn collapsed_vertical_rail_is_52px() {
        let r = compute_layout(LayoutInput {
            tab_layout: TabLayout::Vertical,
            sidebar_collapsed: true,
            bookmarks_bar: false,
            ..LayoutInput::default()
        });
        assert_eq!(r.sidebar_width, VERTICAL_RAIL_WIDTH);
        assert_eq!(r.primary.x, VERTICAL_RAIL_WIDTH);
        assert_eq!(sidebar_width(TabLayout::Vertical, true), 52.0);
        assert_eq!(sidebar_width(TabLayout::Vertical, false), 232.0);
        assert_eq!(sidebar_width(TabLayout::Horizontal, false), 0.0);
    }

    #[test]
    fn split_bounds_horizontal_and_vertical() {
        let h = compute_layout(LayoutInput {
            split: true,
            split_ratio: 0.5,
            bookmarks_bar: false,
            show_content: true,
            ..LayoutInput::default()
        });
        assert!(h.chrome_full_window);
        let secondary = h.secondary.expect("secondary pane");
        let divider = h.divider.expect("divider");
        assert_eq!(h.primary.y, h.top_height);
        assert_eq!(secondary.y, h.top_height);
        assert!(!h.primary.overlaps(secondary));
        assert!(!h.primary.overlaps(divider));
        assert!(!secondary.overlaps(divider));
        assert!((h.primary.width - secondary.width).abs() < 1.5);

        let v = compute_layout(LayoutInput {
            tab_layout: TabLayout::Vertical,
            split: true,
            split_ratio: 0.4,
            bookmarks_bar: true,
            find_open: true,
            show_content: true,
            ..LayoutInput::default()
        });
        let v_sec = v.secondary.expect("vertical secondary");
        assert_eq!(v.primary.x, VERTICAL_SIDEBAR_WIDTH);
        assert!(v_sec.x > v.primary.x);
        assert!(!v.primary.overlaps(v_sec));
        let sidebar = LayoutRect::new(0.0, 0.0, VERTICAL_SIDEBAR_WIDTH, 820.0);
        assert!(!v.primary.overlaps(sidebar));
        assert!(!v_sec.overlaps(sidebar));
        assert_eq!(
            v.top_height,
            TOOLBAR_HEIGHT
                + BOOKMARKS_BAR_HEIGHT
                + FIND_BAR_HEIGHT
                + SPLIT_BAR_HEIGHT
                + SPLIT_INDICATOR_HEIGHT
        );
    }

    #[test]
    fn split_ratio_is_applied_and_clamped() {
        let r = compute_layout(LayoutInput {
            split: true,
            split_ratio: 0.1,
            bookmarks_bar: false,
            ..LayoutInput::default()
        });
        let usable = 1280.0 - SPLIT_DIVIDER_WIDTH;
        assert!((r.primary.width - usable * MIN_SPLIT_RATIO).abs() < 1.0);
    }

    #[test]
    fn overlay_and_internal_pages_expand_chrome() {
        let overlay = compute_layout(LayoutInput {
            overlay: true,
            overlay_full: true,
            show_content: true,
            bookmarks_bar: false,
            ..LayoutInput::default()
        });
        assert!(overlay.chrome_full_window);
        assert!(hides_tab_webviews(&LayoutInput {
            overlay: true,
            overlay_full: true,
            show_content: true,
            ..LayoutInput::default()
        }));
        let internal = compute_layout(LayoutInput {
            show_content: false,
            bookmarks_bar: false,
            ..LayoutInput::default()
        });
        assert!(internal.chrome_full_window);
        assert_eq!(internal.chrome.height, 820.0);
        let horizontal_live = compute_layout(LayoutInput {
            bookmarks_bar: false,
            show_content: true,
            overlay: false,
            ..LayoutInput::default()
        });
        assert!(horizontal_live.chrome_full_window);
        assert_eq!(horizontal_live.chrome.height, 820.0);
    }

    #[test]
    fn popover_insets_live_page_horizontal_vertical_and_split() {
        let closed = compute_layout(LayoutInput {
            bookmarks_bar: true,
            show_content: true,
            overlay: false,
            ..LayoutInput::default()
        });
        let popover_bottom = closed.top_height + 220.0;
        let open = compute_layout(LayoutInput {
            bookmarks_bar: true,
            show_content: true,
            overlay: true,
            overlay_full: false,
            overlay_bottom: popover_bottom,
            ..LayoutInput::default()
        });
        assert!(open.chrome_full_window);
        assert!(!hides_tab_webviews(&LayoutInput {
            overlay: true,
            overlay_full: false,
            overlay_bottom: popover_bottom,
            show_content: true,
            ..LayoutInput::default()
        }));
        assert_eq!(open.primary.y, popover_bottom);
        assert_eq!(open.primary.height, 820.0 - popover_bottom);
        assert!(open.primary.height > 1.0);
        assert!(open.primary.y > closed.primary.y);
        let restored = compute_layout(LayoutInput {
            bookmarks_bar: true,
            show_content: true,
            overlay: false,
            overlay_bottom: 0.0,
            ..LayoutInput::default()
        });
        assert_eq!(restored.primary.y, closed.primary.y);
        assert_eq!(restored.primary.height, closed.primary.height);

        let vertical = compute_layout(LayoutInput {
            tab_layout: TabLayout::Vertical,
            bookmarks_bar: false,
            show_content: true,
            overlay: true,
            overlay_full: false,
            overlay_bottom: TOOLBAR_HEIGHT + 180.0,
            ..LayoutInput::default()
        });
        assert_eq!(vertical.primary.x, VERTICAL_SIDEBAR_WIDTH);
        assert_eq!(vertical.primary.y, TOOLBAR_HEIGHT + 180.0);
        let sidebar = LayoutRect::new(0.0, 0.0, VERTICAL_SIDEBAR_WIDTH, 820.0);
        assert!(!vertical.primary.overlaps(sidebar));

        let split = compute_layout(LayoutInput {
            split: true,
            split_ratio: 0.5,
            bookmarks_bar: false,
            show_content: true,
            overlay: true,
            overlay_full: false,
            overlay_bottom: TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + 160.0,
            ..LayoutInput::default()
        });
        let secondary = split.secondary.expect("split stays open under a toolbar popover");
        let divider = split.divider.expect("divider stays under a toolbar popover");
        assert_eq!(split.primary.y, TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + 160.0);
        assert_eq!(secondary.y, split.primary.y);
        assert_eq!(divider.y, split.primary.y);
        assert!(!split.primary.overlaps(secondary));
        assert!(!split.primary.overlaps(divider));
    }

    #[test]
    fn full_overlay_keeps_split_hidden_from_tab_webviews() {
        let input = LayoutInput {
            split: true,
            overlay: true,
            overlay_full: true,
            show_content: true,
            bookmarks_bar: false,
            ..LayoutInput::default()
        };
        assert!(hides_tab_webviews(&input));
        let r = compute_layout(input);
        assert!(r.chrome_full_window);
        assert!(r.secondary.is_none());
    }

    #[test]
    fn popover_below_chrome_does_not_shrink_past_window() {
        let input = LayoutInput {
            overlay: true,
            overlay_full: false,
            overlay_bottom: 10_000.0,
            bookmarks_bar: false,
            show_content: true,
            window_height: 400.0,
            ..LayoutInput::default()
        };
        let r = compute_layout(input);
        assert_eq!(r.primary.y, 399.0);
        assert_eq!(r.primary.height, 1.0);
        assert!(hides_tab_webviews(&input));
        let no_inset = content_origin_y(
            92.0,
            &LayoutInput {
                overlay: true,
                overlay_full: false,
                overlay_bottom: 40.0,
                ..LayoutInput::default()
            },
        );
        assert_eq!(no_inset, 92.0);
    }

    #[test]
    fn tall_popover_hides_tab_when_remaining_page_is_under_24px() {
        let short = LayoutInput {
            overlay: true,
            overlay_full: false,
            overlay_bottom: 820.0 - 23.0,
            bookmarks_bar: false,
            show_content: true,
            window_height: 820.0,
            ..LayoutInput::default()
        };
        assert_eq!(remaining_inset_content_height(&short), 23.0);
        assert!(inset_content_too_short(23.0));
        assert!(hides_tab_webviews(&short));

        let keep = LayoutInput {
            overlay_bottom: 820.0 - 24.0,
            ..short
        };
        assert_eq!(remaining_inset_content_height(&keep), 24.0);
        assert!(!inset_content_too_short(24.0));
        assert!(!hides_tab_webviews(&keep));
        let kept = compute_layout(keep);
        assert_eq!(kept.primary.height, 24.0);
        assert!(!hides_tab_webviews(&LayoutInput {
            overlay: true,
            overlay_full: false,
            overlay_bottom: TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + 220.0,
            bookmarks_bar: false,
            show_content: true,
            ..LayoutInput::default()
        }));
    }

    #[test]
    fn split_geometry_is_kept_when_reader_bar_is_on() {
        let r = compute_layout(LayoutInput {
            split: true,
            split_ratio: 0.5,
            reader_bar: true,
            bookmarks_bar: false,
            show_content: true,
            overlay: false,
            ..LayoutInput::default()
        });
        let secondary = r.secondary.expect("split panes remain when one pane is in reader view");
        assert!(r.divider.is_some());
        assert!(!r.primary.overlaps(secondary));
        assert!(r.chrome_full_window);
        assert_eq!(
            r.top_height,
            TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + SPLIT_BAR_HEIGHT + SPLIT_INDICATOR_HEIGHT + READER_BAR_HEIGHT
        );
    }

    #[test]
    fn horizontal_chrome_keeps_tab_strip_after_split_closes() {
        let open = chrome_top_height(TabLayout::Horizontal, true, false, true, false);
        let closed = chrome_top_height(TabLayout::Horizontal, true, false, false, false);
        assert_eq!(open - closed, SPLIT_BAR_HEIGHT + SPLIT_INDICATOR_HEIGHT);
        assert_eq!(closed, TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT + BOOKMARKS_BAR_HEIGHT);
        assert!(closed >= TAB_STRIP_HEIGHT);
    }

    #[test]
    fn find_bar_increases_top_height() {
        let closed = chrome_top_height(TabLayout::Horizontal, true, false, false, false);
        let open = chrome_top_height(TabLayout::Horizontal, true, true, false, false);
        assert_eq!(open - closed, FIND_BAR_HEIGHT);
    }
}

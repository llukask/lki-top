//! Pieces every tile uses: the tile itself and its heading and figures,
//! the character grid that columns are measured in, and number
//! formatting.

use std::time::Duration;

use gpui::{
    Action, Context, Div, ElementId, FontWeight, Hsla, SharedString, Stateful, Task, div,
    prelude::*, px, relative,
};

use crate::history::History;
use crate::theme::{Headings, Theme};

pub const ROW_HEIGHT: f32 = 18.0;
/// Approximate advance of one character of [`crate::theme::Fonts::mono`]
/// at `text_xs`. Column widths in monospace parts, like the process
/// table, are given in characters so they line up.
const CH: f32 = 7.4;

pub fn chars(count: f32) -> gpui::Pixels {
    px(count * CH)
}

/// Corner radius of a tile. Content that runs to a tile's edge, like the
/// CPU graph, stays this far from the bottom: gpui clips to rectangles,
/// not to rounded corners.
pub const TILE_RADIUS: f32 = 12.0;
pub const TILE_PADDING: f32 = 18.0;

/// One tile of the dashboard: a raised surface with no border.
pub fn tile(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .min_h_0()
        .gap_3()
        .p(px(TILE_PADDING))
        .rounded(px(TILE_RADIUS))
        .bg(theme.surface)
        .text_color(theme.text)
        .overflow_hidden()
}

/// A tile's small heading in its box color, the way the theme asks for
/// it (see [`Headings`]).
pub fn heading(theme: &Theme, accent: Hsla, text: impl Into<SharedString>) -> Div {
    let (marker, color) = match theme.headings {
        Headings::Tinted => (None, accent),
        Headings::Marked => (Some(marker(accent)), theme.muted),
    };
    // The label truncates inside a row of its own: gpui lays truncated
    // text out at its narrowest when its width comes from a column's
    // stretch, which leaves only the ellipsis.
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .text_color(color)
        .children(marker)
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(text.into()),
        )
}

/// A small square of color, for a heading or a legend entry.
pub fn marker(color: Hsla) -> Div {
    marker_space().rounded(px(2.0)).bg(color)
}

/// The room a [`marker`] takes, left empty.
pub fn marker_space() -> Div {
    div().size(px(8.0)).flex_shrink_0()
}

/// A number set large, with its unit beside it at less than half the
/// size, in the muted color. A unit that is a word is spaced off, a
/// symbol like `%` isn't.
pub fn figure(theme: &Theme, size: f32, value: impl Into<SharedString>, unit: &str) -> Div {
    let unit_size = (size * 0.45).max(12.0);
    // gpui's layout doesn't know where text baselines are, so aligning
    // the two "by baseline" aligns their bottoms instead, and the smaller
    // text sits low. At a line height of 1 the baseline of common sans
    // fonts is about 0.14 of the font size above the bottom; lifting the
    // unit by the difference puts both on one baseline.
    let lift = 0.14 * (size - unit_size);
    let spaced = unit.starts_with(char::is_alphanumeric);
    div()
        .flex()
        .items_end()
        .line_height(relative(1.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(
            div()
                .text_size(px(size))
                .text_color(theme.title)
                .child(value.into()),
        )
        .when(!unit.is_empty(), |figure| {
            figure.child(
                div()
                    .when(spaced, |unit| unit.pl(px(unit_size * 0.3)))
                    .pb(px(lift))
                    .text_size(px(unit_size))
                    .text_color(theme.muted)
                    .child(unit.to_owned()),
            )
        })
}

/// A muted label over a value, both right-aligned, for the readings
/// beside a tile's main figure.
pub fn reading(theme: &Theme, label: &'static str, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap_0p5()
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(label),
        )
        .child(
            div()
                .text_size(px(20.0))
                .line_height(relative(1.2))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.title)
                .child(value.into()),
        )
}

/// A `label  value` line, label muted on the left, value on the right.
pub fn fact_line(theme: &Theme, label: impl IntoElement, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .justify_between()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(theme.muted)
                .child(label),
        )
        .child(div().flex_shrink_0().child(value.into()))
}

/// Text that reacts to the pointer. The key hints on screen are buttons
/// for what their keys do, so the mouse reaches everything the keyboard
/// does.
pub fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let highlight = theme.highlight;
    div()
        .id(id)
        .cursor_pointer()
        .hover(move |style| style.text_color(highlight))
        .child(text.into())
}

/// A [`button`] that dispatches `action` as its key would. The action
/// starts at the focused element and bubbles up like a key's, so it
/// reaches the process box's handlers as well as the root view's.
pub fn action_button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    action: impl Action,
    theme: &Theme,
) -> Stateful<Div> {
    button(id, text, theme).on_click(move |_, window, cx| {
        window.dispatch_action(action.boxed_clone(), cx);
    })
}

/// How long a [`Notice`] stays up.
const NOTICE_DURATION: Duration = Duration::from_secs(5);

/// A message for the user that clears itself after a few seconds. A new
/// notice replaces the old one and drops its timer with it, so an old
/// timer never clears a newer message.
pub struct Notice {
    pub text: SharedString,
    _expiry: Task<()>,
}

impl Notice {
    /// `slot` is the view's field the notice lives in, for the timer to
    /// clear.
    pub fn new<V: 'static>(
        text: impl Into<SharedString>,
        cx: &mut Context<V>,
        slot: fn(&mut V) -> &mut Option<Notice>,
    ) -> Self {
        let expiry = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_DURATION).await;
            // Fails only when the view is gone, along with its notice.
            this.update(cx, |view, cx| {
                *slot(view) = None;
                cx.notify();
            })
            .ok();
        });
        Self {
            text: text.into(),
            _expiry: expiry,
        }
    }
}

/// The line beside a graph that is scaled to its own recent peak: what
/// the graph shows on the left, and on the right the rate its full
/// height stands for. Without it the height of a spike says nothing.
pub fn graph_label(theme: &Theme, series: impl IntoElement, full_scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .justify_between()
        .gap_2()
        .text_size(px(12.0))
        .child(div().min_w_0().truncate().child(series))
        .child(
            div()
                .flex_shrink_0()
                .text_color(theme.muted)
                .child(format!("max {}/s", short_bytes(full_scale as u64))),
        )
}

pub fn share(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        0.0
    } else {
        part as f32 / whole as f32
    }
}

/// The last `window` samples divided by their peak, which never drops
/// below `floor`, and that peak.
pub fn scaled(history: &History, window: usize, floor: f32) -> (Vec<f32>, f32) {
    let peak = history.tail(window).fold(floor, f32::max);
    (
        history.tail(window).map(|value| value / peak).collect(),
        peak,
    )
}

pub fn bytes(count: u64) -> String {
    humansize::format_size(count, humansize::BINARY.decimal_places(1))
}

/// `count` as a number in the binary unit that suits `scale`, and that
/// unit, for showing amounts against a total in one unit: `21.4` and
/// `GiB` for 21.4 GiB of 62.7 GiB.
pub fn bytes_in(count: u64, scale: u64) -> (String, &'static str) {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut unit = 0;
    let mut divisor = 1.0_f64;
    while scale as f64 / divisor >= 1024.0 && unit < UNITS.len() - 1 {
        divisor *= 1024.0;
        unit += 1;
    }
    let value = count as f64 / divisor;
    let number = if unit == 0 || value >= 100.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    (number, UNITS[unit])
}

/// Sizes in btop's terse style, e.g. `1.5G` or `16G`, for tight rows.
pub fn short_bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    let mut value = count as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value < 10.0 && unit > 0 {
        format!("{value:.1}{}", UNITS[unit])
    } else {
        format!("{value:.0}{}", UNITS[unit])
    }
}

/// `1d 4h 21m`, or `4h 21m` under a day.
pub fn duration(secs: u64) -> String {
    let (days, hours, minutes) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60);
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else {
        format!("{hours}h {minutes}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_take_the_unit_of_their_total() {
        const GIB: u64 = 1 << 30;
        let total = 62 * GIB + GIB * 7 / 10;
        assert_eq!(bytes_in(total, total), ("62.7".into(), "GiB"));
        assert_eq!(bytes_in(GIB / 2, total), ("0.5".into(), "GiB"));
        assert_eq!(bytes_in(466 * GIB, 466 * GIB), ("466".into(), "GiB"));
        assert_eq!(bytes_in(900, 900), ("900".into(), "B"));
        assert_eq!(bytes_in(3 << 20, 3 << 20), ("3.0".into(), "MiB"));
    }
}

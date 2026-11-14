//! The memory tile: how much is used, one bar split into used, cached
//! and free, and a legend with the amounts.
//!
//! TODO: memory history graphs, which btop has, have no place in the
//! tile.

use gpui::{Div, Hsla, div, prelude::*, px, relative};

use crate::sample::MemorySample;
use crate::theme::Theme;
use crate::ui::{bytes, bytes_in, fact_line, figure, heading, marker, marker_space, share, tile};

/// The narrowest a legend entry gets before the legend goes down to one
/// entry a line. Room for `Cached  55.5 GiB`; a longer label like
/// `Available` truncates a little rather than make the tile taller.
const LEGEND_ENTRY_WIDTH: f32 = 128.0;

pub fn memory_tile(memory: MemorySample, theme: &Theme) -> Div {
    let (used, unit) = bytes_in(memory.used, memory.total);
    let (total, _) = bytes_in(memory.total, memory.total);

    // Cached memory counts as available, so it can overlap free memory
    // in the kernel's books. Used and cached are clamped into the bar and
    // free takes whatever is left.
    let used_share = share(memory.used, memory.total).min(1.0);
    let cached_share = share(memory.cached.unwrap_or(0), memory.total).min(1.0 - used_share);
    let segment = |fraction: f32, color: Hsla| {
        div()
            .h_full()
            .w(relative(fraction))
            .flex_shrink_0()
            .bg(color)
    };
    let bar = div()
        .flex()
        .gap(px(2.0))
        .h(px(14.0))
        .flex_shrink_0()
        .rounded(px(7.0))
        .overflow_hidden()
        .child(segment(used_share, theme.used.swatch()))
        .when(memory.cached.is_some(), |bar| {
            bar.child(segment(cached_share, theme.cached.swatch()))
        })
        .child(div().flex_1().h_full().bg(theme.free.swatch()));

    let legend = MemoryStat::ALL
        .iter()
        .filter(|stat| stat.applies(memory))
        .map(|&stat| {
            let label = div()
                .flex()
                .items_center()
                .gap_2()
                // An empty square where there is no marker, so the
                // labels in a column line up.
                .child(stat.swatch(theme).map_or_else(marker_space, marker))
                .child(stat.label());
            fact_line(theme, label, stat.amount(memory))
                .flex_1()
                .flex_basis(px(LEGEND_ENTRY_WIDTH))
                .min_w_0()
        });

    tile(theme)
        .child(heading(theme, theme.mem_box, "Memory"))
        .child(figure(theme, 40.0, used, &format!("of {total} {unit}")))
        .child(bar)
        // Two entries to a line where they fit, one where they don't.
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_3()
                .gap_y_1p5()
                .children(legend),
        )
}

/// A memory reading in the legend.
#[derive(Debug, Clone, Copy)]
enum MemoryStat {
    Used,
    Cached,
    Free,
    Available,
    Swap,
}

impl MemoryStat {
    /// Legend order, two to a row: the bar's three segments first.
    const ALL: [Self; 5] = [
        Self::Used,
        Self::Cached,
        Self::Free,
        Self::Available,
        Self::Swap,
    ];

    /// Cached needs `/proc/meminfo` and swap needs a swap device.
    fn applies(self, memory: MemorySample) -> bool {
        match self {
            Self::Cached => memory.cached.is_some(),
            Self::Swap => memory.swap_total > 0,
            Self::Used | Self::Available | Self::Free => true,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Used => "Used",
            Self::Cached => "Cached",
            Self::Free => "Free",
            Self::Available => "Available",
            Self::Swap => "Swap",
        }
    }

    fn amount(self, memory: MemorySample) -> String {
        match self {
            Self::Used => bytes(memory.used),
            Self::Cached => bytes(memory.cached.unwrap_or(0)),
            Self::Free => bytes(memory.free),
            Self::Available => bytes(memory.available),
            Self::Swap => {
                let (used, unit) = bytes_in(memory.swap_used, memory.swap_total);
                let (total, _) = bytes_in(memory.swap_total, memory.swap_total);
                format!("{used} of {total} {unit}")
            }
        }
    }

    /// The color of its segment in the bar, for the readings that have
    /// one, which its legend marker repeats.
    fn swatch(self, theme: &Theme) -> Option<Hsla> {
        match self {
            Self::Used => Some(theme.used.swatch()),
            Self::Cached => Some(theme.cached.swatch()),
            Self::Free => Some(theme.free.swatch()),
            Self::Available | Self::Swap => None,
        }
    }
}

//! The CPU tile, with total usage over time, and the threads tile, with
//! each logical core's recent usage.

use gpui::{Div, div, prelude::*, px};

use crate::graph::{GraphStyle, Grow, core_grid, graph};
use crate::history::History;
use crate::sample::Snapshot;
use crate::theme::Theme;
use crate::ui::{TILE_PADDING, TILE_RADIUS, figure, heading, reading, tile};

/// Ten minutes at one sample a second, wider than any graph on a 4K
/// screen at 4 px per sample.
const HISTORY_LEN: usize = 600;
/// Per-core history: 300 samples fill a 600 px cell at the 2 px per
/// sample of [`core_grid`]. Cells only get that wide with a handful of
/// cores on a large screen; narrower cells show the newest part.
const CORE_HISTORY_LEN: usize = 300;
/// A core counts as busy in the threads tile's summary from here on.
const BUSY: f32 = 0.7;

pub struct CpuBox {
    total: History,
    /// One per logical core, created with the first snapshot.
    cores: Vec<History>,
}

impl CpuBox {
    pub fn new() -> Self {
        Self {
            total: History::new(HISTORY_LEN),
            cores: Vec::new(),
        }
    }

    pub fn ingest(&mut self, snapshot: &Snapshot) {
        self.total.push(snapshot.cpu.total);
        let cores = &snapshot.cpu.per_core;
        self.cores
            .resize_with(cores.len(), || History::new(CORE_HISTORY_LEN));
        for (history, &usage) in self.cores.iter_mut().zip(cores) {
            history.push(usage);
        }
    }

    /// The total as a large figure over its history graph, which runs to
    /// the tile's sides.
    pub fn render(&self, snapshot: &Snapshot, theme: &Theme) -> Div {
        let cpu = &snapshot.cpu;
        let brand = short_brand(&cpu.brand);
        let title = if brand.is_empty() {
            "CPU".to_owned()
        } else {
            format!("CPU · {brand}")
        };
        let readings = div()
            .flex()
            .flex_shrink_0()
            .gap_6()
            .children(
                cpu.temperature_c
                    .map(|celsius| reading(theme, "Temperature", format!("{celsius:.0} °C"))),
            )
            .child(reading(
                theme,
                "Clock",
                format!("{:.2} GHz", cpu.frequency_mhz as f32 / 1000.0),
            ));
        tile(theme)
            .px_0()
            .pb_0()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_start()
                    .gap_4()
                    .px(px(TILE_PADDING))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
                            .child(heading(theme, theme.cpu_box, title))
                            .child(figure(
                                theme,
                                72.0,
                                format!("{:.0}", cpu.total * 100.0),
                                "%",
                            )),
                    )
                    .child(readings),
            )
            .child(div().flex_1().min_h_0().mb(px(TILE_RADIUS)).child(graph(
                self.total.tail(HISTORY_LEN).collect(),
                theme.cpu,
                GraphStyle::large(Grow::Up, theme.grid),
            )))
    }

    /// One sparkline per logical core.
    ///
    /// TODO: the cells carry no core number or percentage. At 32 cores
    /// a cell is about 40 px wide, too small for text that doesn't cover
    /// the line; a tooltip per cell could bring them back.
    pub fn render_threads(&self, snapshot: &Snapshot, theme: &Theme) -> Div {
        let cores = &snapshot.cpu.per_core;
        let busy = cores.iter().filter(|&&usage| usage >= BUSY).count();
        tile(theme)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(heading(theme, theme.cpu_box, "Threads"))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child(format!(
                                "{busy} of {} above {:.0}%",
                                cores.len(),
                                BUSY * 100.0
                            )),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(core_grid(
                    self.cores
                        .iter()
                        .map(|history| history.tail(CORE_HISTORY_LEN).collect())
                        .collect(),
                    theme.cpu,
                    theme.ground,
                )),
            )
    }
}

/// The CPU's model name without trademark signs, which take room in the
/// heading and say nothing: `13th Gen Intel(R) Core(TM) i7-13700K`
/// becomes `13th Gen Intel Core i7-13700K`.
fn short_brand(brand: &str) -> String {
    brand
        .split_whitespace()
        .map(|word| {
            ["(R)", "(TM)", "(tm)"]
                .iter()
                .fold(word.to_owned(), |word, mark| word.replace(mark, ""))
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brands_lose_trademark_signs() {
        assert_eq!(
            short_brand("13th Gen Intel(R) Core(TM) i7-13700K"),
            "13th Gen Intel Core i7-13700K"
        );
        assert_eq!(
            short_brand("AMD Ryzen 9 7950X 16-Core Processor"),
            "AMD Ryzen 9 7950X 16-Core Processor"
        );
    }
}

//! The power tile: what the power supply delivers, over time and split
//! into the GPUs' share and the rest. A machine without a supported
//! power supply has no such tile.

use gpui::{Div, Hsla, div, prelude::*, px, relative};

use crate::graph::{GraphStyle, Grow, graph};
use crate::history::History;
use crate::sample::Snapshot;
use crate::theme::Theme;
use crate::ui::{fact_line, figure, heading, marker, scaled, tile};

/// Samples the output graph shows, stretched to its width.
const WINDOW: usize = 120;
/// Keeps the ripple of an idle machine from filling the graph.
const FLOOR_W: f32 = 100.0;
const GRAPH_MIN_HEIGHT: f32 = 44.0;

pub struct PowerBox {
    output: History,
}

impl PowerBox {
    pub fn new() -> Self {
        Self {
            output: History::new(WINDOW),
        }
    }

    pub fn ingest(&mut self, snapshot: &Snapshot) {
        if let Some(psu) = &snapshot.psu {
            self.output.push(psu.output_w);
        }
    }

    /// The output as a figure over its graph, then who draws it, then
    /// the unit's own readings.
    pub fn render(&self, snapshot: &Snapshot, theme: &Theme) -> Option<Div> {
        let psu = snapshot.psu.as_ref()?;
        let (output, full_scale) = scaled(&self.output, WINDOW, FLOOR_W);
        // "of" the rating where the model is known. What the unit draws
        // from the wall is more, by its efficiency, and the driver
        // doesn't report that.
        let unit = psu
            .rating_w
            .map_or("W out".to_owned(), |rating| format!("of {rating:.0} W"));

        // The GPUs measure their own draw, so the supply's output splits
        // into their share and everything else: board, CPU, drives, fans.
        let gpu_w: Option<f32> = snapshot
            .gpus
            .iter()
            .map(|gpu| gpu.power_w)
            .sum::<Option<f32>>()
            .filter(|_| !snapshot.gpus.is_empty());
        let split = gpu_w.map(|gpu_w| {
            let gpu_w = gpu_w.min(psu.output_w);
            let gpu_color = theme.cached.swatch();
            let rest_color = theme.free.swatch();
            let entry = |color: Hsla, label: &'static str, watts: f32| {
                let label = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(marker(color))
                    .child(label);
                fact_line(theme, label, format!("{watts:.0} W"))
                    .flex_1()
                    .min_w_0()
            };
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .gap(px(2.0))
                        .h(px(8.0))
                        .rounded(px(4.0))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(gpu_w / psu.output_w.max(1.0)))
                                .flex_shrink_0()
                                .bg(gpu_color),
                        )
                        .child(div().flex_1().h_full().bg(rest_color)),
                )
                .child(
                    div()
                        .flex()
                        .gap_5()
                        .child(entry(gpu_color, "GPU", gpu_w))
                        .child(entry(rest_color, "Rest", psu.output_w - gpu_w)),
                )
        });

        let mut facts = Vec::new();
        if !psu.rails.is_empty() {
            let (labels, watts): (Vec<_>, Vec<_>) = psu
                .rails
                .iter()
                .map(|&(label, watts)| (label, format!("{watts:.0}")))
                .unzip();
            facts.push(fact_line(
                theme,
                format!("Rails {}", labels.join(" · ")),
                format!("{} W", watts.join(" · ")),
            ));
        }
        let temperatures: Vec<String> =
            [("", psu.temperature_c), ("case ", psu.case_temperature_c)]
                .into_iter()
                .filter_map(|(label, celsius)| Some(format!("{label}{:.0} °C", celsius?)))
                .collect();
        if !temperatures.is_empty() {
            facts.push(fact_line(theme, "Temperature", temperatures.join(" · ")));
        }
        facts.extend(psu.fan_rpm.map(|rpm| {
            let fan = if rpm == 0.0 {
                "off".to_owned()
            } else {
                format!("{rpm:.0} rpm")
            };
            fact_line(theme, "Fan", fan)
        }));

        Some(
            tile(theme)
                // btop themes have no color for a power box, so the
                // heading takes the cpu box's, like the GPU tile.
                .child(heading(
                    theme,
                    theme.cpu_box,
                    psu.model
                        .map_or("Power".to_owned(), |model| format!("Power · {model}")),
                ))
                .child(figure(theme, 40.0, format!("{:.0}", psu.output_w), &unit))
                .child(div().flex_1().min_h(px(GRAPH_MIN_HEIGHT)).child(graph(
                    output,
                    theme.cpu,
                    GraphStyle::large(Grow::Up, theme.grid).fitted(WINDOW).axis(
                        full_scale,
                        theme.grid,
                        theme.muted,
                        |watts| format!("{watts:.0} W"),
                    ),
                )))
                .children(split)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap_1()
                        .children(facts),
                ),
        )
    }
}

//! The GPU tile: each GPU's usage over time, VRAM, temperature and
//! power. A machine without a GPU has no such tile.

use gpui::{Div, div, prelude::*, px};

use crate::gpu::GpuSample;
use crate::graph::{GraphStyle, Grow, graph, meter};
use crate::history::History;
use crate::theme::Theme;
use crate::ui::{bytes_in, fact_line, figure, heading, share, tile};

/// Ten minutes at one sample a second, like the CPU graph.
const HISTORY_LEN: usize = 600;
const GRAPH_MIN_HEIGHT: f32 = 44.0;

pub struct GpuBox {
    /// Usage per GPU, in the order the snapshot lists them.
    usage: Vec<History>,
}

impl GpuBox {
    pub fn new() -> Self {
        Self { usage: Vec::new() }
    }

    pub fn ingest(&mut self, gpus: &[GpuSample]) {
        self.usage
            .resize_with(gpus.len(), || History::new(HISTORY_LEN));
        for (history, gpu) in self.usage.iter_mut().zip(gpus) {
            history.push(gpu.usage);
        }
    }

    /// Per GPU its usage as a figure, the usage graph, and its facts.
    /// Several GPUs share the height.
    pub fn render(&self, gpus: &[GpuSample], theme: &Theme) -> Option<Div> {
        if gpus.is_empty() {
            return None;
        }
        let single = gpus.len() == 1;
        let sections = gpus.iter().enumerate().map(|(index, gpu)| {
            let title = if single {
                "GPU".to_owned()
            } else {
                format!("GPU {index}")
            };
            let history = self
                .usage
                .get(index)
                .map_or_else(Vec::new, |history| history.tail(HISTORY_LEN).collect());
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap_3()
                // btop themes have no color for a GPU box. btop draws the
                // GPU inside the cpu box, so the heading takes that box's
                // color.
                .child(heading(theme, theme.cpu_box, title))
                .child(figure(
                    theme,
                    if single { 40.0 } else { 28.0 },
                    format!("{:.0}", gpu.usage * 100.0),
                    "%",
                ))
                .child(div().flex_1().min_h(px(GRAPH_MIN_HEIGHT)).child(graph(
                    history,
                    theme.cpu,
                    GraphStyle::large(Grow::Up, theme.grid),
                )))
                .child(facts(gpu, theme))
        });
        Some(tile(theme).children(sections))
    }
}

/// VRAM with a bar for how full it is, then temperature and power where
/// the driver reports them.
fn facts(gpu: &GpuSample, theme: &Theme) -> Div {
    let (used, unit) = bytes_in(gpu.vram_used, gpu.vram_total);
    let (total, _) = bytes_in(gpu.vram_total, gpu.vram_total);
    let power = gpu.power_w.map(|watts| {
        let power = match gpu.power_cap_w {
            Some(cap) => format!("{watts:.0} of {cap:.0} W"),
            None => format!("{watts:.0} W"),
        };
        fact_line(theme, "Power", power)
    });
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_1()
        .child(div().h(px(6.0)).mb_1().child(meter(
            share(gpu.vram_used, gpu.vram_total),
            theme.used,
            theme.meter_empty,
        )))
        .child(fact_line(
            theme,
            "VRAM",
            format!("{used} of {total} {unit}"),
        ))
        .children(
            gpu.temperature_c
                .map(|celsius| fact_line(theme, "Temperature", format!("{celsius:.0} °C"))),
        )
        .children(power)
}

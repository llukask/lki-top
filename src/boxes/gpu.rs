//! The GPU tile: each GPU's usage, VRAM, temperature and power. A
//! machine without a GPU has no such tile.

use gpui::{Div, div, prelude::*};

use crate::gpu::GpuSample;
use crate::theme::Theme;
use crate::ui::{bytes_in, fact_line, figure, heading, tile};

/// The figures sit at the top and the facts at the bottom, with the
/// slack between them.
pub fn gpu_tile(gpus: &[GpuSample], theme: &Theme) -> Option<Div> {
    // btop themes have no color for a GPU box. btop draws the GPU inside
    // the cpu box, so the heading takes that box's color.
    let label = |text: String| heading(theme, theme.cpu_box, text);
    let facts = |lines: Vec<Div>| div().flex().flex_col().gap_1().children(lines);
    let gpu_facts = |gpu: &GpuSample| {
        let (used, unit) = bytes_in(gpu.vram_used, gpu.vram_total);
        let (total, _) = bytes_in(gpu.vram_total, gpu.vram_total);
        let mut lines = vec![fact_line(
            theme,
            "VRAM",
            format!("{used} of {total} {unit}"),
        )];
        lines.extend(
            gpu.temperature_c
                .map(|celsius| fact_line(theme, "Temperature", format!("{celsius:.0} °C"))),
        );
        lines.extend(gpu.power_w.map(|watts| {
            let power = match gpu.power_cap_w {
                Some(cap) => format!("{watts:.0} of {cap:.0} W"),
                None => format!("{watts:.0} W"),
            };
            fact_line(theme, "GPU power", power)
        }));
        lines
    };
    let usage =
        |gpu: &GpuSample, size| figure(theme, size, format!("{:.0}", gpu.usage * 100.0), "%");

    // Spread with `justify_between` rather than a growing spacer: gpui
    // counts an empty `flex_1` child as tens of pixels tall when it sizes
    // the row to its content, which made the whole row taller.
    let tile = tile(theme).justify_between();
    match gpus {
        [] => None,
        [gpu] => Some(
            tile.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(label("GPU".to_owned()))
                    .child(usage(gpu, 40.0)),
            )
            .child(facts(gpu_facts(gpu))),
        ),
        // Several GPUs share the height, each with its facts.
        gpus => Some(tile.child(div().flex().flex_col().gap_3().children(
            gpus.iter().enumerate().map(|(index, gpu)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label(format!("GPU {index}")))
                    .child(usage(gpu, 28.0))
                    .child(facts(gpu_facts(gpu)))
            }),
        ))),
    }
}

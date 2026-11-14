//! The GPU tile: each GPU's usage, VRAM, temperature and power, and the
//! power supply's output. Either reading is optional, so the tile can
//! hold GPUs, a power supply, both or, when it would be empty, not be
//! there at all.

use gpui::{Div, FontWeight, div, prelude::*};

use crate::gpu::GpuSample;
use crate::psu::PsuSample;
use crate::theme::Theme;
use crate::ui::{bytes_in, fact_line, figure, tile};

/// Drawn in the theme's inverted colors, so the one tile that isn't
/// about the CPU, memory, network or disks stands apart. The figures sit
/// at the top and the facts at the bottom, with the slack between them.
pub fn gpu_tile(gpus: &[GpuSample], psu: Option<&PsuSample>, theme: &Theme) -> Option<Div> {
    let theme = &theme.inverted();
    let label = |text: String| {
        div()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.muted)
            .child(text)
    };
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
    // "output" because the unit draws more from the wall, by its
    // efficiency, and the driver doesn't report that.
    let psu_line = psu.map(|psu| {
        let temperature = psu
            .temperature_c
            .map_or(String::new(), |celsius| format!(" · {celsius:.0} °C"));
        fact_line(
            theme,
            "PSU output",
            format!("{:.0} W{temperature}", psu.output_w),
        )
    });
    let usage =
        |gpu: &GpuSample, size| figure(theme, size, format!("{:.0}", gpu.usage * 100.0), "%");

    // Spread with `justify_between` rather than a growing spacer: gpui
    // counts an empty `flex_1` child as tens of pixels tall when it sizes
    // the row to its content, which made the whole row taller.
    let tile = tile(theme).justify_between();
    match (gpus, psu) {
        ([], None) => None,
        ([], Some(psu)) => {
            let mut lines: Vec<Div> = psu
                .rating_w
                .map(|rating| {
                    fact_line(
                        theme,
                        "Load",
                        format!("{:.0}% of {rating:.0} W", psu.output_w / rating * 100.0),
                    )
                })
                .into_iter()
                .collect();
            lines.extend(
                psu.temperature_c
                    .map(|celsius| fact_line(theme, "Temperature", format!("{celsius:.0} °C"))),
            );
            Some(
                tile.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(label(psu.model.unwrap_or("Power supply").to_owned()))
                        .child(figure(theme, 40.0, format!("{:.0}", psu.output_w), "W")),
                )
                .child(facts(lines)),
            )
        }
        ([gpu], _) => {
            let mut lines = gpu_facts(gpu);
            lines.extend(psu_line);
            Some(
                tile.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(label("GPU".to_owned()))
                        .child(usage(gpu, 40.0)),
                )
                .child(facts(lines)),
            )
        }
        // Several GPUs share the height, each with its facts.
        (gpus, _) => Some(
            tile.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(gpus.iter().enumerate().map(|(index, gpu)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(label(format!("GPU {index}")))
                            .child(usage(gpu, 28.0))
                            .child(facts(gpu_facts(gpu)))
                    })),
            )
            .children(psu_line),
        ),
    }
}

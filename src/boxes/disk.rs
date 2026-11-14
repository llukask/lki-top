//! The disks tile: one column per mounted disk with how full it is and
//! its reads and writes over time.

use std::collections::HashMap;

use gpui::{Div, FontWeight, ScrollHandle, div, prelude::*, px};

use crate::graph::{GraphStyle, Grow, graph, meter};
use crate::history::History;
use crate::sample::{DiskSample, Snapshot};
use crate::theme::{Gradient, Theme};
use crate::ui::{bytes, bytes_in, fact_line, graph_label, heading, scaled, share, tile};

/// Samples each disk's I/O graph shows. The graphs are narrow, so fewer
/// samples than the network graph keep single bursts readable.
const DISK_IO_WINDOW: usize = 60;
/// Columns narrower than this scroll sideways instead of squeezing.
const MIN_COLUMN_WIDTH: f32 = 170.0;

pub struct DiskBox {
    /// Read and write rates per mount point, for the disks currently
    /// mounted.
    io: HashMap<String, DiskIo>,
    /// Tells whether the columns overflow the tile, so the heading can
    /// say that more are off to the side.
    scroll: ScrollHandle,
}

#[derive(Debug)]
struct DiskIo {
    read: History,
    write: History,
}

impl DiskBox {
    pub fn new() -> Self {
        Self {
            io: HashMap::new(),
            scroll: ScrollHandle::new(),
        }
    }

    pub fn ingest(&mut self, snapshot: &Snapshot) {
        for disk in &snapshot.disks {
            let io = self
                .io
                .entry(disk.mount_point.clone())
                .or_insert_with(|| DiskIo {
                    read: History::new(DISK_IO_WINDOW),
                    write: History::new(DISK_IO_WINDOW),
                });
            io.read.push(disk.read_per_sec as f32);
            io.write.push(disk.write_per_sec as f32);
        }
        self.io.retain(|mount_point, _| {
            snapshot
                .disks
                .iter()
                .any(|disk| &disk.mount_point == mount_point)
        });
    }

    pub fn render(&self, snapshot: &Snapshot, theme: &Theme) -> Div {
        // The scroll handle measures the previous frame's layout. The
        // tile redraws with every sample, so the hint is at most one
        // sample late after a resize.
        let overflowing = self.scroll.max_offset().width > px(0.0);
        let count = snapshot.disks.len();
        let summary = match (count, overflowing) {
            (1, _) => "1 disk".to_owned(),
            (count, false) => format!("{count} disks"),
            (count, true) => format!("{count} disks, scroll for more ›"),
        };
        tile(theme)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(heading(theme, theme.mem_box, "Disks"))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child(summary),
                    ),
            )
            .child(
                div()
                    .id("disks")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(28.0))
                    .overflow_x_scroll()
                    .track_scroll(&self.scroll)
                    .children(
                        snapshot
                            .disks
                            .iter()
                            .map(|disk| render_disk(disk, self.io.get(&disk.mount_point), theme)),
                    ),
            )
    }
}

/// How full the disk is, then its reads growing up and writes growing
/// down, each scaled to its own recent peak.
fn render_disk(disk: &DiskSample, io: Option<&DiskIo>, theme: &Theme) -> Div {
    // The floor keeps a disk that only sees the odd log write from
    // looking busy.
    const FLOOR: f32 = 1_048_576.0;
    let ((read, read_peak), (write, write_peak)) =
        io.map_or(((Vec::new(), FLOOR), (Vec::new(), FLOOR)), |io| {
            (
                scaled(&io.read, DISK_IO_WINDOW, FLOOR),
                scaled(&io.write, DISK_IO_WINDOW, FLOOR),
            )
        });
    let style = |grow| GraphStyle::small(grow).fitted(DISK_IO_WINDOW);
    let (used, unit) = bytes_in(disk.used, disk.total);
    let (total, _) = bytes_in(disk.total, disk.total);
    let name =
        |label: &'static str, gradient: Gradient| div().text_color(gradient.at(0.9)).child(label);
    let rate = |label: &'static str, value: f64, gradient: Gradient| {
        fact_line(
            theme,
            name(label, gradient),
            format!("{}/s", bytes(value as u64)),
        )
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(MIN_COLUMN_WIDTH))
        .overflow_hidden()
        .gap_2()
        .child(
            div()
                .flex()
                .justify_between()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.title)
                        .child(disk.mount_point.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme.muted)
                        .child(format!("{used} of {total} {unit}")),
                ),
        )
        .child(div().h(px(6.0)).flex_shrink_0().child(meter(
            share(disk.used, disk.total),
            theme.used,
            theme.meter_empty,
        )))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                // In a short tile the graphs and their labels give way
                // to the rates below instead of running into them.
                .overflow_hidden()
                .gap_1()
                .child(graph_label(
                    theme,
                    name("read graph", theme.download),
                    read_peak,
                ))
                .child(
                    div()
                        .flex_1()
                        .child(graph(read, theme.download, style(Grow::Up))),
                )
                .child(
                    div()
                        .flex_1()
                        .child(graph(write, theme.upload, style(Grow::Down))),
                )
                .child(graph_label(
                    theme,
                    name("write graph", theme.upload),
                    write_peak,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .text_size(px(12.0))
                .child(rate("reading now", disk.read_per_sec, theme.download))
                .child(rate("writing now", disk.write_per_sec, theme.upload)),
        )
}

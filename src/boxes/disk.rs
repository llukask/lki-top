//! The disks tile: one line per mounted disk with how full it is and
//! its reads and writes, now and over the last while.

use std::collections::HashMap;

use gpui::{Div, FontWeight, div, prelude::*, px};

use crate::graph::{GraphStyle, Grow, graph, meter};
use crate::history::History;
use crate::sample::{DiskSample, Snapshot};
use crate::theme::Theme;
use crate::ui::{bytes, bytes_in, heading, scaled, share, tile};

/// Samples each disk's I/O graph shows. The graphs are narrow, so fewer
/// samples than the network graph keep single bursts readable.
const DISK_IO_WINDOW: usize = 60;
const MIN_ROW_HEIGHT: f32 = 24.0;
/// Past this a row's graph only stretches the odd burst of an idle disk.
const MAX_ROW_HEIGHT: f32 = 64.0;
/// Column widths, shared by the rows and the headings over them.
const NAME_WIDTH: f32 = 120.0;
/// Room for `99.9 of 99.9 GiB`.
const USED_WIDTH: f32 = 112.0;
const SPARK_WIDTH: f32 = 72.0;
/// Room for `999.9 KiB/s`.
const RATE_WIDTH: f32 = 84.0;

pub struct DiskBox {
    /// Read and write rates per mount point, for the disks currently
    /// mounted.
    io: HashMap<String, DiskIo>,
}

#[derive(Debug)]
struct DiskIo {
    read: History,
    write: History,
}

impl DiskBox {
    pub fn new() -> Self {
        Self { io: HashMap::new() }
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

    /// A line per disk under a line of column headings. More disks
    /// than fit scroll.
    pub fn render(&self, snapshot: &Snapshot, theme: &Theme) -> Div {
        let summary = match snapshot.disks.len() {
            1 => "1 disk".to_owned(),
            count => format!("{count} disks"),
        };
        let column = |width: f32| div().w(px(width)).flex_shrink_0().flex().justify_end();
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
                    .flex()
                    .flex_shrink_0()
                    .gap_3()
                    .text_size(px(12.0))
                    .text_color(theme.muted)
                    .child(div().flex_1())
                    .child(column(USED_WIDTH).child("used"))
                    .child(column(SPARK_WIDTH))
                    .child(
                        column(RATE_WIDTH)
                            .text_color(theme.download.at(0.9))
                            .child("read"),
                    )
                    .child(
                        column(RATE_WIDTH)
                            .text_color(theme.upload.at(0.9))
                            .child("write"),
                    ),
            )
            .child(
                div()
                    .id("disks")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .overflow_y_scroll()
                    .children(
                        snapshot
                            .disks
                            .iter()
                            .map(|disk| render_disk(disk, self.io.get(&disk.mount_point), theme)),
                    ),
            )
    }
}

/// The disk's name, how full it is as a bar and in numbers, its recent
/// reads over its writes as a small graph, and the two rates now.
fn render_disk(disk: &DiskSample, io: Option<&DiskIo>, theme: &Theme) -> Div {
    // The floor keeps a disk that only sees the odd log write from
    // looking busy.
    const FLOOR: f32 = 1_048_576.0;
    let (read, write) = io.map_or_else(Default::default, |io| {
        (
            scaled(&io.read, DISK_IO_WINDOW, FLOOR).0,
            scaled(&io.write, DISK_IO_WINDOW, FLOOR).0,
        )
    });
    let style = |grow| GraphStyle::small(grow).fitted(DISK_IO_WINDOW);
    let (used, unit) = bytes_in(disk.used, disk.total);
    let (total, _) = bytes_in(disk.total, disk.total);
    let column = |width: f32| div().w(px(width)).flex_shrink_0().flex().justify_end();
    let rate = |value: f64| column(RATE_WIDTH).child(format!("{}/s", bytes(value as u64)));
    div()
        .flex()
        // Rows share the tile's height, so their graphs get taller where
        // there is room, and scroll once they are down to the minimum.
        .flex_1()
        .items_center()
        .gap_3()
        .min_h(px(MIN_ROW_HEIGHT))
        .max_h(px(MAX_ROW_HEIGHT))
        .child(
            div()
                .w(px(NAME_WIDTH))
                .flex_shrink()
                .min_w(px(48.0))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.title)
                .child(disk.mount_point.clone()),
        )
        .child(div().flex_1().min_w(px(32.0)).h(px(6.0)).child(meter(
            share(disk.used, disk.total),
            theme.used,
            theme.meter_empty,
        )))
        .child(
            column(USED_WIDTH)
                .text_color(theme.muted)
                .child(format!("{used} of {total} {unit}")),
        )
        .child(
            div()
                .w(px(SPARK_WIDTH))
                .h_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_1()
                        .child(graph(read, theme.download, style(Grow::Up))),
                )
                .child(div().h(px(1.0)).bg(theme.faint))
                .child(
                    div()
                        .flex_1()
                        .child(graph(write, theme.upload, style(Grow::Down))),
                ),
        )
        .child(rate(disk.read_per_sec))
        .child(rate(disk.write_per_sec))
}

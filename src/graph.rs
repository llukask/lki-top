//! Drawing primitives: history graphs and meters, painted straight onto
//! a `canvas`.
//!
//! Colors encode level, as in btop: a graph is green near its baseline
//! and red near the top no matter how tall the current peak is. gpui
//! gradients have two stops and span each shape's own bounds, so every
//! shape here covers a single [`GradientPiece`] and gets its stops
//! placed at the pixel positions of that piece's ends. That reproduces
//! the three-stop [`Gradient`] exactly.

use gpui::{
    App, Background, Bounds, Hsla, IntoElement, PathBuilder, Pixels, SharedString, Styled, TextRun,
    Window, canvas, fill, linear_color_stop, linear_gradient, point, px, size,
};

use crate::theme::{Gradient, GradientPiece};
use crate::ui::bytes;

/// Opacity of a graph's area fill. The line on top is fully opaque.
const FILL_OPACITY: f32 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grow {
    Up,
    Down,
}

/// How far apart samples sit horizontally. Either way the newest is on
/// the right edge, and a short history fills in from the right.
#[derive(Debug, Clone, Copy)]
enum Spacing {
    /// A fixed distance; a wider graph shows more history.
    Pixels(f32),
    /// The width divided among this many samples, whatever it is.
    Window(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct GraphStyle {
    grow: Grow,
    spacing: Spacing,
    line_width: f32,
    /// Color of the guide lines, if any.
    grid: Option<Hsla>,
    /// What the guide lines stand for, if they carry labels.
    axis: Option<Axis>,
}

/// Labels for the guide lines of a graph scaled to its own peak.
#[derive(Debug, Clone, Copy)]
struct Axis {
    /// The value at the graph's full height.
    full_scale: f32,
    color: Hsla,
    /// Writes a value with its unit.
    format: fn(f32) -> String,
}

const AXIS_FONT_SIZE: f32 = 10.0;
/// Height a guide line's label takes, which is also how far apart
/// labelled guide lines have to be.
const AXIS_LABEL_HEIGHT: f32 = 13.0;

impl GraphStyle {
    pub fn large(grow: Grow, grid: Hsla) -> Self {
        Self {
            grow,
            spacing: Spacing::Pixels(4.0),
            line_width: 1.5,
            grid: Some(grid),
            axis: None,
        }
    }

    /// For graphs too short for grid lines, like the disk I/O ones.
    pub fn small(grow: Grow) -> Self {
        Self {
            grow,
            spacing: Spacing::Pixels(2.0),
            line_width: 1.0,
            grid: None,
            axis: None,
        }
    }

    /// Draw guide lines in `grid` and write on each, in `text`, the
    /// value it stands for, given that the graph's full height is
    /// `full_scale`. A graph scaled to its own peak says nothing about
    /// amounts without these.
    pub fn axis(self, full_scale: f32, grid: Hsla, text: Hsla, format: fn(f32) -> String) -> Self {
        Self {
            grid: Some(grid),
            axis: Some(Axis {
                full_scale,
                color: text,
                format,
            }),
            ..self
        }
    }

    /// [`Self::axis`] for a graph of bytes per second.
    pub fn rate_axis(self, full_scale: f32, grid: Hsla, text: Hsla) -> Self {
        self.axis(full_scale, grid, text, |rate| {
            format!("{}/s", bytes(rate as u64))
        })
    }

    /// The levels that get a guide line in a graph `height` pixels tall.
    /// Labelled lines include the full-height one, which names the
    /// scale, and thin out until their labels fit between them.
    fn guide_levels(&self, height: f32) -> &'static [f32] {
        if self.grid.is_none() {
            return &[];
        }
        if self.axis.is_none() {
            return &[0.25, 0.5, 0.75];
        }
        match (height / AXIS_LABEL_HEIGHT) as usize {
            0 => &[],
            1 => &[1.0],
            2 | 3 => &[0.5, 1.0],
            _ => &[0.25, 0.5, 0.75, 1.0],
        }
    }

    /// Show the last `samples` samples across the full width, however
    /// wide the graph is. For graphs scaled to their own peak, where the
    /// caller has to know which samples are on screen.
    pub fn fitted(self, samples: usize) -> Self {
        Self {
            spacing: Spacing::Window(samples),
            ..self
        }
    }
}

/// History graph of `values` in 0..=1, newest on the right: a
/// translucent area with a line along its top. Only as many samples as
/// fit the width get drawn, so pass the whole history.
pub fn graph(values: Vec<f32>, gradient: Gradient, style: GraphStyle) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window: &mut Window, cx| {
            paint_graph(window, bounds, &values, gradient, style);
            paint_axis_labels(window, cx, bounds, style);
        },
    )
    .size_full()
}

/// Writes its rate on each guide line, at the left where the oldest
/// samples are. A label sits on the baseline side of its line, so the
/// full-height label stays inside the graph.
fn paint_axis_labels(window: &mut Window, cx: &mut App, bounds: Bounds<Pixels>, style: GraphStyle) {
    let Some(axis) = style.axis else {
        return;
    };
    let plot = Plot::new(bounds, style.grow);
    let font = window.text_style().font();
    for &level in style.guide_levels(plot.height) {
        let text: SharedString = (axis.format)(axis.full_scale * level).into();
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color: axis.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(text, px(AXIS_FONT_SIZE), &[run], None);
        let y = match style.grow {
            Grow::Up => plot.guide_y(level) + 1.0,
            Grow::Down => plot.guide_y(level) - AXIS_LABEL_HEIGHT,
        };
        // A label that fails to paint leaves its line unlabelled, which
        // is no reason to drop the frame.
        let _ = line.paint(
            point(px(plot.left), px(y)),
            px(AXIS_LABEL_HEIGHT),
            window,
            cx,
        );
    }
}

fn paint_graph(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    values: &[f32],
    gradient: Gradient,
    style: GraphStyle,
) {
    let plot = Plot::new(bounds, style.grow);
    if let Some(grid) = style.grid {
        for &level in style.guide_levels(plot.height) {
            let y = plot.guide_y(level);
            window.paint_quad(fill(
                Bounds::new(point(px(plot.left), px(y)), size(px(plot.width), px(1.0))),
                grid,
            ));
        }
    }

    // The newest sample sits on the right edge. `+ 1` because n samples
    // span n - 1 steps.
    let (fits, step) = match style.spacing {
        Spacing::Pixels(step) => ((plot.width / step).floor() as usize + 1, step),
        Spacing::Window(samples) => (
            samples,
            plot.width / samples.saturating_sub(1).max(1) as f32,
        ),
    };
    let shown = &values[values.len().saturating_sub(fits)..];
    if shown.len() < 2 {
        return;
    }
    let right = plot.left + plot.width;
    let first_x = right - (shown.len() - 1) as f32 * step;
    let samples: Vec<(f32, f32)> = shown
        .iter()
        .enumerate()
        .map(|(index, value)| (first_x + index as f32 * step, value.clamp(0.0, 1.0)))
        .collect();
    let pieces = gradient.pieces();
    let samples = split_at_levels(&samples, &[pieces[0].to]);

    // Area: per piece, the part of the area between the piece's bottom
    // level and the curve, with the curve clamped into the piece.
    for piece in pieces {
        let clamped: Vec<(f32, f32)> = samples
            .iter()
            .map(|&(x, level)| (x, level.clamp(piece.from, piece.to)))
            .collect();
        let peak = clamped
            .iter()
            .map(|&(_, level)| level)
            .fold(piece.from, f32::max);
        if peak <= piece.from {
            continue;
        }
        let mut path = PathBuilder::fill();
        path.move_to(point(px(clamped[0].0), px(plot.y(piece.from))));
        for &(x, level) in &clamped {
            path.line_to(point(px(x), px(plot.y(level))));
        }
        path.line_to(point(px(right), px(plot.y(piece.from))));
        path.close();
        if let Ok(path) = path.build() {
            let shading = level_gradient(piece, piece.from, peak, plot, 0.0, FILL_OPACITY);
            window.paint_path(path, shading);
        }
    }

    // Line: one stroke per run of samples inside a single piece. After
    // `split_at_levels` every pair of neighbours shares a piece.
    let piece_of = |a: f32, b: f32| {
        let middle = (a + b) / 2.0;
        pieces
            .into_iter()
            .find(|piece| middle <= piece.to)
            .unwrap_or(pieces[1])
    };
    let mut start = 0;
    while start + 1 < samples.len() {
        let piece = piece_of(samples[start].1, samples[start + 1].1);
        let mut end = start + 1;
        while end + 1 < samples.len()
            && piece_of(samples[end].1, samples[end + 1].1).from == piece.from
        {
            end += 1;
        }
        let run = &samples[start..=end];
        let (low, high) = run
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), &(_, level)| {
                (low.min(level), high.max(level))
            });
        let mut path = PathBuilder::stroke(px(style.line_width));
        path.move_to(point(px(run[0].0), px(plot.y(run[0].1))));
        for &(x, level) in &run[1..] {
            path.line_to(point(px(x), px(plot.y(level))));
        }
        if let Ok(path) = path.build() {
            window.paint_path(
                path,
                level_gradient(piece, low, high, plot, style.line_width, 1.0),
            );
        }
        start = end;
    }
}

/// Maps levels (0 at the baseline, 1 at the far edge) to pixels.
#[derive(Debug, Clone, Copy)]
struct Plot {
    left: f32,
    width: f32,
    top: f32,
    height: f32,
    grow: Grow,
}

impl Plot {
    fn new(bounds: Bounds<Pixels>, grow: Grow) -> Self {
        Self {
            left: f32::from(bounds.origin.x),
            width: f32::from(bounds.size.width),
            top: f32::from(bounds.origin.y),
            height: f32::from(bounds.size.height),
            grow,
        }
    }

    fn y(&self, level: f32) -> f32 {
        match self.grow {
            Grow::Up => self.top + self.height * (1.0 - level),
            Grow::Down => self.top + self.height * level,
        }
    }

    /// Top of the one pixel guide line at `level`, kept inside the plot
    /// so the full-height line of a graph growing down still shows.
    fn guide_y(&self, level: f32) -> f32 {
        self.y(level).round().min(self.top + self.height - 1.0)
    }

    /// gpui gradient angle pointing from the baseline to the far edge.
    fn angle(&self) -> f32 {
        match self.grow {
            Grow::Up => 0.0,
            Grow::Down => 180.0,
        }
    }
}

/// Shading for a shape whose vertices span levels `low..=high` within
/// `piece`, grown by `pad` pixels on each side (a stroke's half width
/// on both ends, so `pad` is the full stroke width).
fn level_gradient(
    piece: GradientPiece,
    low: f32,
    high: f32,
    plot: Plot,
    pad: f32,
    opacity: f32,
) -> Background {
    let fade = |color: Hsla| Hsla {
        a: opacity,
        ..color
    };
    let Some((from_stop, to_stop)) = level_stops(piece, low, high, plot.height, pad) else {
        return fade(piece.from_color).into();
    };
    linear_gradient(
        plot.angle(),
        linear_color_stop(fade(piece.from_color), from_stop),
        linear_color_stop(fade(piece.to_color), to_stop),
    )
}

/// Where `piece`'s two ends fall along a shape spanning `low..=high`
/// plus `pad` pixels, as gradient percentages (0 at the baseline side
/// of the shape, 1 at the far side). They usually lie outside 0..=1:
/// the shape shows only the part of the piece it covers. `None` for a
/// shape with no extent along the gradient.
fn level_stops(
    piece: GradientPiece,
    low: f32,
    high: f32,
    height: f32,
    pad: f32,
) -> Option<(f32, f32)> {
    let span = (high - low) * height + pad;
    if span <= f32::EPSILON {
        return None;
    }
    let stop = |level: f32| ((level - low) * height + pad / 2.0) / span;
    Some((stop(piece.from), stop(piece.to)))
}

/// `samples` as `(x, level)`, with a point inserted wherever the line
/// between two neighbours crosses one of `levels`. Clamping a line
/// segment into a level range is only exact at the vertices, so the
/// crossings have to be vertices.
fn split_at_levels(samples: &[(f32, f32)], levels: &[f32]) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for pair in samples.windows(2) {
        let [(x0, l0), (x1, l1)] = [pair[0], pair[1]];
        out.push((x0, l0));
        let mut crossings: Vec<f32> = levels
            .iter()
            .filter(|&&level| (l0 < level && level < l1) || (l1 < level && level < l0))
            .map(|&level| (level - l0) / (l1 - l0))
            .collect();
        crossings.sort_by(f32::total_cmp);
        out.extend(
            crossings
                .into_iter()
                .map(|t| (x0 + t * (x1 - x0), l0 + t * (l1 - l0))),
        );
    }
    if let Some(&last) = samples.last() {
        out.push(last);
    }
    out
}

/// Height of a meter's bar. The rest of the element's height is space.
const METER_HEIGHT: f32 = 6.0;

/// A rounded bar filled left to right up to `fraction`. The fill takes
/// the gradient color of each position, so a full meter runs green to
/// red and a short one stays green.
pub fn meter(fraction: f32, gradient: Gradient, track: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _| {
            let left = f32::from(bounds.origin.x);
            let width = f32::from(bounds.size.width);
            let height = METER_HEIGHT.min(f32::from(bounds.size.height));
            let top = f32::from(bounds.origin.y) + (f32::from(bounds.size.height) - height) / 2.0;
            let radius = px(height / 2.0);
            window.paint_quad(
                fill(
                    Bounds::new(point(px(left), px(top)), size(px(width), px(height))),
                    track,
                )
                .corner_radii(radius),
            );

            let fraction = fraction.clamp(0.0, 1.0);
            // Neighbouring pieces meet on a whole pixel. Two anti-aliased
            // edges meeting mid-pixel would leave a faint seam.
            let x_at = |level: f32| (left + level * width).round();
            for piece in gradient.pieces() {
                if fraction <= piece.from {
                    break;
                }
                let end = fraction.min(piece.to);
                let (x0, x1) = (x_at(piece.from), x_at(end).max(x_at(piece.from) + 1.0));
                let span = x1 - x0;
                let stop = |level: f32| (x_at(level) - x0) / span;
                let shading = linear_gradient(
                    90.0,
                    linear_color_stop(piece.from_color, stop(piece.from)),
                    linear_color_stop(piece.to_color, stop(piece.to)),
                );
                let mut corners = gpui::Corners::default();
                if piece.from == 0.0 {
                    corners.top_left = radius;
                    corners.bottom_left = radius;
                }
                if end == fraction {
                    corners.top_right = radius;
                    corners.bottom_right = radius;
                }
                window.paint_quad(
                    fill(
                        Bounds::new(point(px(x0), px(top)), size(px(span), px(height))),
                        shading,
                    )
                    .corner_radii(corners),
                );
            }
        },
    )
    .size_full()
}

/// Gap between the cells of [`core_grid`], narrower once there are so
/// many cells that the gaps would eat into them.
const CELL_GAP: f32 = 5.0;
const CROWDED_CELL_GAP: f32 = 3.0;
const CROWDED: usize = 64;
const CELL_RADIUS: f32 = 6.0;
/// How far a cell's sparkline sits inside its rounded track. gpui clips
/// to rectangles, so without it the area fill would square off the
/// track's bottom corners.
const CELL_INSET: f32 = 2.0;

/// One cell per core, each a sparkline of that core's recent usage on a
/// track, colored by level like every other graph. Samples sit 2 px
/// apart, so a wider cell shows more history; pass as much history as
/// the widest cell can show.
///
/// The cells fill the element whatever the core count, in as many
/// columns as keep them closest to square (see [`grid_columns`]). That
/// depends on the element's size, which is only known at paint time, so
/// the cells are painted rather than laid out.
pub fn core_grid(cores: Vec<Vec<f32>>, gradient: Gradient, track: Hsla) -> impl IntoElement {
    let style = GraphStyle::small(Grow::Up);
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _| {
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            if cores.is_empty() || width <= 0.0 || height <= 0.0 {
                return;
            }
            let gap = if cores.len() > CROWDED {
                CROWDED_CELL_GAP
            } else {
                CELL_GAP
            };
            let columns = grid_columns(cores.len(), width, height, gap);
            let rows = cores.len().div_ceil(columns);
            let cell_width = (width - (columns - 1) as f32 * gap) / columns as f32;
            let cell_height = (height - (rows - 1) as f32 * gap) / rows as f32;
            let radius = CELL_RADIUS.min(cell_width / 2.0).min(cell_height / 2.0);
            for (index, history) in cores.iter().enumerate() {
                let (column, row) = (index % columns, index / columns);
                let left = f32::from(bounds.origin.x) + column as f32 * (cell_width + gap);
                let top = f32::from(bounds.origin.y) + row as f32 * (cell_height + gap);
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(left), px(top)),
                            size(px(cell_width), px(cell_height)),
                        ),
                        track,
                    )
                    .corner_radii(px(radius)),
                );
                let plot = Bounds::new(
                    point(px(left + CELL_INSET), px(top + CELL_INSET)),
                    size(
                        px((cell_width - 2.0 * CELL_INSET).max(0.0)),
                        px((cell_height - 2.0 * CELL_INSET).max(0.0)),
                    ),
                );
                paint_graph(window, plot, history, gradient, style);
            }
        },
    )
    .size_full()
}

/// How many columns lay out `count` cells in a `width` by `height` area
/// with the most nearly square cells. Column counts that leave the last
/// row short only win when every full grid is badly stretched, since gaps
/// in the grid read as missing cores.
fn grid_columns(count: usize, width: f32, height: f32, gap: f32) -> usize {
    // How far from square a cell is, as a factor: 0 for square, ln 2 for
    // twice as wide as tall or the other way around.
    let stretch = |columns: usize| {
        let rows = count.div_ceil(columns);
        let cell_width = (width - (columns - 1) as f32 * gap) / columns as f32;
        let cell_height = (height - (rows - 1) as f32 * gap) / rows as f32;
        if cell_width <= 0.0 || cell_height <= 0.0 {
            f32::INFINITY
        } else {
            (cell_width / cell_height).ln().abs()
        }
    };
    let best = |candidates: &mut dyn Iterator<Item = usize>| {
        candidates.min_by(|&a, &b| stretch(a).total_cmp(&stretch(b)))
    };
    let full = best(&mut (1..=count).filter(|columns| count.is_multiple_of(*columns)))
        .expect("1 divides every count");
    if stretch(full) <= 2.5_f32.ln() {
        return full;
    }
    best(&mut (1..=count)).expect("count is at least 1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_inserts_a_vertex_at_each_crossing() {
        let split = split_at_levels(&[(0.0, 0.2), (10.0, 0.8), (20.0, 0.6)], &[0.5]);
        assert_eq!(split, [(0.0, 0.2), (5.0, 0.5), (10.0, 0.8), (20.0, 0.6)]);
    }

    #[test]
    fn split_leaves_lines_that_touch_a_level_alone() {
        let samples = [(0.0, 0.5), (10.0, 0.9)];
        assert_eq!(split_at_levels(&samples, &[0.5]), samples);
    }

    /// The green channel the shader would produce at `level` on a shape
    /// spanning `low..=high` plus `pad`, in the shader's own arithmetic:
    /// position along the shape, rescaled between the stops, clamped,
    /// then mixed.
    fn shaded(piece: GradientPiece, low: f32, high: f32, height: f32, pad: f32, level: f32) -> f32 {
        let (from_stop, to_stop) =
            level_stops(piece, low, high, height, pad).expect("non-empty span");
        let t = ((level - low) * height + pad / 2.0) / ((high - low) * height + pad);
        let t = ((t - from_stop) / (to_stop - from_stop)).clamp(0.0, 1.0);
        let (from, to) = (
            gpui::Rgba::from(piece.from_color),
            gpui::Rgba::from(piece.to_color),
        );
        from.g + (to.g - from.g) * t
    }

    #[test]
    fn level_stops_reproduce_gradient_at_absolute_levels() {
        let gradient = Gradient::from_hex(0x00_00_00, 0x00_80_00, 0x00_ff_00);
        let piece = gradient.pieces()[1];
        // A stroke whose vertices span 0.6..=0.9 of a 200 px graph.
        for level in [0.6, 0.75, 0.9] {
            let expected = gpui::Rgba::from(gradient.at(level)).g;
            let actual = shaded(piece, 0.6, 0.9, 200.0, 2.0, level);
            assert!(
                (expected - actual).abs() < 1e-3,
                "{level}: {expected} vs {actual}"
            );
        }
    }

    #[test]
    fn core_grids_prefer_square_cells_without_gaps() {
        // 24 cores in a slightly wide area: 6 by 4.
        assert_eq!(grid_columns(24, 335.0, 235.0, 5.0), 6);
        // 32 cores in the same area: 8 by 4 rather than 7 by 5 with a
        // short last row.
        assert_eq!(grid_columns(32, 335.0, 235.0, 5.0), 8);
        // A prime count in a square can't fill its rows evenly without
        // stretching the cells, so it leaves a gap instead: 3 by 3.
        assert_eq!(grid_columns(7, 200.0, 200.0, 5.0), 3);
        assert_eq!(grid_columns(1, 50.0, 50.0, 5.0), 1);
    }

    #[test]
    fn flat_shapes_have_no_stops() {
        let piece = Gradient::from_hex(0, 0, 0).pieces()[0];
        assert_eq!(level_stops(piece, 0.3, 0.3, 200.0, 0.0), None);
    }
}

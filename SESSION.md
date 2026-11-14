# Session notes

- `libc` is pinned to 0.2.186 in `Cargo.lock`. 0.2.191 dropped
  `libc::ENOATTR` on Linux, which breaks `xattr` 0.2.3, pulled in by
  gpui 0.2.2. A plain `cargo update` brings the breakage back.
- sysinfo 0.40 is out; the code targets 0.39.
- Column widths in the monospace parts (the full process table, the
  detail panel, key names in the help) assume ~7.4 px per character
  at `text_xs` (`CH` in `ui.rs`). A font with a different advance will
  make those columns too wide or too narrow. The tiles use the
  proportional font and don't depend on `CH`.
- Missing compared to btop: battery.
- The process list re-renders every row on screen once per second, and
  `ProcessTable::update` lower-cases every name and command line for
  each filter keystroke. Fine at ~600 processes; untested at 10k.
- Graphs jump one sample at a time. Smooth scrolling was tried and
  dropped because it didn't look good. It cost 8.5% of a core at
  30 fps with cached boxes, against 2.8% for jumping. The diff is in
  `tmp/smooth-scroll.patch`.
- Graph fill opacity (`FILL_OPACITY`), line widths and the grid color
  were tuned by eye on one dark screen at scale 1.0. Not checked on
  HiDPI.
- Themes use only part of a btop theme: `graph_text`, `proc_misc`,
  the `temp_*` and `available_*` gradients, and `inactive_fg` (beyond
  the meter fallback) are ignored. The label color, the tile surface
  and the window ground are blends of `main_fg` and `main_bg`, not
  theme keys.
- GPU readings poll `gpu_busy_percent` every sample. On laptops with a
  runtime-suspended discrete AMD GPU, that read may wake the GPU and
  cost battery. Not checked; this machine is a desktop.
- With the "cpu lazy" sort, short-lived processes (here a `kubectl`
  spawned every ~5 s) briefly rank near the top. Their lifetime average
  is high because they are young, and each one pushes every row below
  it down a line. btop behaves the same. A minimum age in the lifetime
  average would damp it.
- The `Cpu%` column shows current usage while "cpu lazy" sorts by
  lifetime usage, so the column doesn't look sorted. btop does the same.
- Reading per-process disk I/O for the detail panel costs about 3 ms
  per process refresh (18.8 vs 15.7 ms for ~540 processes), for every
  process, although only the one in the panel needs it.
- The headless driver's keyboard (wtype) and pointer (wayvnc + vncdo)
  are separate virtual devices. Mixing them works, but each click opens
  a VNC connection, about 0.5 s per click.
- gpui layout gotchas met while building the tiles: text with
  `truncate()` whose width comes from a column's stretch lays out as a
  bare ellipsis (put it in a row); an empty `flex_1()` spacer counts as
  tens of pixels when a row sizes to its content (use
  `justify_between`); and `items_baseline()` aligns bottoms, since
  gpui reports no baselines. `ui::figure` lifts its unit by 0.14 of
  the size difference to fake a shared baseline, measured on Inter.
- Below about 1280x720 the middle row's tiles push the disk tile's
  last line (write rates) out of view, e.g. at 1100x700. The memory
  legend goes down to one entry a line there, which makes that row
  taller.
- A truncated CPU name in the CPU tile's heading ends at a character
  without a visible ellipsis in narrow windows.
- The disk tile's "scroll for more" hint reads the scroll handle from
  the previous frame, so it lags a resize by one sample.
- With Inter as the sans font, hyphens in names ("rust-analyzer") look
  wide; maybe a side effect of the `tnum` feature on the sans font.
  Not checked against another font.
- At 128 cores a threads cell is about 18 px square: still a readable
  hot or cold hint, but the line is hard to follow.
- At 1100×700 the disks tile is about 150 px tall. Its graphs are
  clipped away entirely and the "write" line is cut off at the bottom
  edge.
- Guide line labels sit over the oldest samples at a graph's left edge.
  With four labelled lines per graph the disk columns get busy, and a
  burst that old is hard to read behind the text.

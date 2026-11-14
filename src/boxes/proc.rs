//! The process tile: the process list with its selection, filter, sort
//! and signal prompt, and a detail panel for one process, in either of
//! two densities. A view of its own, since it holds the keyboard focus
//! and sets the key contexts that decide what each key does.

use std::ops::Range;

use gpui::{
    Action, AnyElement, App, ClickEvent, Context, Div, EventEmitter, FocusHandle, Focusable,
    FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, ScrollStrategy,
    SharedString, Stateful, UniformListScrollHandle, Window, actions, anchored, deferred, div,
    prelude::*, px, uniform_list,
};

use crate::graph::{GraphStyle, Grow, graph, meter};
use crate::history::History;
use crate::keys;
use crate::procs::{Fold, Layout, ProcessTable, RowView, SortColumn, SortOrder};
use crate::sample::{ProcessList, ProcessSample};
use crate::theme::{Fonts, Theme};
use crate::ui::{
    Notice, ROW_HEIGHT, action_button, button, bytes, chars, duration, heading, scaled, share,
    short_bytes, tile,
};

const PAGE_ROWS: usize = 20;
/// Samples of the detail panel's CPU graph, more than its width fits.
const DETAIL_HISTORY_LEN: usize = 300;

actions!(
    lki_top,
    [
        SelectNext,
        SelectPrevious,
        PageDown,
        PageUp,
        SelectFirst,
        SelectLast,
        SortNext,
        SortPrevious,
        ReverseSort,
        StartFilter,
        ClearFilter,
        CommitFilter,
        Terminate,
        Kill,
        Confirm,
        Cancel,
        ToggleTree,
        ToggleFold,
        ToggleDetail,
        ToggleDensity,
    ]
);

/// How much of the window the process tile takes, which decides what it
/// shows. The root view lays the window out by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    /// A column beside the other tiles, with two-line rows of name,
    /// memory and CPU.
    Compact,
    /// Everything under the header, with the full table.
    Full,
}

/// What keys do right now. Each mode is its own key context, so a
/// binding like `k` (select previous) can't fire while typing a filter.
#[derive(Debug, Clone)]
enum Mode {
    Browse,
    Filter,
    Confirm(PendingSignal),
    Menu(Menu),
}

impl Mode {
    fn key_context(&self) -> &'static str {
        match self {
            Mode::Browse => "Browse",
            Mode::Filter => "Filter",
            Mode::Confirm(_) => "Confirm",
            Mode::Menu(_) => "Menu",
        }
    }
}

/// A signal the user asked for but hasn't confirmed yet. Holds the name
/// as it was when asked, so the prompt stays readable if the process
/// exits before the answer.
#[derive(Debug, Clone)]
struct PendingSignal {
    pid: u32,
    name: String,
    signal: Signal,
}

/// The right-click menu, open on one process. Its entries act on the
/// selection, which is that process while the menu is up: the menu's
/// key context binds nothing that moves it. The process can still exit,
/// which moves the selection to its neighbour, so the menu keeps the pid
/// to check against.
#[derive(Debug, Clone)]
struct Menu {
    pid: u32,
    name: String,
    /// Where the click was, in window coordinates.
    position: Point<Pixels>,
}

#[derive(Debug, Clone, Copy)]
enum Signal {
    Term,
    Kill,
}

impl Signal {
    fn name(self) -> &'static str {
        match self {
            Signal::Term => "SIGTERM",
            Signal::Kill => "SIGKILL",
        }
    }

    fn send(self, pid: u32) -> std::io::Result<()> {
        let pid = i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .ok_or_else(|| std::io::Error::other(format!("{pid} is not a valid pid")))?;
        let signal = match self {
            Signal::Term => rustix::process::Signal::TERM,
            Signal::Kill => rustix::process::Signal::KILL,
        };
        rustix::process::kill_process(pid, signal)?;
        Ok(())
    }
}

/// The process in the detail panel. It is followed by pid, so moving the
/// selection doesn't change it, and its last reading stays on screen
/// after it exits.
#[derive(Debug)]
struct Detail {
    pid: u32,
    /// Its CPU share at each process refresh since the panel opened.
    cpu: History,
    last: ProcessSample,
    exited: bool,
}

impl Detail {
    fn new(process: &ProcessSample) -> Self {
        let mut cpu = History::new(DETAIL_HISTORY_LEN);
        cpu.push(process.cpu);
        Self {
            pid: process.pid,
            cpu,
            last: process.clone(),
            exited: false,
        }
    }

    /// Takes the process's reading from the latest list, or marks it
    /// exited and keeps the last one when it's no longer there.
    fn follow(&mut self, latest: Option<&ProcessSample>) {
        match latest {
            Some(process) => {
                self.cpu.push(process.cpu);
                self.last = process.clone();
            }
            None => self.exited = true,
        }
    }
}

/// The sort or the layout changed, which the root view saves.
#[derive(Debug, Clone, Copy)]
pub struct ViewChanged;

/// The density changed, which the root view lays out anew.
#[derive(Debug, Clone, Copy)]
pub struct DensityChanged;

pub struct ProcessBox {
    table: ProcessTable,
    detail: Option<Detail>,
    /// From the latest process list, to put a process's numbers in
    /// proportion.
    total_memory: u64,
    core_count: usize,
    mode: Mode,
    /// TODO: not saved in the settings, so every start is compact.
    density: Density,
    /// A signal's result, shown in the footer for a few seconds.
    status: Option<Notice>,
    focus_handle: FocusHandle,
    scroll_handle: UniformListScrollHandle,
}

impl ProcessBox {
    pub fn new(sort: SortOrder, layout: Layout, cx: &mut Context<Self>) -> Self {
        let mut table = ProcessTable::new(sort);
        if layout != table.layout() {
            table.toggle_layout();
        }
        Self {
            table,
            detail: None,
            total_memory: 0,
            core_count: 1,
            mode: Mode::Browse,
            density: Density::Compact,
            status: None,
            focus_handle: cx.focus_handle(),
            scroll_handle: UniformListScrollHandle::new(),
        }
    }

    pub fn replace(&mut self, list: ProcessList, cx: &mut Context<Self>) {
        self.total_memory = list.total_memory;
        self.core_count = list.core_count;
        self.table.replace(list.processes);
        if let Some(detail) = &mut self.detail {
            detail.follow(self.table.find(detail.pid));
        }
        cx.notify();
    }

    /// Opens the panel for the selected process, or closes it if it
    /// already shows that one.
    fn toggle_detail_for_selected(&mut self, cx: &mut Context<Self>) {
        let Some(process) = self.table.selected() else {
            return;
        };
        self.detail = match &self.detail {
            Some(detail) if detail.pid == process.pid => None,
            _ => Some(Detail::new(process)),
        };
        cx.notify();
    }

    pub fn sort(&self) -> SortOrder {
        self.table.sort()
    }

    pub fn layout(&self) -> Layout {
        self.table.layout()
    }

    pub fn density(&self) -> Density {
        self.density
    }

    fn show_status(&mut self, status: String, cx: &mut Context<Self>) {
        self.status = Some(Notice::new(status, cx, |this| &mut this.status));
        cx.notify();
    }

    fn select_row(&mut self, index: usize, strategy: ScrollStrategy, cx: &mut Context<Self>) {
        if self.table.select_index(index) {
            self.scroll_handle.scroll_to_item(index, strategy);
            cx.notify();
        }
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.table.len() == 0 {
            return;
        }
        let last = self.table.len() as isize - 1;
        let target = match self.table.selected_index() {
            Some(index) => (index as isize + delta).clamp(0, last),
            None => 0,
        };
        let strategy = if delta < 0 {
            ScrollStrategy::Top
        } else {
            ScrollStrategy::Bottom
        };
        self.select_row(target as usize, strategy, cx);
    }

    fn set_sort(&mut self, sort: SortOrder, cx: &mut Context<Self>) {
        self.table.set_sort(sort);
        if let Some(index) = self.table.selected_index() {
            self.scroll_handle
                .scroll_to_item(index, ScrollStrategy::Center);
        }
        cx.emit(ViewChanged);
        cx.notify();
    }

    fn open_menu(&mut self, pid: u32, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.table.select_pid(pid);
        let Some(process) = self.table.selected() else {
            return;
        };
        self.mode = Mode::Menu(Menu {
            pid,
            name: process.name.clone(),
            position,
        });
        cx.notify();
    }

    /// Runs a menu entry the way its key would, unless the process the
    /// menu was opened on has exited meanwhile.
    fn choose(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        let Mode::Menu(menu) = std::mem::replace(&mut self.mode, Mode::Browse) else {
            return;
        };
        if self.table.selected().map(|process| process.pid) == Some(menu.pid) {
            window.dispatch_action(action.boxed_clone(), cx);
        } else {
            self.show_status(format!("{} ({}) has exited", menu.name, menu.pid), cx);
        }
        cx.notify();
    }

    fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.detail = None;
        cx.notify();
    }

    fn request_signal(&mut self, signal: Signal, cx: &mut Context<Self>) {
        let Some(process) = self.table.selected() else {
            return;
        };
        self.mode = Mode::Confirm(PendingSignal {
            pid: process.pid,
            name: process.name.clone(),
            signal,
        });
        cx.notify();
    }

    // ----- Actions -----

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    fn page_down(&mut self, _: &PageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(PAGE_ROWS as isize, cx);
    }

    fn page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-(PAGE_ROWS as isize), cx);
    }

    fn select_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.select_row(0, ScrollStrategy::Top, cx);
    }

    fn select_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        self.select_row(
            self.table.len().saturating_sub(1),
            ScrollStrategy::Bottom,
            cx,
        );
    }

    fn sort_next(&mut self, _: &SortNext, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sort(SortOrder::by(self.table.sort().column.step(1)), cx);
    }

    fn sort_previous(&mut self, _: &SortPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sort(SortOrder::by(self.table.sort().column.step(-1)), cx);
    }

    fn reverse_sort(&mut self, _: &ReverseSort, _: &mut Window, cx: &mut Context<Self>) {
        let sort = self.table.sort();
        self.set_sort(sort.toggled(sort.column), cx);
    }

    fn start_filter(&mut self, _: &StartFilter, _: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Filter;
        cx.notify();
    }

    /// Escape backs out one step: out of typing a filter, then the
    /// filter itself, then the detail panel.
    fn clear_filter(&mut self, _: &ClearFilter, _: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.mode, Mode::Filter) || !self.table.filter().is_empty() {
            self.table.clear_filter();
            self.mode = Mode::Browse;
        } else {
            self.close_detail(cx);
        }
        cx.notify();
    }

    fn commit_filter(&mut self, _: &CommitFilter, _: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Browse;
        cx.notify();
    }

    fn terminate(&mut self, _: &Terminate, _: &mut Window, cx: &mut Context<Self>) {
        self.request_signal(Signal::Term, cx);
    }

    fn kill(&mut self, _: &Kill, _: &mut Window, cx: &mut Context<Self>) {
        self.request_signal(Signal::Kill, cx);
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        let Mode::Confirm(pending) = std::mem::replace(&mut self.mode, Mode::Browse) else {
            return;
        };
        let outcome = match pending.signal.send(pending.pid) {
            Ok(()) => format!(
                "Sent {} to {} ({})",
                pending.signal.name(),
                pending.name,
                pending.pid
            ),
            Err(err) => format!("Couldn't signal {} ({}): {err}", pending.name, pending.pid),
        };
        self.show_status(outcome, cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Browse;
        cx.notify();
    }

    fn toggle_tree(&mut self, _: &ToggleTree, _: &mut Window, cx: &mut Context<Self>) {
        self.table.toggle_layout();
        if let Some(index) = self.table.selected_index() {
            self.scroll_handle
                .scroll_to_item(index, ScrollStrategy::Center);
        }
        cx.emit(ViewChanged);
        cx.notify();
    }

    fn toggle_detail(&mut self, _: &ToggleDetail, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_detail_for_selected(cx);
    }

    fn toggle_density(&mut self, _: &ToggleDensity, _: &mut Window, cx: &mut Context<Self>) {
        self.density = match self.density {
            Density::Compact => Density::Full,
            Density::Full => Density::Compact,
        };
        // Rows change height, so the scroll offset no longer points at
        // the selection.
        if let Some(index) = self.table.selected_index() {
            self.scroll_handle
                .scroll_to_item(index, ScrollStrategy::Center);
        }
        cx.emit(DensityChanged);
        cx.notify();
    }

    fn toggle_fold(&mut self, _: &ToggleFold, _: &mut Window, cx: &mut Context<Self>) {
        if self.table.toggle_fold() {
            cx.notify();
        }
    }

    /// Typing into the filter. Bound keys never get here: gpui runs a
    /// matching action first and stops the event, and the `Filter` key
    /// context only binds navigation, enter and escape.
    fn filter_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.mode, Mode::Filter) {
            return;
        }
        let keystroke = &event.keystroke;
        if keystroke.key == "backspace" {
            self.table.pop_filter();
        } else if let Some(text) = keystroke
            .key_char
            .as_ref()
            .filter(|_| !keystroke.modifiers.control && !keystroke.modifiers.platform)
        {
            self.table.push_filter(text);
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ----- Rendering -----

    fn render_header(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let sort = self.table.sort();
        let header = |column: SortColumn, label: &'static str| {
            let active = sort.column.header() == column;
            // Clicking the active header flips the sort it shows, so the
            // `Cpu%` header keeps whichever CPU sort is on.
            let target = if active { sort.column } else { column };
            let arrow = match (active, sort.descending) {
                (false, _) => "",
                (true, true) => "↓",
                (true, false) => "↑",
            };
            div()
                .id(label)
                .cursor_pointer()
                .text_color(if active { theme.highlight } else { theme.title })
                .child(format!("{label}{arrow}"))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_sort(this.table.sort().toggled(target), cx);
                }))
        };
        columns(
            self.name_width(),
            div()
                .h(px(ROW_HEIGHT))
                .border_b_1()
                .border_color(theme.faint),
            header(SortColumn::Pid, "Pid").flex().justify_end(),
            header(SortColumn::Name, "Program"),
            div().text_color(theme.title).child("Command"),
            header(SortColumn::Threads, "Thr").flex().justify_end(),
            header(SortColumn::User, "User"),
            header(SortColumn::Memory, "Mem").flex().justify_end(),
            header(SortColumn::CpuLazy, "Cpu%").flex().justify_end(),
        )
    }

    /// Tree view needs room for the guides in front of each name.
    fn name_width(&self) -> gpui::Pixels {
        match self.table.layout() {
            Layout::Flat => chars(15.0),
            Layout::Tree => chars(34.0),
        }
    }

    fn render_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.global::<Theme>().clone();
        let mono = cx.global::<Fonts>().mono.clone();
        range
            .filter_map(|index| self.table.row(index))
            .map(|row| {
                let process = row.process;
                let pid = process.pid;
                let is_selected = self.table.is_selected(pid);
                // Show tiny loads instead of rounding them to an empty
                // meter, so "uses some CPU" stays visible.
                let cpu_fraction = if process.cpu > 0.0 {
                    process.cpu.max(0.02)
                } else {
                    0.0
                };
                let cpu_meter = || meter(cpu_fraction, theme.process, theme.meter_empty);
                let name = self.name_cell(row, &theme, mono.clone(), cx);
                let line = self.row_line(pid, is_selected, &theme, cx);
                match self.density {
                    Density::Compact => line
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .px_2()
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_baseline()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_baseline()
                                        .gap_2()
                                        .min_w_0()
                                        .child(name.font_weight(FontWeight::MEDIUM))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(12.0))
                                                .when(!is_selected, |memory| {
                                                    memory.text_color(theme.muted)
                                                })
                                                .child(bytes(process.memory)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("{:.1}%", process.cpu * 100.0)),
                                ),
                        )
                        .child(div().h(px(4.0)).child(cpu_meter()))
                        .into_any_element(),
                    Density::Full => {
                        let right = || div().flex().justify_end();
                        let cpu = div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .h(px(ROW_HEIGHT))
                            .child(div().w(px(34.0)).h(px(12.0)).child(cpu_meter()))
                            .child(
                                right()
                                    .flex_1()
                                    .text_color(theme.process.at(process.cpu))
                                    .child(format!("{:.1}", process.cpu * 100.0)),
                            );
                        columns(
                            self.name_width(),
                            line.h(px(ROW_HEIGHT)),
                            right().child(pid.to_string()),
                            name,
                            div()
                                .when(!is_selected, |cell| cell.text_color(theme.muted))
                                .child(process.command.clone()),
                            right().child(process.threads.to_string()),
                            div().child(process.user.clone()),
                            right().child(bytes(process.memory)),
                            cpu,
                        )
                        .into_any_element()
                    }
                }
            })
            .collect()
    }

    /// A row of the list, in either density: selected by a click, opened
    /// by a double click, and the menu's anchor on a right click.
    fn row_line(
        &self,
        pid: u32,
        is_selected: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(("process", pid as usize))
            .cursor_pointer()
            .when(is_selected, |row| {
                row.bg(theme.selected_bg).text_color(theme.selected_fg)
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.table.select_pid(pid);
                window.focus(&this.focus_handle);
                if event.click_count() == 2 {
                    this.toggle_detail_for_selected(cx);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle);
                    this.open_menu(pid, event.position, cx);
                }),
            )
    }

    /// The process's name after its tree guides and fold marker. Those
    /// are set in `mono`, whatever the row's font, so the guides of
    /// neighbouring rows join up.
    fn name_cell(
        &self,
        row: RowView<'_>,
        theme: &Theme,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Div {
        let pid = row.process.pid;
        let marker = match row.fold {
            Fold::Leaf => "",
            Fold::Open => "▾ ",
            Fold::Closed => "▸ ",
        };
        div()
            .flex()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .font_family(mono)
                    .child(div().text_color(theme.faint).child(row.guides.to_owned()))
                    .child(
                        button(("fold", pid as usize), marker, theme)
                            .text_color(theme.muted)
                            // The row's own click would select it, and a
                            // quick second click on the marker would open
                            // the details.
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.table.select_pid(pid);
                                window.focus(&this.focus_handle);
                                this.table.toggle_fold();
                                cx.notify();
                            })),
                    ),
            )
            .child(div().min_w_0().truncate().child(row.process.name.clone()))
    }

    /// btop's detail panel: the process's CPU over time on the left, its
    /// facts on the right, and the full command underneath.
    fn render_detail(
        &self,
        detail: &Detail,
        theme: &Theme,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let process = &detail.last;
        // One core fully busy is the least the graph scales to, so a
        // process ticking over at a few percent of a core stays small.
        let floor = 1.0 / self.core_count.max(1) as f32;
        let (cpu, peak) = scaled(&detail.cpu, DETAIL_HISTORY_LEN, floor);
        let parent = process.parent.map(|pid| match self.table.find(pid) {
            Some(parent) => format!("{} ({pid})", parent.name),
            None => pid.to_string(),
        });
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let memory = share(process.memory, self.total_memory);

        let fact = |label: &'static str, value: String| {
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .w(chars(8.0))
                        .flex_shrink_0()
                        .text_color(theme.muted)
                        .child(label),
                )
                .child(div().min_w_0().truncate().child(value))
        };
        let (state, state_color) = if detail.exited {
            ("exited".to_owned(), theme.highlight)
        } else {
            (process.status.clone(), theme.text)
        };

        // Full: the graph beside the facts, which set the panel's height.
        // Compact: the column is too narrow for that, so the graph sits
        // over the facts at a height of its own.
        let compact = self.density == Density::Compact;
        div()
            .w_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .pb_1()
            .mb_1()
            .border_b_1()
            .border_color(theme.faint)
            .font_family(mono)
            .text_xs()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .text_color(theme.title)
                            .child(format!("{} ({})", process.name, process.pid)),
                    )
                    .child(div().text_color(state_color).child(state))
                    .child(div().flex_1())
                    .child(
                        button("close-detail", "esc ✕", theme)
                            .text_color(theme.muted)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.close_detail(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .when(compact, |panel| panel.flex_col())
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        div()
                            .relative()
                            .map(|graph| {
                                if compact {
                                    graph.h(px(72.0))
                                } else {
                                    graph.flex_1()
                                }
                            })
                            .border_1()
                            .border_color(theme.faint)
                            .rounded_sm()
                            .child(graph(
                                cpu,
                                theme.process,
                                GraphStyle::large(Grow::Up, theme.grid),
                            ))
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_1()
                                    .text_color(theme.process.at(process.cpu))
                                    .child(format!(
                                        "{:.1}% · top {:.1}%",
                                        process.cpu * 100.0,
                                        peak * 100.0
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .map(|facts| {
                                if compact {
                                    facts.w_full()
                                } else {
                                    facts.w(chars(44.0))
                                }
                            })
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .child(fact(
                                "Elapsed",
                                elapsed(now.saturating_sub(process.start_time)),
                            ))
                            .child(fact("Parent", parent.unwrap_or_else(|| "none".into())))
                            .child(fact("User", process.user.clone()))
                            .child(fact("Threads", process.threads.to_string()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(chars(8.0))
                                            .flex_shrink_0()
                                            .text_color(theme.muted)
                                            .child("Memory"),
                                    )
                                    .child(div().w(px(60.0)).h(px(10.0)).child(meter(
                                        memory,
                                        theme.used,
                                        theme.meter_empty,
                                    )))
                                    .child(format!(
                                        "{} · {:.1}%",
                                        bytes(process.memory),
                                        memory * 100.0
                                    )),
                            )
                            .child(fact(
                                "Disk",
                                format!(
                                    "R {}/s · W {}/s",
                                    short_bytes(process.disk_read_per_sec as u64),
                                    short_bytes(process.disk_write_per_sec as u64)
                                ),
                            )),
                    ),
            )
            .child(
                div().flex().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.muted)
                        .child(process.command.clone()),
                ),
            )
    }

    /// The right-click menu's entries, each with the keys that do the same.
    fn render_menu(&self, menu: &Menu, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let showing_detail = self
            .detail
            .as_ref()
            .is_some_and(|detail| detail.pid == menu.pid);
        let fold = self
            .table
            .selected_index()
            .and_then(|index| self.table.row(index))
            .map_or(Fold::Leaf, |row| row.fold);
        let mut entries: Vec<(&'static str, Box<dyn Action>)> = vec![(
            if showing_detail {
                "hide details"
            } else {
                "details"
            },
            Box::new(ToggleDetail),
        )];
        match fold {
            Fold::Open => entries.push(("fold", Box::new(ToggleFold))),
            Fold::Closed => entries.push(("unfold", Box::new(ToggleFold))),
            Fold::Leaf => {}
        }
        entries.push(("terminate…", Box::new(Terminate)));
        entries.push(("kill…", Box::new(Kill)));

        let (selected_bg, selected_fg) = (theme.selected_bg, theme.selected_fg);
        let items = entries.into_iter().map(|(label, action)| {
            let keys = keys::shown_for(action.as_ref()).unwrap_or_default();
            div()
                .id(label)
                .h(px(ROW_HEIGHT))
                .px_2()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .cursor_pointer()
                .hover(move |style| style.bg(selected_bg).text_color(selected_fg))
                .child(label)
                .child(div().text_color(theme.muted).child(keys))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.choose(action.as_ref(), window, cx);
                }))
        });
        // Deferred so it paints over the boxes after this one, anchored so
        // it flips inward near the window's edge.
        deferred(
            anchored()
                .position(menu.position)
                .snap_to_window_with_margin(px(4.0))
                .child(
                    div()
                        .id("menu")
                        .occlude()
                        .min_w(chars(22.0))
                        .py_1()
                        .flex()
                        .flex_col()
                        .bg(theme.surface)
                        .border_1()
                        .border_color(theme.proc_box)
                        .rounded_md()
                        .child(
                            div()
                                .px_2()
                                .pb_1()
                                .text_color(theme.title)
                                .child(format!("{} ({})", menu.name, menu.pid)),
                        )
                        .children(items)
                        .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            if matches!(this.mode, Mode::Menu(_)) {
                                this.mode = Mode::Browse;
                                cx.notify();
                            }
                        })),
                ),
        )
        .with_priority(1)
    }

    /// The prompt, filter or last signal's result over the button that
    /// switches density.
    fn render_footer(&self, theme: &Theme) -> impl IntoElement {
        let left: Option<AnyElement> = match &self.mode {
            Mode::Confirm(pending) => Some(
                div()
                    .flex()
                    .gap_2()
                    .text_color(theme.highlight)
                    .child(format!(
                        "Send {} to {} ({})?",
                        pending.signal.name(),
                        pending.name,
                        pending.pid
                    ))
                    .child(action_button("confirm", "[y]es", Confirm, theme))
                    .child(action_button("cancel", "[n]o", Cancel, theme))
                    .into_any_element(),
            ),
            Mode::Filter => Some(
                div()
                    .text_color(theme.title)
                    .child(format!("filter: {}█", self.table.filter()))
                    .into_any_element(),
            ),
            // A signal's result is brief, so it takes the filter's place
            // while it lasts.
            Mode::Browse | Mode::Menu(_) => match &self.status {
                Some(status) => Some(
                    div()
                        .text_color(theme.title)
                        .child(status.text.clone())
                        .into_any_element(),
                ),
                None if !self.table.filter().is_empty() => Some(
                    div()
                        .flex()
                        .gap_2()
                        .child(format!("filter: {}", self.table.filter()))
                        .child(
                            action_button("clear-filter", "esc ✕", ClearFilter, theme)
                                .text_color(theme.muted),
                        )
                        .into_any_element(),
                ),
                None => None,
            },
        };
        let filtered = self.table.len() != self.table.total();
        let count = format!("{}/{}", self.table.len(), self.table.total());
        let line = (left.is_some() || filtered || self.density == Density::Full).then(|| {
            div()
                .flex()
                .flex_shrink_0()
                .justify_between()
                .gap_2()
                .pt_1()
                .border_t_1()
                .border_color(theme.faint)
                .child(div().flex_1().min_w_0().truncate().children(left))
                .child(div().flex_shrink_0().text_color(theme.muted).child(count))
        });
        // The way into the full table, and back. Inverted like the GPU
        // tile, so it reads as the one button on the dashboard.
        let inverted = theme.inverted();
        let label = match self.density {
            Density::Compact => format!("All {} processes", self.table.total()),
            Density::Full => "Back to the overview".to_owned(),
        };
        let switch = action_button("density", label, ToggleDensity, &inverted)
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .h(px(40.0))
            .rounded(px(10.0))
            .bg(inverted.surface)
            .text_color(inverted.text)
            .font_weight(FontWeight::MEDIUM);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .pt_1()
            .children(line)
            .child(switch)
    }
}

/// The one place that knows the column widths, shared by the header and
/// every row so they can't drift apart.
#[allow(clippy::too_many_arguments)]
fn columns<Row: ParentElement + Styled>(
    name_width: gpui::Pixels,
    row: Row,
    pid: impl IntoElement + Styled,
    name: impl IntoElement + Styled,
    command: impl IntoElement + Styled,
    threads: impl IntoElement + Styled,
    user: impl IntoElement + Styled,
    memory: impl IntoElement + Styled,
    cpu: impl IntoElement + Styled,
) -> Row {
    row.w_full()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px_1()
        .child(pid.w(chars(7.0)).flex_shrink_0())
        .child(name.w(name_width).flex_shrink_0().truncate())
        .child(command.flex_1().min_w_0().truncate())
        .child(threads.w(chars(4.0)).flex_shrink_0())
        .child(user.w(chars(9.0)).flex_shrink_0().truncate())
        .child(memory.w(chars(9.0)).flex_shrink_0())
        .child(cpu.w(chars(12.0)).flex_shrink_0())
}

/// Seconds count while a process is young; after an hour they're noise.
fn elapsed(secs: u64) -> String {
    if secs < 3_600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        duration(secs)
    }
}

impl EventEmitter<ViewChanged> for ProcessBox {}
impl EventEmitter<DensityChanged> for ProcessBox {}

impl Focusable for ProcessBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ProcessBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let mono = cx.global::<Fonts>().mono.clone();
        let sort = self.table.sort();
        let tree = match self.table.layout() {
            Layout::Flat => "",
            Layout::Tree => "tree · ",
        };
        let arrow = if sort.descending { "↓" } else { "↑" };
        let sorting = div()
            .flex()
            .flex_shrink_0()
            .gap_1()
            .text_size(px(12.0))
            .text_color(theme.muted)
            .child(tree)
            .child(action_button("sort-previous", "‹", SortPrevious, &theme))
            .child(
                action_button(
                    "sort-reverse",
                    format!("{} {arrow}", sort.column.label()),
                    ReverseSort,
                    &theme,
                )
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text),
            )
            .child(action_button("sort-next", "›", SortNext, &theme));
        let list = uniform_list(
            "processes",
            self.table.len(),
            cx.processor(|this, range, _window, cx| this.render_rows(range, cx)),
        )
        .track_scroll(self.scroll_handle.clone())
        .flex_1();
        // Compact rows are their own thing in the UI font; the full table
        // is a monospace grid with a header row.
        let body = match self.density {
            Density::Compact => div().flex().flex_col().flex_1().min_h_0().child(list),
            Density::Full => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .font_family(mono.clone())
                .text_xs()
                .child(self.render_header(&theme, cx))
                .child(list),
        };

        tile(&theme)
            .flex_1()
            .gap_2()
            .key_context(self.mode.key_context())
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(Self::sort_next))
            .on_action(cx.listener(Self::sort_previous))
            .on_action(cx.listener(Self::reverse_sort))
            .on_action(cx.listener(Self::start_filter))
            .on_action(cx.listener(Self::clear_filter))
            .on_action(cx.listener(Self::commit_filter))
            .on_action(cx.listener(Self::terminate))
            .on_action(cx.listener(Self::kill))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::toggle_tree))
            .on_action(cx.listener(Self::toggle_fold))
            .on_action(cx.listener(Self::toggle_detail))
            .on_action(cx.listener(Self::toggle_density))
            .on_key_down(cx.listener(Self::filter_key_down))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(heading(&theme, theme.proc_box, "Processes"))
                    .child(sorting),
            )
            .children(
                self.detail
                    .as_ref()
                    .map(|detail| self.render_detail(detail, &theme, mono.clone(), cx)),
            )
            .child(body)
            .child(self.render_footer(&theme))
            .children(match &self.mode {
                Mode::Menu(menu) => Some(self.render_menu(menu, &theme, cx)),
                _ => None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(cpu: f32, memory: u64) -> ProcessSample {
        ProcessSample {
            pid: 42,
            parent: Some(1),
            name: "worker".into(),
            command: "worker --busy".into(),
            user: "lukas".into(),
            threads: 4,
            memory,
            cpu,
            lifetime_cpu: cpu,
            start_time: 0,
            status: "Runnable".into(),
            disk_read_per_sec: 0.0,
            disk_write_per_sec: 0.0,
        }
    }

    #[test]
    fn detail_keeps_the_last_reading_after_the_process_exits() {
        let mut detail = Detail::new(&process(0.1, 1024));
        detail.follow(Some(&process(0.3, 2048)));
        detail.follow(None);
        assert!(detail.exited);
        assert_eq!(detail.last.memory, 2048);
        assert_eq!(detail.cpu.tail(10).collect::<Vec<_>>(), [0.1, 0.3]);
    }
}

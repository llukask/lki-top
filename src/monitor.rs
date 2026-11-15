//! The window's root view: a header line over the dashboard's tiles for
//! the latest [`Snapshot`], fed by a sampling loop on the background
//! executor.

use std::time::Instant;

use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::future::{self, Either};

use gpui::{
    App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable, FontWeight, MouseButton,
    SharedString, Subscription, Window, actions, div, prelude::*, px, relative,
};

use crate::boxes::cpu::CpuBox;
use crate::boxes::disk::DiskBox;
use crate::boxes::gpu::gpu_tile;
use crate::boxes::mem::memory_tile;
use crate::boxes::net::NetBox;
use crate::boxes::proc::{Density, DensityChanged, ProcessBox, ViewChanged};
use crate::keys;
use crate::rates::Rates;
use crate::sample::{ProcessList, Sampler, Snapshot};
use crate::settings::Settings;
use crate::theme::{self, Fonts, Theme};
use crate::ui::{Notice, action_button, duration};

actions!(
    lki_top,
    [
        LongerInterval,
        ShorterInterval,
        MoreGraphSamples,
        FewerGraphSamples,
        NextTheme,
        PreviousTheme,
        NextInterface,
        PreviousInterface,
        ShowHelp,
        CloseHelp,
        Quit,
    ]
);

pub struct Monitor {
    /// The latest reading, for the boxes that show its current values.
    snapshot: Option<Snapshot>,
    cpu: CpuBox,
    disks: DiskBox,
    net: NetBox,
    processes: Entity<ProcessBox>,
    rates: Rates,
    /// Tells the sampling loop about new rates, so a change applies to
    /// the wait already in progress.
    rate_changes: mpsc::UnboundedSender<Rates>,
    /// Every theme `c` steps through, built-in ones first. The one in
    /// use is the [`Theme`] global.
    themes: Vec<Theme>,
    /// Read once: a rename while the app runs is rare enough to ignore.
    hostname: SharedString,
    /// A message about the whole window, such as the theme just picked,
    /// shown in the header for a few seconds.
    notice: Option<Notice>,
    /// Holds the focus while the help overlay is open, so its `Help` key
    /// context replaces the process box's and no key reaches the table.
    help_focus: Option<FocusHandle>,
    _save_on_view_change: Subscription,
    _layout_on_density_change: Subscription,
}

impl Monitor {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        let (rate_changes, mut new_rates) = mpsc::unbounded();
        let mut rates = settings.rates;
        // Counts graph samples; the process list refreshes on every
        // `graphs_per_refresh`-th one, starting with the first.
        let mut tick: u32 = 0;
        cx.spawn(async move |this, cx| {
            let mut sampler = cx
                .background_executor()
                .spawn(async { Sampler::new() })
                .await;
            // The first sample needs a gap after the baseline `new` took.
            cx.background_executor()
                .timer(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL)
                .await;
            loop {
                let with_processes = tick.is_multiple_of(rates.graphs_per_refresh());
                tick = tick.wrapping_add(1);
                let (returned, snapshot, processes) = cx
                    .background_executor()
                    .spawn(async move {
                        let snapshot = sampler.sample();
                        let processes = with_processes.then(|| sampler.sample_processes());
                        (sampler, snapshot, processes)
                    })
                    .await;
                sampler = returned;
                // `update` fails once the window and this view are gone.
                if this
                    .update(cx, |this, cx| this.ingest(snapshot, processes, cx))
                    .is_err()
                {
                    return;
                }

                // Wait one graph interval after this sample. A rate change
                // restarts the wait with the new interval, still counted
                // from the same sample, so going from 5 s to 250 ms takes
                // effect immediately instead of after the old 5 s. It also
                // restarts the count, so the process list follows at once.
                let sampled_at = Instant::now();
                loop {
                    let remaining = rates.graph_interval().saturating_sub(sampled_at.elapsed());
                    if remaining.is_zero() {
                        break;
                    }
                    let timer = cx.background_executor().timer(remaining);
                    match future::select(timer, new_rates.next()).await {
                        Either::Left(_) => break,
                        Either::Right((Some(changed), _)) => {
                            rates = changed;
                            tick = 0;
                        }
                        // The sender lives in the view, so the view is gone.
                        Either::Right((None, _)) => return,
                    }
                }
            }
        })
        .detach();

        let themes = theme::load_all();
        let chosen = settings
            .theme
            .and_then(|name| themes.iter().find(|theme| theme.name == name))
            .unwrap_or(&themes[0])
            .clone();
        cx.set_global(chosen);
        cx.set_global(Fonts::pick(cx));
        let processes = cx.new(|cx| ProcessBox::new(settings.sort, settings.layout, cx));
        let save_on_view_change = cx.subscribe(&processes, |this, _, _: &ViewChanged, cx| {
            this.save_settings(cx)
        });
        let layout_on_density_change =
            cx.subscribe(&processes, |_, _, _: &DensityChanged, cx| cx.notify());
        Self {
            snapshot: None,
            cpu: CpuBox::new(),
            disks: DiskBox::new(),
            net: NetBox::new(settings.net),
            processes,
            rates: settings.rates,
            rate_changes,
            themes,
            hostname: sysinfo::System::host_name()
                .unwrap_or_else(|| "localhost".to_owned())
                .into(),
            notice: None,
            help_focus: None,
            _save_on_view_change: save_on_view_change,
            _layout_on_density_change: layout_on_density_change,
        }
    }

    /// Writes every setting, wherever it changed. A failure shows in the
    /// header; the change itself still applies for this run.
    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let processes = self.processes.read(cx);
        let settings = Settings {
            theme: Some(cx.global::<Theme>().name.to_string()),
            rates: self.rates,
            sort: processes.sort(),
            layout: processes.layout(),
            net: self.net.chosen().clone(),
        };
        if let Err(err) = settings.save() {
            self.show_notice(format!("Couldn't save settings: {err}"), cx);
        }
    }

    fn show_notice(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice = Some(Notice::new(text, cx, |this| &mut this.notice));
        cx.notify();
    }

    /// The process list, when this sample includes one, goes to the
    /// process box; the snapshot stays for the current values.
    fn ingest(
        &mut self,
        snapshot: Snapshot,
        processes: Option<ProcessList>,
        cx: &mut Context<Self>,
    ) {
        self.cpu.ingest(&snapshot);
        self.disks.ingest(&snapshot);
        self.net.ingest(&snapshot);
        if let Some(processes) = processes {
            self.processes
                .update(cx, |processes_box, cx| processes_box.replace(processes, cx));
        }
        self.snapshot = Some(snapshot);
        cx.notify();
    }

    fn set_rates(&mut self, rates: Rates, cx: &mut Context<Self>) {
        self.rates = rates;
        // Fails only once the sampling loop has stopped, and then there
        // is nothing left to retime.
        let _ = self.rate_changes.unbounded_send(rates);
        self.save_settings(cx);
        cx.notify();
    }

    fn longer_interval(&mut self, _: &LongerInterval, _: &mut Window, cx: &mut Context<Self>) {
        self.set_rates(self.rates.step_process_interval(1), cx);
    }

    fn shorter_interval(&mut self, _: &ShorterInterval, _: &mut Window, cx: &mut Context<Self>) {
        self.set_rates(self.rates.step_process_interval(-1), cx);
    }

    fn more_graph_samples(&mut self, _: &MoreGraphSamples, _: &mut Window, cx: &mut Context<Self>) {
        self.set_rates(self.rates.step_graphs_per_refresh(1), cx);
    }

    fn fewer_graph_samples(
        &mut self,
        _: &FewerGraphSamples,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_rates(self.rates.step_graphs_per_refresh(-1), cx);
    }

    fn step_theme(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.themes.len() as isize;
        let current_name = &cx.global::<Theme>().name;
        let current = self
            .themes
            .iter()
            .position(|theme| &theme.name == current_name)
            .unwrap_or(0) as isize;
        let next = self.themes[(current + delta).rem_euclid(count) as usize].clone();
        let notice = format!("Theme: {}", next.name);
        cx.set_global(next);
        self.show_notice(notice, cx);
        // After the theme notice, so a save error replaces it.
        self.save_settings(cx);
        cx.notify();
    }

    fn next_theme(&mut self, _: &NextTheme, _: &mut Window, cx: &mut Context<Self>) {
        self.step_theme(1, cx);
    }

    fn previous_theme(&mut self, _: &PreviousTheme, _: &mut Window, cx: &mut Context<Self>) {
        self.step_theme(-1, cx);
    }

    fn step_interface(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.net.step(delta);
        self.save_settings(cx);
        cx.notify();
    }

    fn next_interface(&mut self, _: &NextInterface, _: &mut Window, cx: &mut Context<Self>) {
        self.step_interface(1, cx);
    }

    fn previous_interface(
        &mut self,
        _: &PreviousInterface,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_interface(-1, cx);
    }

    fn show_help(&mut self, _: &ShowHelp, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus);
        self.help_focus = Some(focus);
        cx.notify();
    }

    fn hide_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.help_focus = None;
        window.focus(&self.processes.focus_handle(cx));
        cx.notify();
    }

    fn close_help(&mut self, _: &CloseHelp, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_help(window, cx);
    }

    fn quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }
}

impl Focusable for Monitor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.processes.focus_handle(cx)
    }
}

impl Monitor {
    /// Host, uptime, load and the power supply's output on the left; notices, refresh rates, the
    /// clock and the key list on the right.
    fn render_header(&self, snapshot: &Snapshot, theme: &Theme) -> Div {
        let now = jiff::Zoned::now();
        let load = snapshot.load_average;
        let muted = |text: String| div().flex_shrink_0().text_color(theme.muted).child(text);
        div()
            .flex()
            .items_baseline()
            .gap_4()
            .flex_shrink_0()
            .px_1()
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.title)
                    .child(self.hostname.clone()),
            )
            .child(muted(format!("up {}", duration(snapshot.uptime_secs))))
            .child(muted(format!(
                "load {:.2} · {:.2} · {:.2}",
                load[0], load[1], load[2]
            )))
            // The output against the unit's rating. What it draws from
            // the wall is more, by its efficiency, and the driver doesn't
            // report that.
            .children(snapshot.psu.as_ref().map(|psu| {
                let power = match psu.rating_w {
                    Some(rating) => format!("{:.0} of {rating:.0} W", psu.output_w),
                    None => format!("{:.0} W out", psu.output_w),
                };
                let temperature = psu
                    .temperature_c
                    .map_or(String::new(), |celsius| format!(" · {celsius:.0} °C"));
                muted(format!(
                    "{} {power}{temperature}",
                    psu.model.unwrap_or("PSU")
                ))
            }))
            .child(div().flex_1().min_w_0().flex().justify_end().children(
                self.notice.as_ref().map(|notice| {
                    div()
                        .truncate()
                        .text_color(theme.title)
                        .child(notice.text.clone())
                }),
            ))
            .child(muted(format!(
                "procs {} ms · graphs {} ms",
                self.rates.process_interval().as_millis(),
                self.rates.graph_interval().as_millis(),
            )))
            .child(muted(now.strftime("%a %-d %b").to_string()))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.title)
                    .child(now.strftime("%H:%M:%S").to_string()),
            )
            .child(
                action_button("show-help", "? keys", ShowHelp, theme)
                    .flex_shrink_0()
                    .text_color(theme.muted),
            )
    }

    /// Three rows of tiles on the left, the compact process tile on the
    /// right.
    fn render_tiles(&self, snapshot: &Snapshot, theme: &Theme) -> Div {
        let row = || div().flex().gap_4().min_h_0();
        // The middle row is as tall as its tallest tile's content, since
        // the memory and GPU tiles have nothing to stretch. The disks
        // tile is as tall as its content too, and the first to shrink in
        // a short window. The CPU row takes the rest for its graphs.
        let left = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_4()
            .child(
                row()
                    .flex_1()
                    // Room for the CPU figure and some of its graph, which
                    // would otherwise go first in a short window.
                    .min_h(px(190.0))
                    .child(self.cpu.render(snapshot, theme).w(relative(0.62)))
                    .child(self.cpu.render_threads(snapshot, theme).flex_1()),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .child(memory_tile(snapshot.memory, theme).flex_1())
                    .child(
                        self.net
                            .render(snapshot, theme, self.rates.graph_interval())
                            .flex_1(),
                    )
                    .children(
                        gpu_tile(&snapshot.gpus, theme)
                            .map(|tile| tile.w(relative(0.25)).min_w(px(210.0))),
                    ),
            )
            .child(self.disks.render(snapshot, theme).min_h_0());
        row().flex_1().child(left).child(
            div()
                .flex()
                .flex_col()
                .w(relative(0.29))
                .min_w(px(340.0))
                .flex_shrink_0()
                .child(self.processes.clone()),
        )
    }
}

impl Render for Monitor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let fonts = cx.global::<Fonts>().clone();
        let root = div()
            .on_action(cx.listener(Self::longer_interval))
            .on_action(cx.listener(Self::shorter_interval))
            .on_action(cx.listener(Self::more_graph_samples))
            .on_action(cx.listener(Self::fewer_graph_samples))
            .on_action(cx.listener(Self::next_theme))
            .on_action(cx.listener(Self::previous_theme))
            .on_action(cx.listener(Self::next_interface))
            .on_action(cx.listener(Self::previous_interface))
            .on_action(cx.listener(Self::show_help))
            .on_action(cx.listener(Self::quit))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .pt(px(16.0))
            .px(px(20.0))
            .pb(px(20.0))
            .bg(theme.ground)
            .text_color(theme.text)
            .font(fonts.sans.clone())
            .text_size(px(13.0));

        // The first snapshot arrives a moment after the window opens.
        let Some(snapshot) = &self.snapshot else {
            return root
                .items_center()
                .justify_center()
                .text_color(theme.muted)
                .child("reading system…");
        };

        let content = match self.processes.read(cx).density() {
            Density::Compact => self.render_tiles(snapshot, &theme),
            Density::Full => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.processes.clone()),
        };
        root.child(self.render_header(snapshot, &theme))
            .child(content)
            .when_some(self.help_focus.clone(), |root, focus| {
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme.ground.opacity(0.8))
                        .key_context(keys::HELP)
                        .track_focus(&focus)
                        .on_action(cx.listener(Self::close_help))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                // gpui gives a focus-tracking element the focus
                                // on mouse down, after this handler, which would
                                // take it back from the process box.
                                window.prevent_default();
                                this.hide_help(window, cx);
                            }),
                        )
                        .child(keys::help(&theme, fonts.mono.clone())),
                )
            })
    }
}

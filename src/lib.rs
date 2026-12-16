//! Kite 示例扩展：番茄钟 / 专注计时器。
//!
//! 演示要点：
//! * 使用 `kite-sdk` 实现完整的 GPUI 视图（自定义环形进度绘制、平滑刷新）；
//! * 通过 `ExtensionHost` 通知宿主重绘、复制文本、关闭扩展；
//! * 使用 GPUI 的异步执行器驱动后台计时任务；
//! * 编译为 `cdylib` DLL，由启动器在运行时加载。

use kite_sdk::gpui::{
    Bounds, ClickEvent, FontWeight, PathBuilder, Rgba, SharedString, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::*, px, quad, rgba, size, transparent_black,
};
use kite_sdk::prelude::*;
use kite_sdk::{Extension, ExtensionHost, export_extension};
use std::f32::consts::PI;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Colour helpers
// ---------------------------------------------------------------------------

fn text_primary() -> Rgba {
    rgb(0xF2F5FB)
}
fn text_muted() -> Rgba {
    rgb(0x8D96AD)
}
fn text_dim() -> Rgba {
    rgb(0x5F6880)
}
fn white(alpha: u8) -> Rgba {
    rgba((0xFFFFFF << 8) | alpha as u32)
}
fn tint(hex: u32, alpha: u8) -> Rgba {
    rgba((hex << 8) | alpha as u32)
}

// ---------------------------------------------------------------------------
// Timer model
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Mode::Focus => "专注",
            Mode::ShortBreak => "短休息",
            Mode::LongBreak => "长休息",
        }
    }

    fn minutes(self) -> u64 {
        match self {
            Mode::Focus => 25,
            Mode::ShortBreak => 5,
            Mode::LongBreak => 15,
        }
    }

    fn accent(self) -> u32 {
        match self {
            Mode::Focus => 0x7C9CFF,
            Mode::ShortBreak => 0x34D399,
            Mode::LongBreak => 0xFBBF24,
        }
    }

    fn gradient_second(self) -> u32 {
        match self {
            Mode::Focus => 0xA78BFA,
            Mode::ShortBreak => 0x22D3EE,
            Mode::LongBreak => 0xFB7185,
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Mode::Focus => "关掉噪音，只做这一件事",
            Mode::ShortBreak => "起身走走，看看远处",
            Mode::LongBreak => "好好休息，再出发",
        }
    }
}

struct FocusExtension {
    host: ExtensionHost,
    mode: Mode,
    /// Total duration of the current mode in milliseconds.
    total_ms: u64,
    /// Remaining time in milliseconds.
    remaining_ms: u64,
    running: bool,
    finished: bool,
    last_tick: Option<Instant>,
    /// Completed focus rounds in this launcher session.
    rounds: u32,
    copy_notice: bool,
}

impl FocusExtension {
    fn reset(&mut self, mode: Mode) {
        self.mode = mode;
        self.total_ms = mode.minutes() * 60 * 1000;
        self.remaining_ms = self.total_ms;
        self.running = false;
        self.finished = false;
        self.last_tick = None;
    }

    fn start_pause(&mut self) {
        if self.finished {
            self.remaining_ms = self.total_ms;
            self.finished = false;
        }
        self.running = !self.running;
        self.last_tick = Some(Instant::now());
        self.copy_notice = false;
    }

    fn advance_phase(&mut self) {
        let next = match self.mode {
            Mode::Focus => {
                if self.rounds > 0 && self.rounds % 4 == 0 {
                    Mode::LongBreak
                } else {
                    Mode::ShortBreak
                }
            }
            Mode::ShortBreak | Mode::LongBreak => Mode::Focus,
        };
        self.reset(next);
    }

    /// Called every 100ms by the async task. Returns true when visuals changed.
    fn tick(&mut self) -> bool {
        if !self.running {
            return false;
        }
        let now = Instant::now();
        let elapsed = self
            .last_tick
            .map(|last| now.saturating_duration_since(last).as_millis() as u64)
            .unwrap_or(0);
        self.last_tick = Some(now);
        if elapsed == 0 {
            return false;
        }
        if self.remaining_ms > elapsed {
            self.remaining_ms -= elapsed;
        } else {
            self.remaining_ms = 0;
            self.running = false;
            self.finished = true;
            self.last_tick = None;
            if self.mode == Mode::Focus {
                self.rounds = self.rounds.saturating_add(1);
            }
        }
        true
    }

    fn remaining_secs(&self) -> u64 {
        // Round up so the display shows 25:00 right after starting and only
        // reaches 00:00 when the timer truly finishes.
        self.remaining_ms.div_ceil(1000)
    }

    fn progress_remaining(&self) -> f32 {
        if self.total_ms == 0 {
            0.0
        } else {
            (self.remaining_ms as f32 / self.total_ms as f32).clamp(0.0, 1.0)
        }
    }

    fn summary(&self) -> String {
        format!(
            "Kite 专注计时 · {} · 剩余 {:02}:{:02} · 已完成 {} 轮",
            self.mode.label(),
            self.remaining_secs() / 60,
            self.remaining_secs() % 60,
            self.rounds
        )
    }

    fn beep(&self) {
        // A soft system notification sound when a phase finishes. Declared
        // directly so extensions do not need any extra Windows bindings.
        #[cfg(windows)]
        {
            #[link(name = "user32")]
            unsafe extern "system" {
                fn MessageBeep(u_type: u32) -> i32;
            }
            unsafe {
                MessageBeep(0x0000_0040);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Extension trait implementation
// ---------------------------------------------------------------------------

impl Extension for FocusExtension {
    fn new(cx: &mut Context<Self>, host: &ExtensionHost) -> Self {
        let mode = Mode::Focus;
        let this = Self {
            host: host.clone(),
            mode,
            total_ms: mode.minutes() * 60 * 1000,
            remaining_ms: mode.minutes() * 60 * 1000,
            running: false,
            finished: false,
            last_tick: None,
            rounds: 0,
            copy_notice: false,
        };

        // GPUI foreground task: ticks ten times per second while the view is
        // alive. The task stops automatically once the entity is dropped.
        cx.spawn(async move |weak, cx| {
            loop {
                let timer = cx.background_executor().timer(Duration::from_millis(100));
                timer.await;
                let alive = weak
                    .update(cx, |ext, cx| {
                        if ext.tick() {
                            if ext.finished {
                                ext.beep();
                            }
                            ext.host.notify(cx);
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        this
    }

    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mode = self.mode;
        let accent_hex = mode.accent();
        let accent = rgb(accent_hex);
        let accent2 = rgb(mode.gradient_second());
        let remaining_fraction = self.progress_remaining();
        let secs = self.remaining_secs();
        let time_text = format!("{:02}:{:02}", secs / 60, secs % 60);
        let rounds = self.rounds;

        // ---- Header: mode presets + round counter -------------------------
        let mut presets = div().flex().items_center().gap(px(6.));
        for (preset_index, preset) in [Mode::Focus, Mode::ShortBreak, Mode::LongBreak].into_iter().enumerate() {
            let active = preset == mode;
            let p_hex = preset.accent();
            let p_accent = rgb(p_hex);
            presets = presets.child(
                div()
                    .id(SharedString::from(format!("mode-{preset_index}")))
                    .h(px(30.))
                    .px(px(14.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(tint(p_hex, 0x28))
                            .border_1()
                            .border_color(tint(p_hex, 0x55))
                            .text_color(p_accent)
                    })
                    .when(!active, |el| {
                        el.bg(white(0x0A))
                            .border_1()
                            .border_color(white(0x0A))
                            .text_color(text_muted())
                            .hover(|style| style.bg(white(0x14)).text_color(text_primary()))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        if this.mode != preset {
                            this.reset(preset);
                            this.copy_notice = false;
                            this.host.notify(cx);
                        }
                    }))
                    .child(preset.label())
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_family("Segoe UI")
                            .text_color(if active { tint(p_hex, 0xCC) } else { text_dim() })
                            .child(format!("{}′", preset.minutes())),
                    ),
            );
        }

        let header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(presets)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(text_dim())
                            .child("本次已完成"),
                    )
                    .child(
                        div()
                            .h(px(22.))
                            .px(px(9.))
                            .rounded_full()
                            .bg(white(0x0C))
                            .border_1()
                            .border_color(white(0x12))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .font_family("Segoe UI")
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_primary())
                            .child(rounds.to_string())
                            .child(div().text_color(text_dim()).font_weight(FontWeight::NORMAL).child("轮")),
                    ),
            );

        // ---- Ring canvas ---------------------------------------------------
        let arc_color = accent;
        let arc_head = accent2;
        let ring = div()
            .relative()
            .size(px(206.))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let center_x = bounds.origin.x + bounds.size.width / 2.0;
                        let center_y = bounds.origin.y + bounds.size.height / 2.0;
                        let radius = 88.0_f32;
                        let segments = 96;

                        // Track circle.
                        let mut track = PathBuilder::stroke(px(11.));
                        for step in 0..=segments {
                            let angle = -PI / 2.0 + 2.0 * PI * step as f32 / segments as f32;
                            let x = center_x + px(radius * angle.cos());
                            let y = center_y + px(radius * angle.sin());
                            if step == 0 {
                                track.move_to(point(x, y));
                            } else {
                                track.line_to(point(x, y));
                            }
                        }
                        if let Ok(path) = track.build() {
                            window.paint_path(path, white(0x10));
                        }

                        // Subtle outer halo.
                        let mut halo = PathBuilder::stroke(px(1.5));
                        for step in 0..=segments {
                            let angle = -PI / 2.0 + 2.0 * PI * step as f32 / segments as f32;
                            let x = center_x + px((radius + 30.0) * angle.cos());
                            let y = center_y + px((radius + 30.0) * angle.sin());
                            if step == 0 {
                                halo.move_to(point(x, y));
                            } else {
                                halo.line_to(point(x, y));
                            }
                        }
                        if let Ok(path) = halo.build() {
                            window.paint_path(path, white(0x08));
                        }

                        // Remaining-time arc.
                        if remaining_fraction > 0.0005 {
                            let arc_segments = ((segments as f32) * remaining_fraction).ceil() as usize;
                            let arc_steps = arc_segments.max(2);
                            let mut arc = PathBuilder::stroke(px(11.));
                            for step in 0..=arc_steps {
                                let portion = (step as f32 / arc_steps as f32) * remaining_fraction;
                                let angle = -PI / 2.0 + 2.0 * PI * portion;
                                let x = center_x + px(radius * angle.cos());
                                let y = center_y + px(radius * angle.sin());
                                if step == 0 {
                                    arc.move_to(point(x, y));
                                } else {
                                    arc.line_to(point(x, y));
                                }
                            }
                            if let Ok(path) = arc.build() {
                                window.paint_path(path, arc_color);
                            }

                            // Bright cap at the moving end of the arc.
                            let end_angle = -PI / 2.0 + 2.0 * PI * remaining_fraction;
                            let cap_x = center_x + px(radius * end_angle.cos());
                            let cap_y = center_y + px(radius * end_angle.sin());
                            let cap = quad(
                                Bounds::new(point(cap_x - px(5.5), cap_y - px(5.5)), size(px(11.), px(11.))),
                                px(5.5),
                                arc_head,
                                px(0.),
                                transparent_black(),
                                Default::default(),
                            );
                            window.paint_quad(cap);
                        }
                    },
                )
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .child(
                        div()
                            .font_family("Segoe UI")
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(50.))
                            .text_color(text_primary())
                            .child(time_text),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if self.running { accent } else { text_muted() })
                            .child(match (self.running, self.finished) {
                                (true, _) => "计时中",
                                (false, true) => "已完成",
                                (false, false) if self.remaining_ms < self.total_ms => "已暂停",
                                _ => mode.label(),
                            }),
                    ),
            );

        // ---- Status line ---------------------------------------------------
        let status_text = if self.finished {
            if mode == Mode::Focus {
                "专注完成，休息一下".to_string()
            } else {
                "休息结束，继续出发".to_string()
            }
        } else {
            mode.hint().to_string()
        };

        let mut session_dots = div().flex().items_center().gap(px(6.));
        let filled = (rounds % 4) as usize;
        for index in 0..4 {
            let active = index < filled || (rounds > 0 && filled == 0);
            session_dots = session_dots.child(
                div()
                    .size(px(5.))
                    .rounded_full()
                    .bg(if active { accent } else { white(0x18) }),
            );
        }

        // ---- Controls ------------------------------------------------------
        let primary_label = if self.finished {
            "再来一轮"
        } else if self.running {
            "暂停"
        } else {
            "开始专注"
        };
        let primary_text = if mode == Mode::LongBreak { rgb(0x1F1600) } else { rgb(0x0B1020) };
        let primary_bg = linear_gradient(
            120.,
            linear_color_stop(accent, 0.0),
            linear_color_stop(accent2, 1.0),
        );

        let controls = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("focus-reset")
                    .h(px(40.))
                    .px(px(18.))
                    .rounded_full()
                    .bg(white(0x0C))
                    .border_1()
                    .border_color(white(0x14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text_muted())
                    .cursor_pointer()
                    .hover(|style| style.bg(white(0x18)).text_color(text_primary()))
                    .active(|style| style.opacity(0.85))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mode = this.mode;
                        this.reset(mode);
                        this.copy_notice = false;
                        this.host.notify(cx);
                    }))
                    .child("重置"),
            )
            .child(
                div()
                    .id("focus-primary")
                    .h(px(42.))
                    .w(px(150.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(primary_bg)
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(primary_text)
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.92))
                    .active(|style| style.opacity(0.82))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.start_pause();
                        this.host.notify(cx);
                    }))
                    .child(primary_label),
            )
            .child(
                div()
                    .id("focus-skip")
                    .h(px(40.))
                    .px(px(18.))
                    .rounded_full()
                    .bg(white(0x0C))
                    .border_1()
                    .border_color(white(0x14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text_muted())
                    .cursor_pointer()
                    .hover(|style| style.bg(white(0x18)).text_color(text_primary()))
                    .active(|style| style.opacity(0.85))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.advance_phase();
                        this.copy_notice = false;
                        this.host.notify(cx);
                    }))
                    .child("下一阶段"),
            );

        // ---- Copy summary (host clipboard service) ------------------------
        let copy_label = if self.copy_notice { "已复制到剪贴板" } else { "复制进度" };
        let copy_button = div()
            .id("focus-copy")
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if self.copy_notice { accent } else { text_dim() })
            .cursor_pointer()
            .hover(|style| style.text_color(text_primary()))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                let summary = this.summary();
                this.host.copy_to_clipboard(cx, summary);
                this.copy_notice = true;
                this.host.notify(cx);
            }))
            .child(copy_label);

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .px(px(6.))
            .py(px(4.))
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(ring)
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if self.finished { accent } else { text_muted() })
                            .child(status_text),
                    )
                    .child(session_dots),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .child(controls)
                    .child(copy_button),
            )
    }
}

export_extension! {
    extension: FocusExtension,
    id: "kite.focus",
    name: "番茄钟",
    version: "0.1.0",
    author: "Kite",
    description: "专注计时器：25 分钟专注 + 5 分钟短休息，自定义 GPUI 环形进度界面",
    icon: "icons/timer.svg",
    accent: 0x7C9CFF,
    commands: [
        {
            keyword: "timer",
            keywords: "pomo,focus,番茄,番茄钟,计时器,专注,计时,jsq,fq,dd",
            title: "番茄钟",
            subtitle: "专注计时 · 25 分钟工作法",
            icon: "icons/timer.svg",
            accent: 0x7C9CFF,
        }
    ],
}

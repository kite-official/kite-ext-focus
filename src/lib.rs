//! Kite 扩展：番茄钟 / 专注计时器（kite-sdk 0.2 / CPUI 插件 ABI v1）。
//!
//! 演示要点：
//! * 旧版 GPUI 扩展迁移到 CPUI 即时模式：状态就是 `FocusPlugin` 上的普通字段，
//!   每帧重新声明界面，交互直接读写字段；
//! * 用 `ui.canvas(...).paint(...)` 自绘环形进度（背景轨道 + 圆头进度弧 + 高亮端点）
//!   与 MM:SS 大号倒计时；
//! * 计时完全由 `Instant` 截止时间驱动：运行时每帧从 `deadline` 计算剩余时间，并用
//!   `ui.request_repaint_after(100ms)` 请求下一次刷新；暂停时保留剩余时长；
//! * 通过 `ctx.copy_text(...)` 复制进度，宿主负责写入剪贴板并弹出提示；
//! * 编译为 `cdylib` DLL，由启动器在运行时加载（导出 `kite_plugin_*` ABI v1 符号）。

use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use cpui::{
    Color, Font, FontWeight, IconName, LineCap, LineJoin, Path, Rect, StrokeStyle, Style, Theme,
    Ui,
};
use kite_sdk::{HostApi, Plugin, PluginCtx, export_plugin};

/// 运行时刷新间隔：计时中每 100ms 重绘一次，让进度环与倒计时保持顺滑。
const TICK: Duration = Duration::from_millis(100);
/// 「已复制」提示在按钮上保留的时长。
const COPY_NOTICE: Duration = Duration::from_millis(1600);

/// 圆环画布边长（逻辑像素）。
const RING_SIZE: f32 = 264.0;
/// 圆环半径与线宽。
const RING_RADIUS: f32 = 100.0;
const RING_STROKE: f32 = 13.0;

// ---------------------------------------------------------------------------
// Timer model
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    const ALL: [Phase; 3] = [Phase::Focus, Phase::ShortBreak, Phase::LongBreak];

    fn label(self) -> &'static str {
        match self {
            Phase::Focus => "专注",
            Phase::ShortBreak => "短休息",
            Phase::LongBreak => "长休息",
        }
    }

    /// 25 分钟工作法：专注 25 分钟，短休息 5 分钟，每 4 轮后长休息 15 分钟。
    fn minutes(self) -> u64 {
        match self {
            Phase::Focus => 25,
            Phase::ShortBreak => 5,
            Phase::LongBreak => 15,
        }
    }

    fn total(self) -> Duration {
        Duration::from_secs(self.minutes() * 60)
    }

    fn hint(self) -> &'static str {
        match self {
            Phase::Focus => "关掉噪音，只做这一件事",
            Phase::ShortBreak => "起身走走，看看远处",
            Phase::LongBreak => "好好休息，再出发",
        }
    }

    /// 阶段自然结束时的提示语。
    fn completion(self) -> &'static str {
        match self {
            Phase::Focus => "专注完成，休息一下",
            Phase::ShortBreak | Phase::LongBreak => "休息结束，继续出发",
        }
    }

    /// 阶段主色：跟随启动器主题（专注 = accent，短休息 = success，长休息 = warning）。
    fn accent(self, theme: &Theme) -> Color {
        match self {
            Phase::Focus => theme.accent,
            Phase::ShortBreak => theme.success,
            Phase::LongBreak => theme.warning,
        }
    }
}

/// 当前阶段结束后要进入的下一阶段。每完成 4 轮专注后进入长休息。
fn next_phase(phase: Phase, rounds: u32) -> Phase {
    match phase {
        Phase::Focus if rounds > 0 && rounds % 4 == 0 => Phase::LongBreak,
        Phase::Focus => Phase::ShortBreak,
        Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
    }
}

struct FocusPlugin {
    phase: Phase,
    /// 当前阶段剩余时长；运行时每帧由 `deadline - now` 得到。
    remaining: Duration,
    running: bool,
    /// 运行中的截止时刻；暂停或未开始时为 `None`。
    deadline: Option<Instant>,
    /// 本次会话已完成的专注轮数。
    rounds: u32,
    /// 当前阶段是否已自然走完（倒计时归零）。
    finished: bool,
    /// 阶段结束提示语（自然完成时设置，切换/重置时清空）。
    message: Option<&'static str>,
    /// 最近一次点击「复制进度」的时刻，用于短暂显示「已复制」。
    copied_at: Option<Instant>,
}

impl FocusPlugin {
    fn fresh() -> Self {
        Self {
            phase: Phase::Focus,
            remaining: Phase::Focus.total(),
            running: false,
            deadline: None,
            rounds: 0,
            finished: false,
            message: None,
            copied_at: None,
        }
    }

    /// 清空当前阶段的计时状态（保留 `phase` 与已完成轮数）。
    fn reset(&mut self) {
        self.remaining = self.phase.total();
        self.running = false;
        self.deadline = None;
        self.finished = false;
        self.message = None;
        self.copied_at = None;
    }

    /// 切换到指定阶段并回到初始状态（暂停在满时长）。
    fn reset_to(&mut self, phase: Phase) {
        self.phase = phase;
        self.reset();
    }

    /// 开始 / 暂停。已完成的阶段再次开始时，从头开始一轮。
    fn toggle_run(&mut self, now: Instant) {
        self.copied_at = None;
        if self.running {
            self.running = false;
            self.deadline = None;
            return;
        }
        if self.finished || self.remaining.is_zero() {
            self.remaining = self.phase.total();
            self.finished = false;
            self.message = None;
        }
        self.running = true;
        self.deadline = Some(now + self.remaining);
    }

    /// 「下一阶段」：放弃当前阶段剩余时间，直接切到下一阶段。
    fn skip(&mut self) {
        let next = next_phase(self.phase, self.rounds);
        self.reset_to(next);
    }

    /// 每帧开头调用：从墙钟截止时间更新剩余时长，并处理自然完成。
    /// 返回 `true` 表示本次调用刚刚走完一个阶段（调用方负责提示音）。
    fn tick(&mut self, now: Instant) -> bool {
        if let Some(at) = self.copied_at
            && now.saturating_duration_since(at) >= COPY_NOTICE
        {
            self.copied_at = None;
        }
        if !self.running {
            return false;
        }
        let Some(deadline) = self.deadline else {
            self.running = false;
            return false;
        };
        if now >= deadline {
            self.remaining = Duration::ZERO;
            self.deadline = None;
            self.running = false;
            self.finished = true;
            if self.phase == Phase::Focus {
                self.rounds = self.rounds.saturating_add(1);
            }
            self.message = Some(self.phase.completion());
            return true;
        }
        self.remaining = deadline.saturating_duration_since(now);
        false
    }

    /// 剩余秒数（向上取整，保证刚开始显示 25:00、真正走完才到 00:00）。
    fn remaining_secs(&self) -> u64 {
        self.remaining.as_millis().div_ceil(1000) as u64
    }

    /// 剩余时间占当前阶段总时长的比例（0..=1），用于进度弧。
    fn progress(&self) -> f32 {
        let total = self.phase.total().as_secs_f32();
        if total <= 0.0 {
            0.0
        } else {
            (self.remaining.as_secs_f32() / total).clamp(0.0, 1.0)
        }
    }

    /// 状态文案：计时中 / 已暂停 / 已完成 / 阶段名。
    fn state_label(&self) -> &'static str {
        if self.running {
            "计时中"
        } else if self.finished {
            "已完成"
        } else if self.remaining < self.phase.total() {
            "已暂停"
        } else {
            self.phase.label()
        }
    }

    /// 圆环下方的说明 / 阶段结束提示语。
    fn status_text(&self) -> &'static str {
        if self.finished {
            self.message.unwrap_or(self.phase.completion())
        } else {
            self.phase.hint()
        }
    }

    /// 复制到剪贴板的进度摘要：阶段、剩余时间与已完成轮数。
    fn summary(&self) -> String {
        let secs = self.remaining_secs();
        format!(
            "Kite 专注计时 · {} · 剩余 {:02}:{:02} · 已完成 {} 轮",
            self.phase.label(),
            secs / 60,
            secs % 60,
            self.rounds
        )
    }
}

// ---------------------------------------------------------------------------
// Ring drawing
// ---------------------------------------------------------------------------

/// 在圆环画布上画出：外圈细环、背景轨道、剩余时间进度弧（圆头 + 高亮端点）、
/// 居中 MM:SS 倒计时与状态文案。
fn paint_ring(p: &mut cpui::Painter<'_>, ring: RingView<'_>, theme: &Theme) {
    let (w, h) = p.size();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let accent = ring.accent;

    // 外圈细环：比背景轨道略大，作为装饰性的 halo。
    p.circle((cx, cy), RING_RADIUS + 22.0, 1.0, theme.border.alpha(0.8));

    // 背景轨道：一个完整圆环。
    p.circle((cx, cy), RING_RADIUS, RING_STROKE, theme.muted);

    // 剩余时间进度弧：从 12 点方向顺时针扫过 fraction 圈。
    let fraction = ring.fraction.clamp(0.0, 1.0);
    if fraction > 0.0005 {
        let start = -PI / 2.0;
        let sweep = TAU * fraction;
        let mut path = Path::new();
        path.arc((cx, cy), RING_RADIUS, start, start + sweep);
        let style = StrokeStyle::new(RING_STROKE)
            .cap(LineCap::Round)
            .join(LineJoin::Round);
        p.stroke_path(&path, style, accent);

        // 弧线末端的高亮圆点（旧版 GPUI 的自绘端点）。
        let end = start + sweep;
        let (ex, ey) = (
            cx + RING_RADIUS * end.cos(),
            cy + RING_RADIUS * end.sin(),
        );
        let r = RING_STROKE / 2.0;
        p.rounded(Rect::new(ex - r, ey - r, RING_STROKE, RING_STROKE), r, ring.end);

        // 进度弧起点的小圆点，让 12 点方向也有一个明确的起点。
        let (sx, sy) = (cx, cy - RING_RADIUS);
        p.rounded(Rect::new(sx - r, sy - r, RING_STROKE, RING_STROKE), r, ring.end);
    }

    // 居中倒计时 MM:SS。
    let time_font = Font::ui(52.0)
        .weight(FontWeight::SEMIBOLD)
        .tabular_nums();
    let time_width = p.measure(time_font, ring.time);
    p.text(
        time_font,
        ((w - time_width) / 2.0, cy - 45.0),
        ring.time,
        theme.foreground,
    );

    // 状态文案：计时中 / 已暂停 / 已完成 / 阶段名。
    let state_font = Font::ui(13.0).weight(FontWeight::MEDIUM);
    let state_width = p.measure(state_font, ring.state);
    p.text(
        state_font,
        ((w - state_width) / 2.0, cy + 24.0),
        ring.state,
        ring.state_color,
    );
}

/// 圆环绘制所需的数据（`Copy`，便于在 `paint` 闭包中使用）。
#[derive(Clone, Copy)]
struct RingView<'a> {
    fraction: f32,
    accent: Color,
    end: Color,
    state_color: Color,
    time: &'a str,
    state: &'a str,
}

// ---------------------------------------------------------------------------
// Plugin implementation
// ---------------------------------------------------------------------------

impl Plugin for FocusPlugin {
    const ID: &'static str = "kite.focus";
    const NAME: &'static str = "番茄钟";
    const KEYWORD: &'static str = "timer";
    const DESCRIPTION: &'static str = "专注计时器：25 分钟专注 + 5 分钟短休息，环形进度与完成提示";
    const VERSION: &'static str = "0.2.0";

    fn new(_host: &HostApi) -> Self {
        Self::fresh()
    }

    fn ui(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx<'_>) {
        let now = Instant::now();
        if self.tick(now) {
            beep();
        }

        // 计时中：请求下一帧（100ms 后）继续刷新；否则只靠交互驱动重绘。
        if self.running {
            ui.request_repaint_after(TICK);
        } else if let Some(at) = self.copied_at {
            let wait = (at + COPY_NOTICE).saturating_duration_since(now);
            if !wait.is_zero() {
                ui.request_repaint_after(wait);
            }
        }

        let theme = ui.theme();
        let mode = self.phase;
        let accent = mode.accent(&theme);
        // 弧线端点色：与主题前景色混合，深色主题更亮、浅色主题更深。
        let accent_end = accent.mix(theme.foreground, 0.38);
        let secs = self.remaining_secs();
        let time_text = format!("{:02}:{:02}", secs / 60, secs % 60);
        let state_label = self.state_label();
        let state_color = if self.running || self.finished {
            accent
        } else {
            theme.muted_foreground
        };
        let status_text = self.status_text();
        let status_color = if self.finished {
            accent
        } else {
            theme.muted_foreground
        };
        let fraction = self.progress();
        let rounds = self.rounds;
        let running = self.running;
        let finished = self.finished;
        let copied = self.copied_at.is_some();
        let is_focus = mode == Phase::Focus;

        let mut preset_click: Option<Phase> = None;
        let mut primary_click = false;
        let mut reset_click = false;
        let mut skip_click = false;
        let mut copy_click = false;

        ui.column()
            .w_fill()
            .h_fill()
            .justify_between()
            .gap(10)
            .children(|ui| {
                // ---- Header: phase presets + completed rounds -------------
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.row().items_center().gap(6).children(|ui| {
                            for phase in Phase::ALL {
                                let active = phase == mode;
                                let label = format!("{} {}′", phase.label(), phase.minutes());
                                let clicked = if active {
                                    ui.button(label).primary().small().clicked()
                                } else {
                                    ui.button(label).ghost().small().clicked()
                                };
                                if clicked && !active {
                                    preset_click = Some(phase);
                                }
                            }
                        });
                        ui.row().items_center().gap(8).children(|ui| {
                            ui.text("本次已完成")
                                .text_size(11.5)
                                .text_color(theme.muted_foreground);
                            ui.container(
                                Style::row()
                                    .h(24)
                                    .px(10)
                                    .items_center()
                                    .rounded(12)
                                    .bg(theme.muted)
                                    .border(1, theme.border),
                            )
                            .children(|ui| {
                                ui.text(format!("{rounds} 轮"))
                                    .text_size(12.0)
                                    .font_semibold()
                                    .text_color(theme.foreground);
                            });
                        });
                    });

                // ---- Center: ring + status + session dots ------------------
                ui.column()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        let ring = RingView {
                            fraction,
                            accent,
                            end: accent_end,
                            state_color,
                            time: &time_text,
                            state: state_label,
                        };
                        ui.canvas(RING_SIZE, RING_SIZE).paint(|p| {
                            paint_ring(p, ring, &theme);
                        });
                        ui.text(status_text)
                            .text_size(13.0)
                            .font_medium()
                            .text_color(status_color);
                        // 本轮 4 个专注的进度点。
                        ui.canvas(42, 8).paint(|p| {
                            let filled = (rounds % 4) as usize;
                            for index in 0..4 {
                                let active = index < filled || (rounds > 0 && filled == 0);
                                let color = if active { accent } else { theme.border };
                                p.rounded(
                                    Rect::new(index as f32 * 12.0, 1.0, 6.0, 6.0),
                                    3.0,
                                    color,
                                );
                            }
                        });
                    });

                // ---- Footer: controls + copy progress ---------------------
                ui.column()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        ui.row().items_center().gap(10).children(|ui| {
                            if ui
                                .button("重置")
                                .outline()
                                .large()
                                .icon(IconName::RotateCcw)
                                .tooltip("把当前阶段恢复到满时长并暂停")
                                .clicked()
                            {
                                reset_click = true;
                            }

                            let (primary_label, primary_icon) = if finished {
                                ("再来一轮", IconName::RotateCcw)
                            } else if running {
                                ("暂停", IconName::Pause)
                            } else if is_focus {
                                ("开始专注", IconName::Play)
                            } else {
                                ("开始休息", IconName::Play)
                            };
                            if ui
                                .button(primary_label)
                                .primary()
                                .large()
                                .w(160)
                                .icon(primary_icon)
                                .clicked()
                            {
                                primary_click = true;
                            }

                            if ui
                                .button("下一阶段")
                                .outline()
                                .large()
                                .icon_end(IconName::SkipForward)
                                .tooltip("结束当前阶段并切换到下一阶段")
                                .clicked()
                            {
                                skip_click = true;
                            }
                        });

                        let copy_label = if copied {
                            "已复制到剪贴板"
                        } else {
                            "复制进度"
                        };
                        let copy_icon = if copied {
                            IconName::Check
                        } else {
                            IconName::Copy
                        };
                        if ui
                            .button(copy_label)
                            .link()
                            .small()
                            .icon(copy_icon)
                            .tooltip("复制当前阶段、剩余时间与已完成轮数")
                            .clicked()
                        {
                            copy_click = true;
                        }
                    });
            });

        // ---- Apply interactions after the tree is declared -----------------
        if let Some(phase) = preset_click {
            self.reset_to(phase);
        }
        if reset_click {
            self.reset();
        }
        if skip_click {
            self.skip();
        }
        if primary_click {
            self.toggle_run(now);
        }
        if copy_click {
            let summary = self.summary();
            ctx.copy_text(&summary);
            self.copied_at = Some(now);
        }
    }
}

/// 阶段自然结束时的系统提示音（Windows）。扩展不需要额外依赖。
fn beep() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBeep(u_type: u32) -> i32;
        }
        // SAFETY: `MessageBeep` is a plain Win32 call with a constant argument;
        // it has no preconditions and its return value is advisory only.
        unsafe {
            MessageBeep(0x0000_0040);
        }
    }
}

export_plugin!(FocusPlugin);

// ---------------------------------------------------------------------------
// Tests (`cargo test`)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const START: Duration = Duration::from_secs(25 * 60);

    #[test]
    fn phase_durations_match_the_pomodoro_plan() {
        assert_eq!(Phase::Focus.minutes(), 25);
        assert_eq!(Phase::ShortBreak.minutes(), 5);
        assert_eq!(Phase::LongBreak.minutes(), 15);
        assert_eq!(Phase::Focus.total(), START);
        assert_eq!(Phase::ShortBreak.total(), Duration::from_secs(5 * 60));
        assert_eq!(Phase::LongBreak.total(), Duration::from_secs(15 * 60));
    }

    #[test]
    fn fresh_plugin_is_paused_at_full_focus_time() {
        let plugin = FocusPlugin::fresh();
        assert_eq!(plugin.phase, Phase::Focus);
        assert_eq!(plugin.remaining, START);
        assert!(!plugin.running);
        assert!(plugin.deadline.is_none());
        assert!(!plugin.finished);
        assert_eq!(plugin.rounds, 0);
        assert_eq!(plugin.remaining_secs(), 25 * 60);
        assert_eq!(plugin.progress(), 1.0);
        assert_eq!(plugin.state_label(), "专注");
    }

    #[test]
    fn running_uses_a_wall_clock_deadline() {
        let now = Instant::now();
        let mut plugin = FocusPlugin::fresh();
        plugin.toggle_run(now);
        assert!(plugin.running);
        assert_eq!(plugin.deadline, Some(now + START));

        let completed = plugin.tick(now + Duration::from_secs(10));
        assert!(!completed);
        assert_eq!(plugin.remaining, Duration::from_secs(25 * 60 - 10));
        assert_eq!(plugin.state_label(), "计时中");
        // 25:00 的剩余时长向上取整显示。
        assert_eq!(plugin.remaining_secs(), 1490);

        // 暂停后保留剩余时长，时间流逝不会再减少它。
        plugin.toggle_run(now + Duration::from_secs(10));
        assert!(!plugin.running);
        assert!(plugin.deadline.is_none());
        plugin.tick(now + Duration::from_secs(120));
        assert_eq!(plugin.remaining, Duration::from_secs(25 * 60 - 10));
        assert_eq!(plugin.state_label(), "已暂停");

        // 继续：以上次保留的剩余时长重新计算截止时刻。
        let resume = now + Duration::from_secs(120);
        plugin.toggle_run(resume);
        assert!(plugin.running);
        assert_eq!(
            plugin.deadline,
            Some(resume + Duration::from_secs(25 * 60 - 10))
        );
    }

    #[test]
    fn finishing_focus_counts_a_round_and_shows_the_completion_message() {
        let now = Instant::now();
        let mut plugin = FocusPlugin::fresh();
        plugin.toggle_run(now);
        let completed = plugin.tick(now + START + Duration::from_millis(1));
        assert!(completed);
        assert_eq!(plugin.remaining, Duration::ZERO);
        assert!(!plugin.running);
        assert!(plugin.finished);
        assert!(plugin.deadline.is_none());
        assert_eq!(plugin.rounds, 1);
        assert_eq!(plugin.remaining_secs(), 0);
        assert_eq!(plugin.state_label(), "已完成");
        assert_eq!(plugin.status_text(), "专注完成，休息一下");

        // 「再来一轮」重新开始当前阶段。
        plugin.toggle_run(now + START + Duration::from_secs(5));
        assert!(plugin.running);
        assert!(!plugin.finished);
        assert!(plugin.message.is_none());
        assert_eq!(plugin.remaining, START);
        assert_eq!(plugin.remaining_secs(), 25 * 60);
    }

    #[test]
    fn empty_remaining_is_never_shown_as_a_second() {
        let mut plugin = FocusPlugin::fresh();
        plugin.remaining = Duration::from_millis(1);
        assert_eq!(plugin.remaining_secs(), 1);
        plugin.remaining = Duration::from_millis(1001);
        assert_eq!(plugin.remaining_secs(), 2);
    }

    #[test]
    fn next_phase_long_break_after_every_fourth_focus_round() {
        assert_eq!(next_phase(Phase::Focus, 0), Phase::ShortBreak);
        assert_eq!(next_phase(Phase::Focus, 1), Phase::ShortBreak);
        assert_eq!(next_phase(Phase::Focus, 3), Phase::ShortBreak);
        assert_eq!(next_phase(Phase::Focus, 4), Phase::LongBreak);
        assert_eq!(next_phase(Phase::Focus, 8), Phase::LongBreak);
        assert_eq!(next_phase(Phase::ShortBreak, 4), Phase::Focus);
        assert_eq!(next_phase(Phase::LongBreak, 4), Phase::Focus);
    }

    #[test]
    fn skip_advances_phase_and_keeps_completed_rounds() {
        let mut plugin = FocusPlugin::fresh();
        plugin.rounds = 4;
        plugin.skip();
        assert_eq!(plugin.phase, Phase::LongBreak);
        assert_eq!(plugin.remaining, Phase::LongBreak.total());
        assert!(!plugin.running);
        assert!(!plugin.finished);
        assert_eq!(plugin.rounds, 4);
        assert_eq!(plugin.state_label(), "长休息");

        plugin.skip();
        assert_eq!(plugin.phase, Phase::Focus);
        assert_eq!(plugin.remaining, START);
        assert_eq!(plugin.rounds, 4);
    }

    #[test]
    fn break_completion_does_not_add_a_round_and_says_rest_is_over() {
        let now = Instant::now();
        let mut plugin = FocusPlugin::fresh();
        plugin.reset_to(Phase::ShortBreak);
        plugin.rounds = 2;
        plugin.toggle_run(now);
        let completed = plugin.tick(now + Phase::ShortBreak.total() + Duration::from_millis(1));
        assert!(completed);
        assert!(plugin.finished);
        assert_eq!(plugin.rounds, 2);
        assert_eq!(plugin.status_text(), "休息结束，继续出发");
        assert_eq!(plugin.state_label(), "已完成");
    }

    #[test]
    fn reset_clears_the_running_timer_but_keeps_rounds() {
        let now = Instant::now();
        let mut plugin = FocusPlugin::fresh();
        plugin.rounds = 3;
        plugin.toggle_run(now);
        plugin.tick(now + Duration::from_secs(42));
        plugin.reset();
        assert_eq!(plugin.phase, Phase::Focus);
        assert_eq!(plugin.remaining, START);
        assert!(!plugin.running);
        assert!(!plugin.finished);
        assert!(plugin.deadline.is_none());
        assert!(plugin.message.is_none());
        assert_eq!(plugin.rounds, 3);
    }

    #[test]
    fn copying_marks_a_temporary_notice() {
        let now = Instant::now();
        let mut plugin = FocusPlugin::fresh();
        plugin.rounds = 2;
        plugin.toggle_run(now);
        plugin.tick(now + Duration::from_secs(90));
        assert_eq!(plugin.summary(), "Kite 专注计时 · 专注 · 剩余 23:30 · 已完成 2 轮");

        plugin.copied_at = Some(now);
        plugin.tick(now + Duration::from_millis(500));
        assert!(plugin.copied_at.is_some());
        plugin.tick(now + COPY_NOTICE);
        assert!(plugin.copied_at.is_none());
    }

    #[test]
    fn summary_reports_finished_state_as_zero_remaining() {
        let now = Instant::now();
        let mut plugin = FocusPlugin::fresh();
        plugin.toggle_run(now);
        plugin.tick(now + START);
        assert_eq!(plugin.summary(), "Kite 专注计时 · 专注 · 剩余 00:00 · 已完成 1 轮");
    }

    #[test]
    fn progress_tracks_remaining_fraction() {
        let now = Instant::now();
        let mut plugin = FocusPlugin::fresh();
        plugin.toggle_run(now);
        plugin.tick(now + Duration::from_secs(6 * 60));
        assert!((plugin.progress() - 0.76).abs() < 1e-6);
        assert!((plugin.remaining_secs() as f64 / 60.0 - 19.0).abs() < 1e-9);
    }
}

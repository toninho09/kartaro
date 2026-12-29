//! The scroll bench (`--bench-scroll`) and the time measurements.
//! Doc: docs/cli/commands.md

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{Context, Window, point};

use crate::theme::px;

use super::{GroupBy, KartaroApp};

/// The scroll bench (`--bench-scroll`): the duration and the pixels of each frame.
pub(super) const BENCH_DURATION: Duration = Duration::from_secs(3);

pub(super) const BENCH_STEP: f32 = 240.;

/// The state of the scroll bench. It measures the time between two frames and the time of each render.
pub(super) struct Bench {
    pub(super) started: Instant,
    pub(super) last: Option<Instant>,
    pub(super) intervals: Vec<f32>,
    pub(super) renders: Vec<f32>,
    pub(super) offset: f32,
}

impl Bench {
    /// Records one frame. Returns `false` when the bench is done.
    pub(super) fn frame(&mut self) -> bool {
        let now = Instant::now();
        if let Some(last) = self.last {
            self.intervals.push(ms(now - last));
        }
        self.last = Some(now);
        self.offset += BENCH_STEP;
        now.duration_since(self.started) < BENCH_DURATION
    }

    /// Prints the result: the intervals between two frames and the time of the renders.
    pub(super) fn print(self, refresh: Option<Duration>) {
        let budget = refresh.map(|r| ms(r) * 1.5).unwrap_or(25.);
        let over = self.intervals.iter().filter(|i| **i > budget).count();
        let hz = refresh.map(|r| format!("{:.0} Hz", 1000. / ms(r))).unwrap_or_else(|| "?".into());
        eprintln!(
            "kartaro: scroll bench: {} frames, display {hz}, interval avg {:.1} ms, p95 {:.1} ms, max {:.1} ms, \
             over budget {over}, render avg {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            self.renders.len(),
            avg(&self.intervals),
            p95(&self.intervals),
            max(&self.intervals),
            avg(&self.renders),
            p95(&self.renders),
            max(&self.renders)
        );
    }
}

impl KartaroApp {
    /// The scroll bench: runs after each frame. It moves the scroll of the first column and asks for a new frame.
    pub(super) fn bench_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut bench) = self.bench.take() else { return };
        if self.group_by == GroupBy::None {
            self.scrolls[0].0.borrow().base_handle.set_offset(point(px(0.), px(bench.offset)));
        } else {
            self.lane_scrolls[0].set_offset_from_scrollbar(point(px(0.), px(-bench.offset)));
        }
        if !bench.frame() {
            bench.print(window.refresh_interval(cx));
            return;
        }
        self.bench = Some(bench);
        cx.notify();
        let this = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| this.bench_step(window, cx));
            }
        });
    }
}

pub(super) fn lap(label: &str, t: &mut Instant, on: bool) {
    let n = Instant::now();
    if on {
        eprintln!("kartaro:   reload {label} {:.2} ms", ms(n - *t));
    }
    *t = n;
}

pub(super) fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.
}

pub(super) fn avg(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

pub(super) fn p95(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s.get(s.len().saturating_sub(1) * 95 / 100).copied().unwrap_or(0.)
}

pub(super) fn max(v: &[f32]) -> f32 {
    v.iter().cloned().fold(0., f32::max)
}

/// The time of the system clock, in microseconds. The latency test compares it with the write.
pub(super) fn unix_us() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0)
}

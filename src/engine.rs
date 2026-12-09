//! Click and macro worker threads. Timings are copied from core/clicker_engine.py and
//! core/macro_engine.py; change them only with a real-hardware test.
use crate::config::{AutoKey, ClickerConfig, MacroStep};
use crate::hotkey;
use crate::win::input::{cursor_pos, move_cursor, send_button, send_click, send_key, send_keys};
use crate::win::timer::{precise_sleep, TimerResolution};
use rand::Rng;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type Notify = Arc<dyn Fn() + Send + Sync>;

/// Thread handle + stop flag shared by both engines.
#[derive(Default)]
struct Worker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    fn is_running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }

    fn start(&mut self, body: impl FnOnce(&AtomicBool) + Send + 'static, on_stopped: Notify) {
        if self.is_running() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = stop.clone();
        self.handle = Some(std::thread::spawn(move || {
            let _res = TimerResolution::new();
            body(&stop);
            on_stopped();
        }));
    }

    /// Waits up to 0.5 s. The handle is kept while the thread is still alive so is_running stays
    /// true and a quick restart can't launch a second loop.
    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_millis(500);
        while self.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        if !self.is_running() {
            self.handle = None;
        }
    }
}

#[derive(Clone, Debug)]
pub struct ClickSettings {
    pub interval_ms: f64,
    pub button: String,
    pub click_type: String,
    pub fixed: Option<(i32, i32)>,
    pub repeat: u64, // 0 = until stopped
    pub jitter: bool,
    pub jitter_pct: f64, // 0.10 = ±10 %
    pub jitter_px: i32,
    pub restore_cursor: bool,
}

impl ClickSettings {
    pub fn from_config(c: &ClickerConfig) -> Self {
        Self {
            interval_ms: c.total_interval_ms().max(1) as f64,
            button: c.mouse_button.clone(),
            click_type: c.click_type.clone(),
            fixed: (c.location_mode == "fixed").then_some((c.fixed_x as i32, c.fixed_y as i32)),
            repeat: if c.repeat_mode == "count" { c.repeat_count.max(1) as u64 } else { 0 },
            jitter: c.jitter_enabled,
            jitter_pct: c.jitter_interval_pct.max(0) as f64 / 100.0,
            jitter_px: c.jitter_position_px.max(0) as i32,
            restore_cursor: c.restore_cursor,
        }
    }
}

#[derive(Default)]
pub struct Clicker {
    worker: Worker,
    pub count: Arc<AtomicU64>,
}

impl Clicker {
    pub fn is_running(&self) -> bool {
        self.worker.is_running()
    }

    pub fn stop(&mut self) {
        self.worker.stop();
    }

    pub fn start(&mut self, s: ClickSettings, on_stopped: Notify) {
        if self.is_running() {
            return;
        }
        self.count.store(0, Ordering::SeqCst);
        let count = self.count.clone();
        self.worker.start(move |stop| click_loop(&s, stop, &count), on_stopped);
    }
}

/// How long each auto-click keeps the button down. Games that read mouse state once per frame
/// missed ~90% of 2 ms presses at 60 fps (measured), so hold up to ~2 frames, but never more
/// than 40% of the interval so high CPS still has a release between clicks.
fn click_hold_ms(interval_ms: f64) -> u64 {
    (interval_ms * 0.4).clamp(1.0, 30.0) as u64
}

fn click_loop(s: &ClickSettings, stop: &AtomicBool, count: &AtomicU64) {
    if s.click_type == "hold_down" {
        // Keep the button pressed until stopped, so the user can drag windows/files
        if let Some((x, y)) = s.fixed {
            move_cursor(x, y);
        }
        send_button(&s.button, true);
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        send_button(&s.button, false);
        return;
    }
    let clicks = match s.click_type.as_str() {
        "double" => 2,
        "triple" => 3,
        _ => 1,
    };
    let mut rng = rand::thread_rng();
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let (ox, oy) = cursor_pos();
        let (mut x, mut y) = s.fixed.unwrap_or((ox, oy));
        if s.jitter && s.jitter_px > 0 {
            x += rng.gen_range(-s.jitter_px..=s.jitter_px);
            y += rng.gen_range(-s.jitter_px..=s.jitter_px);
        }
        let moved = s.fixed.is_some() || s.jitter;
        if moved {
            move_cursor(x, y);
            precise_sleep(Duration::from_millis(2), stop);
        }
        send_click(&s.button, clicks, click_hold_ms(s.interval_ms));
        if s.restore_cursor && moved {
            precise_sleep(Duration::from_millis(5), stop);
            move_cursor(ox, oy);
        }
        let n = count.fetch_add(1, Ordering::SeqCst) + 1;
        if s.repeat > 0 && n >= s.repeat {
            break;
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let mut ms = s.interval_ms;
        if s.jitter && s.jitter_pct > 0.0 {
            let v = ms * s.jitter_pct;
            ms = rng.gen_range((ms - v)..=(ms + v));
        }
        wait_next(&mut next, ms, stop);
    }
}

/// Drift-compensated schedule; when behind, restart from now instead of bursting to catch up.
fn wait_next(next: &mut Instant, ms: f64, stop: &AtomicBool) {
    *next += Duration::from_secs_f64(ms.max(1.0) / 1000.0);
    let now = Instant::now();
    if *next > now {
        precise_sleep(*next - now, stop);
    } else {
        *next = now;
    }
}

/// One parsed Auto Key entry.
#[derive(Clone, Debug)]
pub struct KeyJob {
    pub keys: Vec<u32>,
    pub hold: bool,
    pub interval_ms: f64,
}

#[derive(Clone, Debug)]
pub struct KeySettings {
    pub jobs: Vec<KeyJob>,
}

impl KeySettings {
    /// Entries whose key doesn't parse (e.g. not set yet) are skipped; None if none is usable.
    pub fn from_config(k: &AutoKey) -> Option<Self> {
        let jobs: Vec<KeyJob> = k
            .keys
            .iter()
            .filter_map(|e| Some(KeyJob { keys: hotkey::parse(&e.key)?, hold: e.hold, interval_ms: e.interval_ms.max(1) as f64 }))
            .collect();
        (!jobs.is_empty()).then_some(Self { jobs })
    }
}

/// Auto Key worker: taps (or holds) a key or combo on the same schedule rules as the clicker.
#[derive(Default)]
pub struct KeyPresser {
    worker: Worker,
    pub count: Arc<AtomicU64>,
}

impl KeyPresser {
    pub fn is_running(&self) -> bool {
        self.worker.is_running()
    }

    pub fn stop(&mut self) {
        self.worker.stop();
    }

    pub fn start(&mut self, s: KeySettings, on_stopped: Notify) {
        if self.is_running() {
            return;
        }
        self.count.store(0, Ordering::SeqCst);
        let count = self.count.clone();
        self.worker.start(move |stop| key_loop(&s, stop, &count), on_stopped);
    }
}

/// Drives every entry on one thread: held keys go down at start and up at stop; each tapped key
/// keeps its own down/up schedule, so one key's press never delays another's.
fn key_loop(s: &KeySettings, stop: &AtomicBool, count: &AtomicU64) {
    struct Tap<'a> {
        keys: &'a [u32],
        interval: Duration,
        hold: Duration,
        next_down: Instant,
        up_at: Option<Instant>,
    }
    let held: Vec<&[u32]> = s.jobs.iter().filter(|j| j.hold).map(|j| j.keys.as_slice()).collect();
    held.iter().flat_map(|k| k.iter()).for_each(|vk| send_key(*vk, true));
    let start = Instant::now();
    let mut taps: Vec<Tap> = s
        .jobs
        .iter()
        .filter(|j| !j.hold)
        .map(|j| Tap {
            keys: &j.keys,
            interval: Duration::from_secs_f64(j.interval_ms / 1000.0),
            // Same hold rule as clicks: frame-polling games need the key down for a frame or two
            hold: Duration::from_millis(click_hold_ms(j.interval_ms)),
            next_down: start,
            up_at: None,
        })
        .collect();
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        for t in taps.iter_mut() {
            match t.up_at {
                Some(up) if now >= up => {
                    t.keys.iter().rev().for_each(|vk| send_key(*vk, false));
                    t.up_at = None;
                }
                None if now >= t.next_down => {
                    t.keys.iter().for_each(|vk| send_key(*vk, true));
                    t.up_at = Some(now + t.hold);
                    count.fetch_add(1, Ordering::SeqCst);
                    // Drift-compensated; when behind, restart from now instead of bursting
                    t.next_down += t.interval;
                    if t.next_down <= now {
                        t.next_down = now + t.interval;
                    }
                }
                _ => {}
            }
        }
        let wake = taps.iter().map(|t| t.up_at.unwrap_or(t.next_down)).min().unwrap_or(now + Duration::from_millis(50));
        precise_sleep(wake.saturating_duration_since(Instant::now()).min(Duration::from_millis(50)), stop);
    }
    for t in taps.iter().filter(|t| t.up_at.is_some()) {
        t.keys.iter().rev().for_each(|vk| send_key(*vk, false));
    }
    held.iter().rev().flat_map(|k| k.iter().rev()).for_each(|vk| send_key(*vk, false));
}

#[derive(Default)]
pub struct MacroRunner {
    worker: Worker,
}

impl MacroRunner {
    pub fn is_running(&self) -> bool {
        self.worker.is_running()
    }

    pub fn stop(&mut self) {
        self.worker.stop();
    }

    /// `repeat` 0 = loop until stopped.
    pub fn start(&mut self, steps: Vec<MacroStep>, repeat: u64, restore_cursor: bool, on_stopped: Notify) {
        if self.is_running() || steps.is_empty() {
            return;
        }
        self.worker.start(move |stop| macro_loop(&steps, repeat, restore_cursor, stop), on_stopped);
    }
}

fn macro_loop(steps: &[MacroStep], repeat: u64, restore: bool, stop: &AtomicBool) {
    let ms = |n: u64| Duration::from_millis(n);
    let mut iterations = 0u64;
    while !stop.load(Ordering::Relaxed) {
        for (i, step) in steps.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            // Delay runs BEFORE the action
            if step.delay_ms > 0 {
                precise_sleep(ms(step.delay_ms as u64), stop);
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let (x, y) = (step.x as i32, step.y as i32);
            match step.action.as_str() {
                "move" if !restore => move_cursor(x, y),
                a if a.starts_with("click_") => {
                    let button = &a["click_".len()..];
                    let orig = restore.then(cursor_pos);
                    move_cursor(x, y);
                    precise_sleep(ms(15), stop);
                    move_cursor(x, y); // re-confirm position before clicking
                    send_click(button, 1, 20);
                    if let Some((ox, oy)) = orig {
                        precise_sleep(ms(20), stop);
                        move_cursor(ox, oy);
                    }
                }
                "key" => {
                    if let Some(keys) = hotkey::parse(&step.key) {
                        send_keys(&keys, 20);
                    }
                }
                _ => {} // wait, or move while restoring the cursor
            }
            if i + 1 == steps.len() {
                precise_sleep(ms(25), stop); // let the last click land before looping
            }
        }
        iterations += 1;
        if repeat > 0 && iterations >= repeat {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::click_hold_ms;

    #[test]
    fn hold_covers_frames_but_leaves_a_release() {
        assert_eq!(click_hold_ms(100.0), 30); // ~2 frames at 60 fps
        assert_eq!(click_hold_ms(50.0), 20);
        assert_eq!(click_hold_ms(10.0), 4); // 100 CPS still releases between clicks
        assert_eq!(click_hold_ms(1.0), 1);
        assert_eq!(click_hold_ms(3_600_000.0), 30);
    }
}

//! Resource monitoring state behind DevTools (PRD FR-03, FR-04).
//!
//! Engine-independent apart from plain data: the app feeds in process samples,
//! memory-report entries, frame timings and console messages; DevTools
//! reads them out.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use browser_resources::{ActivityState, ProcessSample, SampleHistory, TabActivity};

/// Two minutes of history at DevTools' 1s sampling interval.
const SAMPLE_CAPACITY: usize = 120;
const FRAME_CAPACITY: usize = 240;
const CONSOLE_CAPACITY: usize = 1000;
/// A background tab is "inactive" after this long without interaction.
/// Stage 6 will make this a user preference.
pub const INACTIVE_AFTER: Duration = Duration::from_secs(5 * 60);

pub struct Monitor {
    pub samples: SampleHistory,
    /// Average power between the last two samples (Apple Silicon only;
    /// Intel Macs don't expose per-process energy).
    pub power_watts: Option<f64>,
    pub wakeups_per_sec: Option<f64>,
    pub gpu_percent: Option<f64>,
    pub activity: HashMap<u64, TabActivity>,
    pub memory: Option<MemorySnapshot>,
    pub memory_report_pending: bool,
    pub frames: FrameStats,
    pub network: crate::network::NetworkLog,
    pub console: ConsoleLog,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            samples: SampleHistory::new(SAMPLE_CAPACITY),
            power_watts: None,
            wakeups_per_sec: None,
            gpu_percent: None,
            activity: HashMap::new(),
            memory: None,
            memory_report_pending: false,
            frames: FrameStats::default(),
            network: Default::default(),
            console: ConsoleLog::default(),
        }
    }
}

impl Monitor {
    pub fn push_sample(&mut self, sample: ProcessSample) {
        if let Some(prev) = self.samples.latest() {
            // Energy counters that never move (Intel) mean "not available".
            self.power_watts = sample
                .power_watts_since(prev)
                .filter(|_| sample.energy_nanojoules.unwrap_or(0) > 0)
                .or(self.power_watts);
            self.wakeups_per_sec = sample.wakeups_per_sec_since(prev).or(self.wakeups_per_sec);
            self.gpu_percent = sample.gpu_percent_since(prev).or(self.gpu_percent);
        }
        self.samples.push(sample);
    }

    pub fn activity_mut(&mut self, tab: u64) -> &mut TabActivity {
        self.activity
            .entry(tab)
            .or_insert_with(|| TabActivity::new(Instant::now()))
    }

    pub fn state_of(&self, tab: u64, now: Instant) -> ActivityState {
        self.activity
            .get(&tab)
            .map_or(ActivityState::Background, |a| a.state(now, INACTIVE_AFTER))
    }

    pub fn forget_tab(&mut self, tab: u64) {
        self.frames.forget_tab(tab);
        self.network.forget_tab(tab);
        self.activity.remove(&tab);
    }
}

// ---- Per-tab memory attribution ---------------------------------------------

/// Result of one Servo memory report, attributed to tabs by URL.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemorySnapshot {
    pub taken_at: Option<Instant>,
    /// Bytes per tab URL.
    pub per_url: HashMap<String, u64>,
    /// Engine memory that couldn't be tied to a tab (caches, fonts, iframes...).
    pub unattributed: u64,
    /// Sum of all explicit reports.
    pub total: u64,
}

/// Attribute explicit memory-report entries to tabs.
///
/// Servo prefixes per-document reports with `url(<url>)`. Reports for a
/// script thread that hosts several documents use `url(<a>, <b>, ...)`; those
/// are split evenly between the tabs they mention.
pub fn attribute_memory<'a>(
    entries: impl IntoIterator<Item = (&'a str, u64)>,
    tab_urls: &[String],
) -> MemorySnapshot {
    let mut snapshot = MemorySnapshot::default();
    for (first_segment, size) in entries {
        snapshot.total += size;
        let matched: Vec<&String> = first_segment
            .strip_prefix("url(")
            .and_then(|s| s.strip_suffix(')'))
            .map(|inner| {
                let urls: Vec<&str> = inner.split(", ").collect();
                tab_urls.iter().filter(|t| urls.contains(&t.as_str())).collect()
            })
            .unwrap_or_default();
        if matched.is_empty() {
            snapshot.unattributed += size;
            continue;
        }
        let share = size / matched.len() as u64;
        let remainder = size - share * matched.len() as u64;
        for (i, url) in matched.iter().enumerate() {
            let extra = if i == 0 { remainder } else { 0 };
            *snapshot.per_url.entry((*url).clone()).or_default() += share + extra;
        }
    }
    snapshot
}

// ---- Frame timing ------------------------------------------------------------

/// One drawn window frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub at: Instant,
    /// Time to draw the whole window (page composite + chrome), in ms.
    pub draw_ms: f32,
    /// True if the page produced new content for this frame; false for
    /// chrome-only repaints (hover, typing in the address bar...).
    pub page: bool,
}

/// Frame timings, kept per tab: each frame belongs to the tab that was
/// showing when it was drawn.
#[derive(Default)]
pub struct FrameStats {
    tabs: HashMap<u64, VecDeque<Frame>>,
}

impl FrameStats {
    pub fn push(&mut self, tab: u64, frame: Frame) {
        let frames = self.tabs.entry(tab).or_default();
        if frames.len() == FRAME_CAPACITY {
            frames.pop_front();
        }
        frames.push_back(frame);
    }

    pub fn forget_tab(&mut self, tab: u64) {
        self.tabs.remove(&tab);
    }

    fn frames(&self, tab: u64) -> impl DoubleEndedIterator<Item = &Frame> + '_ {
        self.tabs.get(&tab).into_iter().flatten()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn len(&self, tab: u64) -> usize {
        self.tabs.get(&tab).map_or(0, |f| f.len())
    }

    /// New page frames the tab produced in the last second.
    pub fn page_fps(&self, tab: u64, now: Instant) -> usize {
        self.frames(tab)
            .rev()
            .take_while(|f| now.saturating_duration_since(f.at) <= Duration::from_secs(1))
            .filter(|f| f.page)
            .count()
    }

    pub fn percentile_ms(&self, tab: u64, p: f32) -> Option<f32> {
        let mut times: Vec<f32> = self.frames(tab).map(|f| f.draw_ms).collect();
        if times.is_empty() {
            return None;
        }
        times.sort_by(|a, b| a.total_cmp(b));
        let idx = ((p / 100.0) * (times.len() - 1) as f32).round() as usize;
        Some(times[idx.min(times.len() - 1)])
    }

    pub fn recent(&self, tab: u64) -> Vec<Frame> {
        self.frames(tab).copied().collect()
    }
}

// ---- Console -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Log,
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug)]
pub struct ConsoleEntry {
    pub at: Instant,
    pub tab: u64,
    pub level: Level,
    pub message: String,
}

#[derive(Default)]
pub struct ConsoleLog {
    entries: VecDeque<ConsoleEntry>,
    /// Total ever received, including evicted entries.
    pub received: u64,
}

impl ConsoleLog {
    pub fn push(&mut self, entry: ConsoleEntry) {
        if self.entries.len() == CONSOLE_CAPACITY {
            self.entries.pop_front();
        }
        self.received += 1;
        self.entries.push_back(entry);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &ConsoleEntry> {
        self.entries.iter()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn count_at_least(&self, level: Level) -> usize {
        self.entries.iter().filter(|e| e.level >= level).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_split_by_url() {
        let tabs = vec!["https://a/".to_string(), "https://b/".to_string()];
        let snap = attribute_memory(
            [
                ("url(https://a/)", 100),
                ("url(https://b/)", 40),
                ("url(https://a/, https://b/)", 61),
                ("url(https://iframe/)", 7),
                ("fonts", 1000),
            ],
            &tabs,
        );
        assert_eq!(snap.per_url["https://a/"], 100 + 31);
        assert_eq!(snap.per_url["https://b/"], 40 + 30);
        assert_eq!(snap.unattributed, 1007);
        assert_eq!(snap.total, 1208);
    }

    #[test]
    fn frame_stats() {
        let mut f = FrameStats::default();
        let t0 = Instant::now();
        let frame = |i: u64, ms: f32, page: bool| Frame { at: t0 + Duration::from_millis(i * 16), draw_ms: ms, page };
        for i in 0..100 {
            // Every other frame is a page frame; tab 2 gets chrome-only frames.
            f.push(1, frame(i, (i % 10) as f32, i % 2 == 0));
            f.push(2, frame(i, 50.0, false));
        }
        assert_eq!(f.percentile_ms(1, 0.0), Some(0.0));
        assert_eq!(f.percentile_ms(1, 100.0), Some(9.0));
        assert_eq!(f.percentile_ms(2, 50.0), Some(50.0));
        assert_eq!(f.percentile_ms(3, 50.0), None);
        let now = t0 + Duration::from_millis(99 * 16);
        assert_eq!(f.page_fps(1, now), 31); // even frames among the last 63
        assert_eq!(f.page_fps(2, now), 0);
        for i in 0..1000 {
            f.push(1, frame(i, 1.0, true));
        }
        assert_eq!(f.len(1), FRAME_CAPACITY);
        f.forget_tab(1);
        assert_eq!(f.len(1), 0);
    }

    #[test]
    fn console_is_bounded() {
        let mut c = ConsoleLog::default();
        for i in 0..(CONSOLE_CAPACITY + 5) {
            c.push(ConsoleEntry {
                at: Instant::now(),
                tab: 1,
                level: if i % 2 == 0 { Level::Error } else { Level::Log },
                message: i.to_string(),
            });
        }
        assert_eq!(c.iter().count(), CONSOLE_CAPACITY);
        assert_eq!(c.received, (CONSOLE_CAPACITY + 5) as u64);
        assert_eq!(c.iter().next().unwrap().message, "5");
        assert_eq!(c.count_at_least(Level::Error), CONSOLE_CAPACITY / 2);
    }

    #[test]
    fn power_from_consecutive_samples() {
        let mut m = Monitor::default();
        let t0 = Instant::now();
        let s = |t: Instant, e| ProcessSample {
            taken_at: t,
            resident_bytes: 1,
            cpu_percent: 0.0,
            threads: None,
            process_count: 1,
            energy_nanojoules: Some(e),
            wakeups: None,
            gpu_nanos: None,
        };
        m.push_sample(s(t0, 0));
        assert_eq!(m.power_watts, None);
        m.push_sample(s(t0 + Duration::from_secs(2), 3_000_000_000));
        assert_eq!(m.power_watts, Some(1.5));
    }
}

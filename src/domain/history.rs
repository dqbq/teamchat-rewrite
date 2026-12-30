//! Bounded sample history for the owner-only mega dashboard.
//!
//! Two-sample trends answer "which way is it moving right now";
//! history answers "what has it been doing while I was away".
//! Samples are held in memory only, in a fixed-capacity ring, so
//! the dashboard can show min/max/average and a sparkline without
//! a database table or unbounded growth. Owner-only data: the
//! handler decides who may read, this module only remembers.
//!
//! Honesty rules match the rest of the mega system: invalid
//! percents are stored as missing, never as zero, and statistics
//! over no honest samples are `None`, never a fabricated calm.

use crate::domain::thresholds::Level;

/// Samples kept per process. At one owner read a minute this is
/// two hours; the ring drops the oldest, never the newest.
pub const HISTORY_CAPACITY: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MegaSample {
    pub at_secs: i64,
    pub cpu_busy_percent: Option<f64>,
    pub memory_used_percent: Option<f64>,
    pub load_one: Option<f64>,
    pub overall: Level,
}

fn honest_percent(value: Option<f64>) -> Option<f64> {
    match value {
        Some(v) if v.is_finite() && (0.0..=100.0).contains(&v) => Some(v),
        _ => None,
    }
}

fn honest_load(value: Option<f64>) -> Option<f64> {
    match value {
        Some(v) if v.is_finite() && v >= 0.0 => Some(v),
        _ => None,
    }
}

impl MegaSample {
    /// Normalise at the door: a broken sensor reading becomes
    /// missing here so no later statistic can average it in.
    pub fn new(
        at_secs: i64,
        cpu_busy_percent: Option<f64>,
        memory_used_percent: Option<f64>,
        load_one: Option<f64>,
        overall: Level,
    ) -> Self {
        Self {
            at_secs,
            cpu_busy_percent: honest_percent(cpu_busy_percent),
            memory_used_percent: honest_percent(memory_used_percent),
            load_one: honest_load(load_one),
            overall,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SampleHistory {
    samples: Vec<MegaSample>,
    capacity: usize,
}

impl Default for SampleHistory {
    fn default() -> Self {
        Self::new(HISTORY_CAPACITY)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesStats {
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub average: f64,
    pub latest: f64,
}

fn series_stats(values: impl Iterator<Item = f64>) -> Option<SeriesStats> {
    let mut count = 0usize;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0f64;
    let mut latest = 0.0f64;
    for value in values {
        count += 1;
        min = min.min(value);
        max = max.max(value);
        sum += value;
        latest = value;
    }
    if count == 0 {
        None
    } else {
        Some(SeriesStats {
            count,
            min,
            max,
            average: sum / count as f64,
            latest,
        })
    }
}

impl SampleHistory {
    pub const fn new(capacity: usize) -> Self {
        Self {
            samples: Vec::new(),
            // A zero capacity would silently forget everything;
            // clamp to one so the latest sample always survives.
            capacity: if capacity == 0 { 1 } else { capacity },
        }
    }

    pub fn push(&mut self, sample: MegaSample) {
        // Out-of-order samples (clock stepped backwards) would
        // corrupt "latest" and the sparkline order; keep the
        // series monotonic by refusing anything older than the
        // newest held sample. Equal timestamps replace, because
        // two reads in one second are one moment judged twice.
        if let Some(last) = self.samples.last_mut() {
            if sample.at_secs < last.at_secs {
                return;
            }
            if sample.at_secs == last.at_secs {
                *last = sample;
                return;
            }
        }
        self.samples.push(sample);
        while self.samples.len() > self.capacity {
            self.samples.remove(0);
        }
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn latest(&self) -> Option<MegaSample> {
        self.samples.last().copied()
    }

    pub fn oldest(&self) -> Option<MegaSample> {
        self.samples.first().copied()
    }

    /// Seconds covered, oldest to newest. `None` under two
    /// samples: one point has no span, and claiming zero would
    /// read as "just started" forever.
    pub fn span_secs(&self) -> Option<i64> {
        match (self.oldest(), self.latest()) {
            (Some(old), Some(new)) if self.samples.len() > 1 => {
                Some(new.at_secs - old.at_secs)
            }
            _ => None,
        }
    }

    pub fn cpu_stats(&self) -> Option<SeriesStats> {
        series_stats(self.samples.iter().filter_map(|s| s.cpu_busy_percent))
    }

    pub fn memory_stats(&self) -> Option<SeriesStats> {
        series_stats(
            self.samples
                .iter()
                .filter_map(|s| s.memory_used_percent),
        )
    }

    pub fn load_stats(&self) -> Option<SeriesStats> {
        series_stats(self.samples.iter().filter_map(|s| s.load_one))
    }

    /// How many held samples judged at or above `level`. This is
    /// the "how often was it bad" number behind the sparkline.
    pub fn count_at_least(&self, level: Level) -> usize {
        self.samples.iter().filter(|s| s.overall >= level).count()
    }

    /// Worst overall level in the window; empty history is
    /// Unknown, never Ok.
    pub fn worst_overall(&self) -> Level {
        self.samples
            .iter()
            .map(|s| s.overall)
            .fold(Level::Unknown, Level::worst)
            .max(if self.samples.is_empty() {
                Level::Unknown
            } else {
                Level::Ok
            })
    }

    /// ASCII sparkline of one percent series, oldest left.
    /// Missing samples render as a gap, not a dip to zero, so a
    /// dead sensor never looks like an idle machine.
    pub fn cpu_sparkline(&self) -> String {
        sparkline(self.samples.iter().map(|s| s.cpu_busy_percent))
    }

    pub fn memory_sparkline(&self) -> String {
        sparkline(self.samples.iter().map(|s| s.memory_used_percent))
    }
}

const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

pub fn sparkline(values: impl Iterator<Item = Option<f64>>) -> String {
    values
        .map(|value| match honest_percent(value) {
            Some(v) => {
                let idx = ((v / 100.0) * (SPARK.len() - 1) as f64).round() as usize;
                SPARK[idx.min(SPARK.len() - 1)]
            }
            None => '·',
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(at: i64, cpu: Option<f64>, mem: Option<f64>, level: Level) -> MegaSample {
        MegaSample::new(at, cpu, mem, Some(1.0), level)
    }

    #[test]
    fn invalid_percents_become_missing_not_zero() {
        let s = sample(1, Some(f64::NAN), Some(140.0), Level::Unknown);
        assert_eq!(s.cpu_busy_percent, None);
        assert_eq!(s.memory_used_percent, None);
        assert_eq!(MegaSample::new(1, None, None, Some(-2.0), Level::Ok).load_one, None);
    }

    #[test]
    fn ring_drops_oldest_and_keeps_latest() {
        let mut h = SampleHistory::new(3);
        for at in 1..=5 {
            h.push(sample(at, Some(at as f64 * 10.0), Some(50.0), Level::Ok));
        }
        assert_eq!(h.len(), 3);
        assert_eq!(h.oldest().unwrap().at_secs, 3);
        assert_eq!(h.latest().unwrap().at_secs, 5);
        assert_eq!(h.span_secs(), Some(2));
    }

    #[test]
    fn same_second_replaces_and_older_is_refused() {
        let mut h = SampleHistory::new(10);
        h.push(sample(10, Some(10.0), Some(50.0), Level::Ok));
        h.push(sample(10, Some(90.0), Some(50.0), Level::Warn));
        h.push(sample(9, Some(1.0), Some(50.0), Level::Ok));
        assert_eq!(h.len(), 1);
        assert_eq!(h.latest().unwrap().cpu_busy_percent, Some(90.0));
        assert_eq!(h.span_secs(), None);
    }

    #[test]
    fn stats_skip_missing_and_empty_is_none() {
        let mut h = SampleHistory::new(10);
        assert_eq!(h.cpu_stats(), None);
        assert_eq!(h.worst_overall(), Level::Unknown);
        h.push(sample(1, Some(10.0), None, Level::Ok));
        h.push(sample(2, None, Some(80.0), Level::Warn));
        h.push(sample(3, Some(30.0), Some(90.0), Level::Critical));
        let cpu = h.cpu_stats().unwrap();
        assert_eq!(cpu.count, 2);
        assert_eq!(cpu.min, 10.0);
        assert_eq!(cpu.max, 30.0);
        assert_eq!(cpu.average, 20.0);
        assert_eq!(cpu.latest, 30.0);
        assert_eq!(h.memory_stats().unwrap().count, 2);
        assert_eq!(h.load_stats().unwrap().average, 1.0);
        assert_eq!(h.count_at_least(Level::Warn), 2);
        assert_eq!(h.count_at_least(Level::Critical), 1);
        assert_eq!(h.worst_overall(), Level::Critical);
    }

    #[test]
    fn sparkline_gaps_missing_and_scales_percent() {
        assert_eq!(sparkline([Some(0.0), Some(100.0), None].into_iter()), "▁█·");
        let mut h = SampleHistory::new(10);
        h.push(sample(1, Some(0.0), Some(100.0), Level::Ok));
        h.push(sample(2, Some(100.0), Some(0.0), Level::Ok));
        assert_eq!(h.cpu_sparkline(), "▁█");
        assert_eq!(h.memory_sparkline(), "█▁");
        assert!(!h.is_empty());
        assert_eq!(SampleHistory::default().len(), 0);
    }
}

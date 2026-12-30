//! Unified hardware thresholds for the mega system dashboard.
//!
//! One place judges every layer's numbers, so the dashboard header
//! can show a single worst-of verdict instead of three health
//! words the owner must merge in his head. Pure rules: callers
//! pass parsed metrics, this module only compares. Owner-only
//! data — never expose the inputs on a public route.
//!
//! Invalid readings (NaN, negative, above 100%) are never judged
//! Ok: a broken sensor must not paint the dashboard green. They
//! land in `Unknown`, which outranks Ok but not Warn/Critical.

#[derive(Debug, PartialEq, Eq, Clone, Copy, PartialOrd, Ord)]
pub enum Level {
    Ok,
    Unknown,
    Warn,
    Critical,
}

impl Level {
    pub fn label(&self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Unknown => "unknown",
            Level::Warn => "warn",
            Level::Critical => "critical",
        }
    }

    /// Worst of two levels; the dashboard rollup is this folded
    /// over every judged metric.
    pub fn worst(self, other: Level) -> Level {
        self.max(other)
    }
}

/// Percent thresholds shared by CPU-busy and memory-used, kept
/// identical to the per-layer judges so the rollup can never
/// disagree with the layer it summarises.
pub const WARN_PERCENT: f64 = 85.0;
pub const CRITICAL_PERCENT: f64 = 95.0;
/// CPU busy warns earlier than memory: sustained 80% busy leaves
/// no headroom for a spike, memory at 80% is ordinary caching.
pub const CPU_WARN_PERCENT: f64 = 80.0;

fn percent_level(value: Option<f64>, warn: f64) -> Level {
    match value {
        Some(v) if v.is_finite() && (0.0..=100.0).contains(&v) => {
            if v >= CRITICAL_PERCENT {
                Level::Critical
            } else if v >= warn {
                Level::Warn
            } else {
                Level::Ok
            }
        }
        _ => Level::Unknown,
    }
}

pub fn cpu_level(busy_percent: Option<f64>) -> Level {
    percent_level(busy_percent, CPU_WARN_PERCENT)
}

pub fn memory_level(used_percent: Option<f64>) -> Level {
    percent_level(used_percent, WARN_PERCENT)
}

/// Load judged per core: 1.0/core means every core has a runnable
/// task queued, 2.0/core means the queue is twice the machine.
pub fn load_level(load_one: Option<f64>, cpus: usize) -> Level {
    match load_one {
        Some(load) if load.is_finite() && load >= 0.0 && cpus > 0 => {
            let per_cpu = load / cpus as f64;
            if per_cpu >= 2.0 {
                Level::Critical
            } else if per_cpu >= 1.0 {
                Level::Warn
            } else {
                Level::Ok
            }
        }
        _ => Level::Unknown,
    }
}

/// Runnable processes against cores: more runnable than cores is
/// queueing (warn), double is saturation (critical).
pub fn procs_level(procs_running: Option<u64>, cpus: usize) -> Level {
    match procs_running {
        Some(procs) if cpus > 0 => {
            let cores = cpus as u64;
            if procs >= cores.saturating_mul(2) {
                Level::Critical
            } else if procs > cores {
                Level::Warn
            } else {
                Level::Ok
            }
        }
        _ => Level::Unknown,
    }
}

/// I/O errors since boot: any error is worth a look, a flood of
/// them is a failing device, not noise.
pub const IO_ERROR_CRITICAL: u64 = 1_000;

pub fn io_error_level(total_errors: u64) -> Level {
    if total_errors >= IO_ERROR_CRITICAL {
        Level::Critical
    } else if total_errors > 0 {
        Level::Warn
    } else {
        Level::Ok
    }
}

/// Throughput thresholds for the two-sample disk/net rates.
/// Sustained traffic near a gigabit link (125 MB/s) or a SATA
/// disk's ceiling means the device, not the workload, is the
/// bottleneck; warn well before that so the owner sees it coming.
pub const DISK_RATE_WARN_BPS: f64 = 100_000_000.0;
pub const DISK_RATE_CRITICAL_BPS: f64 = 400_000_000.0;
pub const NET_RATE_WARN_BPS: f64 = 50_000_000.0;
pub const NET_RATE_CRITICAL_BPS: f64 = 110_000_000.0;

fn rate_level(bytes_per_sec: Option<f64>, warn: f64, critical: f64) -> Level {
    match bytes_per_sec {
        Some(v) if v.is_finite() && v >= 0.0 => {
            if v >= critical {
                Level::Critical
            } else if v >= warn {
                Level::Warn
            } else {
                Level::Ok
            }
        }
        // No honest rate (first read, stale, counter reset) is
        // Unknown, never a fabricated calm Ok.
        _ => Level::Unknown,
    }
}

/// Worst of a device's two directions; one unknown direction
/// keeps the device from reading Ok.
pub fn disk_rate_level(read_bps: Option<f64>, written_bps: Option<f64>) -> Level {
    rate_level(read_bps, DISK_RATE_WARN_BPS, DISK_RATE_CRITICAL_BPS)
        .worst(rate_level(
            written_bps,
            DISK_RATE_WARN_BPS,
            DISK_RATE_CRITICAL_BPS,
        ))
}

pub fn net_rate_level(rx_bps: Option<f64>, tx_bps: Option<f64>) -> Level {
    rate_level(rx_bps, NET_RATE_WARN_BPS, NET_RATE_CRITICAL_BPS)
        .worst(rate_level(tx_bps, NET_RATE_WARN_BPS, NET_RATE_CRITICAL_BPS))
}

/// Rollup over every device of one kind. No devices at all is
/// Unknown — an empty list must not paint the dashboard green.
pub fn worst_level(levels: impl IntoIterator<Item = Level>) -> Level {
    let mut iter = levels.into_iter();
    match iter.next() {
        None => Level::Unknown,
        Some(first) => iter.fold(first, Level::worst),
    }
}

/// Memory direction between two owner reads. Same honesty rule
/// as every two-sample metric here: first read, same-second
/// read, stale sample (>600s) or an invalid percent is Unknown
/// with no delta — never a fabricated "stable".
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Trend {
    Rising,
    Falling,
    Stable,
    Unknown,
}

impl Trend {
    pub fn label(&self) -> &'static str {
        match self {
            Trend::Rising => "rising",
            Trend::Falling => "falling",
            Trend::Stable => "stable",
            Trend::Unknown => "unknown",
        }
    }
}

/// Percentage-point movement below this between reads is noise
/// (page cache breathing), not a trend worth naming.
pub const MEMORY_TREND_STABLE_PP: f64 = 0.5;

/// Same two-sample rule for any percent metric (CPU busy,
/// memory used): direction only from two honest samples.
pub fn percent_trend(
    earlier_percent: Option<f64>,
    current_percent: Option<f64>,
    age_secs: Option<u64>,
) -> (Trend, Option<f64>) {
    let valid = |v: Option<f64>| match v {
        Some(p) if p.is_finite() && (0.0..=100.0).contains(&p) => Some(p),
        _ => None,
    };
    match (valid(earlier_percent), valid(current_percent), age_secs) {
        (Some(earlier), Some(current), Some(age)) if age > 0 && age <= 600 => {
            let delta = current - earlier;
            let trend = if delta >= MEMORY_TREND_STABLE_PP {
                Trend::Rising
            } else if delta <= -MEMORY_TREND_STABLE_PP {
                Trend::Falling
            } else {
                Trend::Stable
            };
            (trend, Some(delta))
        }
        _ => (Trend::Unknown, None),
    }
}

pub fn memory_trend(
    earlier_used_percent: Option<f64>,
    current_used_percent: Option<f64>,
    age_secs: Option<u64>,
) -> (Trend, Option<f64>) {
    percent_trend(earlier_used_percent, current_used_percent, age_secs)
}

/// A rising percent escalates one step: ok becomes an early
/// warn, warn becomes critical — the owner sees where it is
/// heading, not only where it is. Falling/stable never
/// de-escalate (current level already says the present), and
/// an unknown trend keeps an ok reading from claiming calm.
pub fn escalate_for_trend(level: Level, trend: Trend) -> Level {
    match (level, trend) {
        (Level::Ok, Trend::Rising) => Level::Warn,
        (Level::Warn, Trend::Rising) => Level::Critical,
        (Level::Ok, Trend::Unknown) => Level::Unknown,
        _ => level,
    }
}

/// The one dashboard verdict: hardware levels, disk/net rate
/// levels and trend-escalated CPU/memory all folded together,
/// so no judged metric can hide under a green overall.
pub fn mega_overall(
    levels: &HardwareLevels,
    disk_rate: Level,
    net_rate: Level,
    cpu_trend: Trend,
    memory_trend_value: Trend,
) -> Level {
    levels
        .overall()
        .worst(disk_rate)
        .worst(net_rate)
        .worst(escalate_for_trend(levels.cpu, cpu_trend))
        .worst(escalate_for_trend(levels.memory, memory_trend_value))
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct HardwareLevels {
    pub cpu: Level,
    pub memory: Level,
    pub load: Level,
    pub procs: Level,
    pub io_errors: Level,
}

impl HardwareLevels {
    pub fn overall(&self) -> Level {
        self.cpu
            .worst(self.memory)
            .worst(self.load)
            .worst(self.procs)
            .worst(self.io_errors)
    }
}

pub fn judge(
    cpu_busy_percent: Option<f64>,
    memory_used_percent: Option<f64>,
    load_one: Option<f64>,
    procs_running: Option<u64>,
    cpus: usize,
    io_total_errors: u64,
) -> HardwareLevels {
    HardwareLevels {
        cpu: cpu_level(cpu_busy_percent),
        memory: memory_level(memory_used_percent),
        load: load_level(load_one, cpus),
        procs: procs_level(procs_running, cpus),
        io_errors: io_error_level(io_total_errors),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_boundaries() {
        assert_eq!(cpu_level(Some(79.9)), Level::Ok);
        assert_eq!(cpu_level(Some(80.0)), Level::Warn);
        assert_eq!(cpu_level(Some(95.0)), Level::Critical);
        assert_eq!(memory_level(Some(84.9)), Level::Ok);
        assert_eq!(memory_level(Some(85.0)), Level::Warn);
        assert_eq!(memory_level(Some(100.0)), Level::Critical);
        assert_eq!(memory_level(Some(0.0)), Level::Ok);
    }

    #[test]
    fn invalid_readings_are_unknown_never_ok() {
        assert_eq!(cpu_level(None), Level::Unknown);
        assert_eq!(cpu_level(Some(f64::NAN)), Level::Unknown);
        assert_eq!(cpu_level(Some(f64::INFINITY)), Level::Unknown);
        assert_eq!(memory_level(Some(-1.0)), Level::Unknown);
        assert_eq!(memory_level(Some(100.1)), Level::Unknown);
        assert_eq!(load_level(None, 4), Level::Unknown);
        assert_eq!(load_level(Some(1.0), 0), Level::Unknown);
        assert_eq!(load_level(Some(-0.5), 4), Level::Unknown);
        assert_eq!(procs_level(None, 4), Level::Unknown);
        assert_eq!(procs_level(Some(1), 0), Level::Unknown);
    }

    #[test]
    fn load_and_procs_scale_with_cores() {
        assert_eq!(load_level(Some(3.9), 4), Level::Ok);
        assert_eq!(load_level(Some(4.0), 4), Level::Warn);
        assert_eq!(load_level(Some(8.0), 4), Level::Critical);
        assert_eq!(procs_level(Some(4), 4), Level::Ok);
        assert_eq!(procs_level(Some(5), 4), Level::Warn);
        assert_eq!(procs_level(Some(8), 4), Level::Critical);
    }

    #[test]
    fn io_errors_warn_then_critical() {
        assert_eq!(io_error_level(0), Level::Ok);
        assert_eq!(io_error_level(1), Level::Warn);
        assert_eq!(io_error_level(999), Level::Warn);
        assert_eq!(io_error_level(1_000), Level::Critical);
    }

    #[test]
    fn rate_levels_warn_then_critical_unknown_stays_unknown() {
        assert_eq!(disk_rate_level(Some(0.0), Some(1.0)), Level::Ok);
        assert_eq!(
            disk_rate_level(Some(DISK_RATE_WARN_BPS), Some(0.0)),
            Level::Warn
        );
        assert_eq!(
            disk_rate_level(Some(0.0), Some(DISK_RATE_CRITICAL_BPS)),
            Level::Critical
        );
        assert_eq!(disk_rate_level(None, None), Level::Unknown);
        assert_eq!(disk_rate_level(Some(0.0), None), Level::Unknown);
        assert_eq!(net_rate_level(Some(f64::NAN), Some(0.0)), Level::Unknown);
        assert_eq!(net_rate_level(Some(-1.0), Some(0.0)), Level::Unknown);
        assert_eq!(
            net_rate_level(Some(NET_RATE_CRITICAL_BPS), None),
            Level::Critical
        );
        assert_eq!(worst_level([]), Level::Unknown);
        assert_eq!(
            worst_level([Level::Ok, Level::Warn, Level::Unknown]),
            Level::Warn
        );
    }

    #[test]
    fn memory_trend_needs_two_honest_samples() {
        assert_eq!(memory_trend(None, Some(50.0), None), (Trend::Unknown, None));
        assert_eq!(
            memory_trend(Some(50.0), Some(60.0), Some(0)),
            (Trend::Unknown, None)
        );
        assert_eq!(
            memory_trend(Some(50.0), Some(60.0), Some(601)),
            (Trend::Unknown, None)
        );
        assert_eq!(
            memory_trend(Some(f64::NAN), Some(60.0), Some(60)),
            (Trend::Unknown, None)
        );
        let (trend, delta) = memory_trend(Some(50.0), Some(52.0), Some(60));
        assert_eq!(trend, Trend::Rising);
        assert_eq!(delta, Some(2.0));
        assert_eq!(memory_trend(Some(52.0), Some(50.0), Some(60)).0, Trend::Falling);
        assert_eq!(memory_trend(Some(50.0), Some(50.4), Some(60)).0, Trend::Stable);
        assert_eq!(Trend::Rising.label(), "rising");
    }

    #[test]
    fn trend_escalates_and_mega_overall_covers_rates() {
        assert_eq!(escalate_for_trend(Level::Ok, Trend::Rising), Level::Warn);
        assert_eq!(
            escalate_for_trend(Level::Warn, Trend::Rising),
            Level::Critical
        );
        assert_eq!(
            escalate_for_trend(Level::Critical, Trend::Rising),
            Level::Critical
        );
        assert_eq!(escalate_for_trend(Level::Warn, Trend::Falling), Level::Warn);
        assert_eq!(escalate_for_trend(Level::Ok, Trend::Stable), Level::Ok);
        assert_eq!(
            escalate_for_trend(Level::Ok, Trend::Unknown),
            Level::Unknown
        );
        assert_eq!(
            percent_trend(Some(40.0), Some(55.0), Some(30)),
            (Trend::Rising, Some(15.0))
        );
        let calm = judge(Some(10.0), Some(50.0), Some(0.5), Some(1), 4, 0);
        // A critical disk rate can no longer hide under ok.
        assert_eq!(
            mega_overall(&calm, Level::Critical, Level::Ok, Trend::Stable, Trend::Stable),
            Level::Critical
        );
        assert_eq!(
            mega_overall(&calm, Level::Ok, Level::Ok, Trend::Rising, Trend::Stable),
            Level::Warn
        );
        assert_eq!(
            mega_overall(&calm, Level::Ok, Level::Ok, Trend::Stable, Trend::Stable),
            Level::Ok
        );
    }

    #[test]
    fn overall_is_worst_of_all() {
        let calm = judge(Some(10.0), Some(50.0), Some(0.5), Some(1), 4, 0);
        assert_eq!(calm.overall(), Level::Ok);
        let unknown = judge(None, Some(50.0), Some(0.5), Some(1), 4, 0);
        assert_eq!(unknown.overall(), Level::Unknown);
        let warned = judge(None, Some(90.0), Some(0.5), Some(1), 4, 0);
        assert_eq!(warned.overall(), Level::Warn);
        let critical = judge(Some(99.0), Some(90.0), Some(0.5), Some(1), 4, 0);
        assert_eq!(critical.overall(), Level::Critical);
        assert_eq!(Level::Ok.worst(Level::Unknown), Level::Unknown);
        assert_eq!(Level::Critical.label(), "critical");
    }
}

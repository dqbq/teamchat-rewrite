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

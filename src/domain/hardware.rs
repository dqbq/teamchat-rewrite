//! Hardware level metrics, parsed from /proc/stat text.
//! Pure parsers: the caller reads the files, this module judges.
//! Owner-only data — never expose on a public route.

/// One `cpu` line from /proc/stat, in clock ticks (USER_HZ units).
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub struct CpuTicks {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuTicks {
    pub fn total(&self) -> u64 {
        self.user
            + self.nice
            + self.system
            + self.idle
            + self.iowait
            + self.irq
            + self.softirq
            + self.steal
    }

    pub fn idle_all(&self) -> u64 {
        self.idle + self.iowait
    }

    /// Busy share between two samples, 0.0..=100.0.
    /// `None` when the counter did not advance (or went backwards,
    /// e.g. after a reboot the caller kept a stale sample).
    pub fn busy_percent_since(&self, earlier: &CpuTicks) -> Option<f64> {
        let total = self.total().checked_sub(earlier.total())?;
        if total == 0 {
            return None;
        }
        let idle = self.idle_all().checked_sub(earlier.idle_all())?;
        let busy = total.checked_sub(idle)?;
        Some(100.0 * busy as f64 / total as f64)
    }
}

fn parse_cpu_line(line: &str) -> Option<CpuTicks> {
    let mut fields = line.split_whitespace();
    let _label = fields.next()?;
    let mut next = || fields.next().and_then(|f| f.parse::<u64>().ok());
    Some(CpuTicks {
        user: next()?,
        nice: next()?,
        system: next()?,
        idle: next()?,
        iowait: next().unwrap_or(0),
        irq: next().unwrap_or(0),
        softirq: next().unwrap_or(0),
        steal: next().unwrap_or(0),
    })
}

/// Aggregate `cpu` line (all cores summed) from /proc/stat text.
pub fn parse_cpu_aggregate(text: &str) -> Option<CpuTicks> {
    text.lines()
        .find(|l| l.starts_with("cpu "))
        .and_then(parse_cpu_line)
}

/// Per-core `cpuN` lines from /proc/stat text, in file order.
pub fn parse_cpu_cores(text: &str) -> Vec<CpuTicks> {
    text.lines()
        .filter(|l| {
            l.strip_prefix("cpu")
                .map(|rest| rest.chars().next().is_some_and(|c| c.is_ascii_digit()))
                .unwrap_or(false)
        })
        .filter_map(parse_cpu_line)
        .collect()
}

/// Context switches since boot (`ctxt` line).
pub fn parse_context_switches(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix("ctxt "))
        .and_then(|rest| rest.trim().parse().ok())
}

/// Processes currently runnable (`procs_running` line).
pub fn parse_procs_running(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix("procs_running "))
        .and_then(|rest| rest.trim().parse().ok())
}

/// Widest honest window for a two-sample busy reading. Older
/// than this the average hides spikes the owner asked to see,
/// so the dashboard must say unknown instead of smoothing.
pub const MAX_SAMPLE_AGE_SECS: u64 = 600;

/// Busy percent from a held earlier sample and the current one.
/// `None` on the first sample (nothing held yet), a same-second
/// re-read (window too thin to judge), or a stale sample.
pub fn busy_from_samples(
    earlier: Option<CpuTicks>,
    current: CpuTicks,
    age_secs: Option<u64>,
) -> Option<f64> {
    let earlier = earlier?;
    match age_secs {
        Some(age) if (1..=MAX_SAMPLE_AGE_SECS).contains(&age) => {
            current.busy_percent_since(&earlier)
        }
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum CpuHealth {
    Ok,
    Warn,
    Critical,
}

pub fn cpu_health(busy_percent: f64) -> CpuHealth {
    if busy_percent >= 95.0 {
        CpuHealth::Critical
    } else if busy_percent >= 80.0 {
        CpuHealth::Warn
    } else {
        CpuHealth::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  100 10 50 800 40 5 5 0 0 0\n\
                        cpu0 60 5 30 400 20 3 2 0 0 0\n\
                        cpu1 40 5 20 400 20 2 3 0 0 0\n\
                        intr 12345\nctxt 987654\nprocs_running 3\n";

    #[test]
    fn aggregate_and_cores_parse() {
        let agg = parse_cpu_aggregate(STAT).unwrap();
        assert_eq!(agg.user, 100);
        assert_eq!(agg.idle_all(), 840);
        assert_eq!(agg.total(), 1010);
        let cores = parse_cpu_cores(STAT);
        assert_eq!(cores.len(), 2);
        assert_eq!(cores[0].user + cores[1].user, agg.user);
    }

    #[test]
    fn busy_percent_between_samples() {
        let earlier = parse_cpu_aggregate(STAT).unwrap();
        let later = CpuTicks { user: 200, idle: 900, ..earlier };
        let busy = later.busy_percent_since(&earlier).unwrap();
        assert!((busy - 50.0).abs() < 0.01);
        assert_eq!(cpu_health(busy), CpuHealth::Ok);
    }

    #[test]
    fn stale_or_backwards_sample_is_none() {
        let agg = parse_cpu_aggregate(STAT).unwrap();
        assert_eq!(agg.busy_percent_since(&agg), None);
        let zero = CpuTicks::default();
        assert_eq!(zero.busy_percent_since(&agg), None);
    }

    #[test]
    fn scheduler_counters_parse() {
        assert_eq!(parse_context_switches(STAT), Some(987654));
        assert_eq!(parse_procs_running(STAT), Some(3));
        assert_eq!(parse_context_switches(""), None);
    }

    #[test]
    fn two_sample_window_rules() {
        let earlier = parse_cpu_aggregate(STAT).unwrap();
        let later = CpuTicks { user: 200, idle: 900, ..earlier };
        // First sample: nothing held, honestly unknown.
        assert_eq!(busy_from_samples(None, later, Some(30)), None);
        // Same-second re-read: window too thin.
        assert_eq!(busy_from_samples(Some(earlier), later, Some(0)), None);
        // Stale sample: average would hide spikes.
        assert_eq!(
            busy_from_samples(Some(earlier), later, Some(MAX_SAMPLE_AGE_SECS + 1)),
            None
        );
        assert_eq!(busy_from_samples(Some(earlier), later, None), None);
        // Honest window judges.
        let busy = busy_from_samples(Some(earlier), later, Some(30)).unwrap();
        assert!((busy - 50.0).abs() < 0.01);
    }

    #[test]
    fn health_thresholds() {
        assert_eq!(cpu_health(79.9), CpuHealth::Ok);
        assert_eq!(cpu_health(80.0), CpuHealth::Warn);
        assert_eq!(cpu_health(95.0), CpuHealth::Critical);
    }
}

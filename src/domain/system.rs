//! System + hardware level metrics, parsed from /proc text.
//! Pure parsers: the caller reads the files, this module judges.
//! Owner-only data — never expose on a public route.

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Memory {
    pub total_kb: u64,
    pub available_kb: u64,
}

impl Memory {
    pub fn used_percent(&self) -> f64 {
        if self.total_kb == 0 {
            return 0.0;
        }
        100.0 * (1.0 - self.available_kb as f64 / self.total_kb as f64)
    }
}

pub fn parse_meminfo(text: &str) -> Option<Memory> {
    let mut total = None;
    let mut available = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest.split_whitespace().next()?.parse().ok();
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = rest.split_whitespace().next()?.parse().ok();
        }
    }
    Some(Memory { total_kb: total?, available_kb: available? })
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Load {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}

pub fn parse_loadavg(text: &str) -> Option<Load> {
    let mut it = text.split_whitespace();
    Some(Load {
        one: it.next()?.parse().ok()?,
        five: it.next()?.parse().ok()?,
        fifteen: it.next()?.parse().ok()?,
    })
}

pub fn parse_uptime_secs(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok()
}

/// CPU count from /proc/cpuinfo text.
pub fn parse_cpu_count(text: &str) -> usize {
    text.lines().filter(|l| l.starts_with("processor")).count()
}

/// First model name from /proc/cpuinfo text.
pub fn parse_cpu_model(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("model name"))
        .and_then(|rest| rest.split(':').nth(1))
        .map(|s| s.trim().to_string())
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Health {
    Ok,
    Warn,
    Critical,
}

pub fn memory_health(m: &Memory) -> Health {
    let used = m.used_percent();
    if used >= 95.0 {
        Health::Critical
    } else if used >= 85.0 {
        Health::Warn
    } else {
        Health::Ok
    }
}

pub fn load_health(load: &Load, cpus: usize) -> Health {
    if cpus == 0 {
        return Health::Warn;
    }
    let per_cpu = load.one / cpus as f64;
    if per_cpu >= 2.0 {
        Health::Critical
    } else if per_cpu >= 1.0 {
        Health::Warn
    } else {
        Health::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_parses_and_judges() {
        let m = parse_meminfo("MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\n").unwrap();
        assert_eq!(m.total_kb, 16384000);
        assert!((m.used_percent() - 50.0).abs() < 0.01);
        assert_eq!(memory_health(&m), Health::Ok);
    }

    #[test]
    fn meminfo_critical() {
        let m = Memory { total_kb: 100, available_kb: 2 };
        assert_eq!(memory_health(&m), Health::Critical);
    }

    #[test]
    fn loadavg_parses() {
        let l = parse_loadavg("1.50 1.00 0.50 2/345 6789").unwrap();
        assert_eq!(l.one, 1.5);
        assert_eq!(load_health(&l, 4), Health::Ok);
        assert_eq!(load_health(&l, 1), Health::Warn);
    }

    #[test]
    fn cpuinfo_parses() {
        let text = "processor\t: 0\nmodel name\t: AMD Ryzen 5 PRO 5650G\nprocessor\t: 1\nmodel name\t: AMD Ryzen 5 PRO 5650G\n";
        assert_eq!(parse_cpu_count(text), 2);
        assert_eq!(parse_cpu_model(text).unwrap(), "AMD Ryzen 5 PRO 5650G");
    }

    #[test]
    fn uptime_parses() {
        assert_eq!(parse_uptime_secs("12345.67 98765.43"), Some(12345.67));
        assert_eq!(parse_uptime_secs(""), None);
    }
}

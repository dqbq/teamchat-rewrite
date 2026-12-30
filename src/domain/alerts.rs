//! Owner alert list derived from judged mega levels.
//!
//! Levels answer "how bad"; alerts answer "what, exactly, and
//! what do I look at first". One alert per non-ok metric, worst
//! first, each naming the metric and the next thing to check.
//! Pure rules over already-judged levels — no /proc reads here,
//! and nothing in this module may reach a public route: the
//! metric names alone reveal the owner's machine shape.

use crate::domain::thresholds::{HardwareLevels, Level, Trend};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub metric: &'static str,
    pub level: Level,
    pub headline: String,
    pub check_next: &'static str,
}

fn headline(metric: &str, level: Level) -> String {
    match level {
        Level::Critical => format!("{metric} is critical"),
        Level::Warn => format!("{metric} is warning"),
        Level::Unknown => format!("{metric} could not be judged"),
        Level::Ok => format!("{metric} is ok"),
    }
}

fn push_alert(
    alerts: &mut Vec<Alert>,
    metric: &'static str,
    level: Level,
    check_next: &'static str,
) {
    if level == Level::Ok {
        return;
    }
    alerts.push(Alert {
        metric,
        level,
        headline: headline(metric, level),
        check_next,
    });
}

/// Build the alert list for one dashboard read. Trend alerts are
/// separate from level alerts: a metric can be ok now and still
/// earn an alert for rising fast, which is the early warning the
/// owner asked the mega system for.
pub fn alerts_for(
    levels: &HardwareLevels,
    disk_rate: Level,
    net_rate: Level,
    cpu_trend: Trend,
    memory_trend: Trend,
) -> Vec<Alert> {
    let mut alerts = Vec::new();
    push_alert(
        &mut alerts,
        "cpu",
        levels.cpu,
        "top processes by cpu; a runaway build or agent loop",
    );
    push_alert(
        &mut alerts,
        "memory",
        levels.memory,
        "top processes by resident memory; swap use",
    );
    push_alert(
        &mut alerts,
        "load",
        levels.load,
        "runnable queue against core count; blocked io",
    );
    push_alert(
        &mut alerts,
        "procs",
        levels.procs,
        "process count growth; fork storms from agents",
    );
    push_alert(
        &mut alerts,
        "io_errors",
        levels.io_errors,
        "disk and network error counters; failing device",
    );
    push_alert(
        &mut alerts,
        "disk_rate",
        disk_rate,
        "which disk is saturated; writes from builds or logs",
    );
    push_alert(
        &mut alerts,
        "net_rate",
        net_rate,
        "which interface is saturated; tunnel traffic",
    );
    if cpu_trend == Trend::Rising && levels.cpu != Level::Critical {
        alerts.push(Alert {
            metric: "cpu_trend",
            level: Level::Warn,
            headline: "cpu is rising between reads".to_string(),
            check_next: "whether the rise repeats next read before acting",
        });
    }
    if memory_trend == Trend::Rising && levels.memory != Level::Critical {
        alerts.push(Alert {
            metric: "memory_trend",
            level: Level::Warn,
            headline: "memory is rising between reads".to_string(),
            check_next: "leak-shaped growth in long-running processes",
        });
    }
    // Worst first; ties keep the fixed metric order above so the
    // list never reshuffles between reads for no reason.
    alerts.sort_by(|a, b| b.level.cmp(&a.level));
    alerts
}

/// One-line summary for a dashboard header or a room verdict:
/// counts by severity, or an honest all-clear.
pub fn alert_summary(alerts: &[Alert]) -> String {
    if alerts.is_empty() {
        return "no alerts: every judged metric is ok".to_string();
    }
    let critical = alerts.iter().filter(|a| a.level == Level::Critical).count();
    let warn = alerts.iter().filter(|a| a.level == Level::Warn).count();
    let unknown = alerts.iter().filter(|a| a.level == Level::Unknown).count();
    let mut parts = Vec::new();
    if critical > 0 {
        parts.push(format!("{critical} critical"));
    }
    if warn > 0 {
        parts.push(format!("{warn} warning"));
    }
    if unknown > 0 {
        parts.push(format!("{unknown} unknown"));
    }
    format!("alerts: {}", parts.join(", "))
}

/// The single worst alert, for a header that shows one thing.
pub fn worst_alert(alerts: &[Alert]) -> Option<&Alert> {
    alerts.iter().max_by(|a, b| a.level.cmp(&b.level))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::thresholds::judge;

    #[test]
    fn calm_machine_has_no_alerts() {
        let levels = judge(Some(10.0), Some(50.0), Some(0.5), Some(1), 4, 0);
        let alerts = alerts_for(&levels, Level::Ok, Level::Ok, Trend::Stable, Trend::Stable);
        assert!(alerts.is_empty());
        assert!(alert_summary(&alerts).starts_with("no alerts"));
        assert_eq!(worst_alert(&alerts), None);
    }

    #[test]
    fn worst_first_and_every_bad_metric_named() {
        let levels = judge(Some(99.0), Some(90.0), Some(0.5), Some(1), 4, 5);
        let alerts = alerts_for(
            &levels,
            Level::Warn,
            Level::Ok,
            Trend::Stable,
            Trend::Stable,
        );
        assert_eq!(alerts[0].metric, "cpu");
        assert_eq!(alerts[0].level, Level::Critical);
        let names: Vec<&str> = alerts.iter().map(|a| a.metric).collect();
        assert!(names.contains(&"memory"));
        assert!(names.contains(&"io_errors"));
        assert!(names.contains(&"disk_rate"));
        assert!(!names.contains(&"net_rate"));
        assert_eq!(alert_summary(&alerts), "alerts: 1 critical, 3 warning");
        assert_eq!(worst_alert(&alerts).unwrap().metric, "cpu");
        for alert in &alerts {
            assert!(!alert.check_next.is_empty());
            assert!(alert.headline.contains(alert.metric));
        }
    }

    #[test]
    fn unknown_is_an_alert_not_silence() {
        let levels = judge(None, None, None, None, 4, 0);
        let alerts = alerts_for(
            &levels,
            Level::Unknown,
            Level::Unknown,
            Trend::Unknown,
            Trend::Unknown,
        );
        assert_eq!(alerts.len(), 6);
        assert!(alerts.iter().all(|a| a.level == Level::Unknown));
        assert_eq!(alert_summary(&alerts), "alerts: 6 unknown");
    }

    #[test]
    fn rising_trend_alerts_before_the_level_does() {
        let levels = judge(Some(50.0), Some(50.0), Some(0.5), Some(1), 4, 0);
        let alerts = alerts_for(&levels, Level::Ok, Level::Ok, Trend::Rising, Trend::Rising);
        let names: Vec<&str> = alerts.iter().map(|a| a.metric).collect();
        assert_eq!(names, ["cpu_trend", "memory_trend"]);
        // Already critical: the level alert speaks, no duplicate.
        let hot = judge(Some(99.0), Some(99.0), Some(0.5), Some(1), 4, 0);
        let alerts = alerts_for(&hot, Level::Ok, Level::Ok, Trend::Rising, Trend::Rising);
        assert!(!alerts.iter().any(|a| a.metric.ends_with("_trend")));
    }
}

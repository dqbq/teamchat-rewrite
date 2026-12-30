//! Mega system dashboard API: hardware + system layers in one
//! owner-only response. Hardware/system data is the owner's alone,
//! so this endpoint requires owner proof (token or active session)
//! before any /proc file is read — same gate as legacy import.
//! Software layer tallies rooms/agents/tasks from the seeded
//! roster, with exact-SHA CI state from the deploy stamp.

use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::alerts;
use crate::domain::ci;
use crate::domain::digest;
use crate::domain::history;
use crate::domain::hardware;
use crate::domain::io;
use crate::domain::owner::token_proves_owner;
use crate::domain::pin::{self, PinnedRow};
use crate::domain::session_token;
use crate::models::{Message, Room};
use crate::domain::software;
use crate::domain::system;
use crate::domain::thresholds;

/// Last aggregate CPU sample, held between owner dashboard
/// reads so busy percent is a real two-sample delta. Owner-only
/// endpoint, so the held ticks never leave this gate.
static LAST_CPU_SAMPLE: Mutex<Option<(hardware::CpuTicks, Instant)>> = Mutex::new(None);

/// Last disk/network counter samples, same two-sample rule as
/// CPU: rates exist only between two real owner reads.
static LAST_IO_SAMPLE: Mutex<Option<(Vec<io::DiskStats>, Vec<io::NetStats>, Instant)>> =
    Mutex::new(None);

/// Last memory-used percent, held between owner reads so the
/// trend is a real two-sample delta, never a guess.
static LAST_MEMORY_SAMPLE: Mutex<Option<(f64, Instant)>> = Mutex::new(None);

/// Last CPU-busy percent, same two-sample trend rule.
static LAST_CPU_BUSY_SAMPLE: Mutex<Option<(f64, Instant)>> = Mutex::new(None);

/// Held mega samples for history stats/sparkline. Owner-only
/// endpoint, same gate as every metric here.
static HISTORY: Mutex<history::SampleHistory> = Mutex::new(history::SampleHistory::new(
    history::HISTORY_CAPACITY,
));

fn cpu_trend_two_sample(
    current_busy_percent: Option<f64>,
) -> (thresholds::Trend, Option<f64>, Option<u64>) {
    let Ok(mut held) = LAST_CPU_BUSY_SAMPLE.lock() else {
        return (thresholds::Trend::Unknown, None, None);
    };
    let (earlier, age) = match *held {
        Some((percent, at)) => (Some(percent), Some(at.elapsed().as_secs())),
        None => (None, None),
    };
    if let Some(percent) = current_busy_percent {
        *held = Some((percent, Instant::now()));
    }
    let (trend, delta) = thresholds::percent_trend(earlier, current_busy_percent, age);
    (trend, delta, age)
}

fn memory_trend_two_sample(
    current_used_percent: Option<f64>,
) -> (thresholds::Trend, Option<f64>, Option<u64>) {
    let Ok(mut held) = LAST_MEMORY_SAMPLE.lock() else {
        return (thresholds::Trend::Unknown, None, None);
    };
    let (earlier, age) = match *held {
        Some((percent, at)) => (Some(percent), Some(at.elapsed().as_secs())),
        None => (None, None),
    };
    if let Some(percent) = current_used_percent {
        *held = Some((percent, Instant::now()));
    }
    let (trend, delta) = thresholds::memory_trend(earlier, current_used_percent, age);
    (trend, delta, age)
}

fn io_rates_two_sample(
    disks_now: &[io::DiskStats],
    nets_now: &[io::NetStats],
) -> (Vec<io::DiskRates>, Vec<io::NetRates>, Option<u64>) {
    let Ok(mut held) = LAST_IO_SAMPLE.lock() else {
        return (
            io::disk_rates(None, disks_now, None),
            io::net_rates(None, nets_now, None),
            None,
        );
    };
    let (earlier_disks, earlier_nets, age) = match &*held {
        Some((d, n, at)) => (Some(d.clone()), Some(n.clone()), Some(at.elapsed().as_secs())),
        None => (None, None, None),
    };
    *held = Some((disks_now.to_vec(), nets_now.to_vec(), Instant::now()));
    (
        io::disk_rates(earlier_disks.as_deref(), disks_now, age),
        io::net_rates(earlier_nets.as_deref(), nets_now, age),
        age,
    )
}

fn cpu_busy_two_sample(current: Option<hardware::CpuTicks>) -> (Option<f64>, Option<u64>) {
    let Some(current) = current else {
        return (None, None);
    };
    let Ok(mut held) = LAST_CPU_SAMPLE.lock() else {
        return (None, None);
    };
    let (earlier, age) = match *held {
        Some((ticks, at)) => (Some(ticks), Some(at.elapsed().as_secs())),
        None => (None, None),
    };
    *held = Some((current, Instant::now()));
    (hardware::busy_from_samples(earlier, current, age), age)
}

fn read_proc(name: &str) -> String {
    std::fs::read_to_string(format!("/proc/{name}")).unwrap_or_default()
}

fn health_name(health: system::Health) -> &'static str {
    match health {
        system::Health::Ok => "ok",
        system::Health::Warn => "warn",
        system::Health::Critical => "critical",
    }
}

pub async fn index(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let configured = std::env::var("TEAMCHAT_OWNER_TOKEN").ok();
    let presented_token = request
        .header("x-owner-token")
        .map(str::to_owned)
        .or_else(|| request.bearer_token().map(str::to_owned));
    let presented_session = request.header("x-owner-session").map(str::to_owned);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let owner = token_proves_owner(configured.as_deref(), presented_token.as_deref())
        || session_token::verify(configured.as_deref(), presented_session.as_deref(), now)
            .is_some();
    if !owner {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }

    let stat = read_proc("stat");
    let aggregate = hardware::parse_cpu_aggregate(&stat);
    let cores = hardware::parse_cpu_cores(&stat);
    let memory = system::parse_meminfo(&read_proc("meminfo"));
    let load = system::parse_loadavg(&read_proc("loadavg"));
    let cpuinfo = read_proc("cpuinfo");
    let cpus = system::parse_cpu_count(&cpuinfo);
    let disks_parsed = io::parse_diskstats(&read_proc("diskstats"));
    let nets_parsed = io::parse_net_dev(&read_proc("net/dev"));
    let (disk_rates, net_rates, io_sample_age_secs) =
        io_rates_two_sample(&disks_parsed, &nets_parsed);
    let disks: Vec<Value> = disks_parsed
        .iter()
        .map(|d| {
            json!({
                "name": d.name,
                "reads_completed": d.reads_completed,
                "bytes_read": d.bytes_read(),
                "writes_completed": d.writes_completed,
                "bytes_written": d.bytes_written(),
                "ios_in_progress": d.ios_in_progress,
            })
        })
        .collect();
    let networks: Vec<Value> = nets_parsed
        .iter()
        .map(|n| {
            json!({
                "name": n.name,
                "rx_bytes": n.rx_bytes,
                "rx_packets": n.rx_packets,
                "rx_errors": n.rx_errors,
                "tx_bytes": n.tx_bytes,
                "tx_packets": n.tx_packets,
                "tx_errors": n.tx_errors,
            })
        })
        .collect();

    let io_errors: u64 = io::parse_net_dev(&read_proc("net/dev"))
        .iter()
        .map(|n| n.rx_errors.saturating_add(n.tx_errors))
        .sum();
    // Two-sample busy: first owner read holds the sample and
    // honestly reports unknown; later reads judge the delta.
    let (cpu_busy_percent, cpu_sample_age_secs) = cpu_busy_two_sample(aggregate);
    let levels = thresholds::judge(
        cpu_busy_percent,
        memory.map(|m| m.used_percent()),
        load.map(|l| l.one),
        hardware::parse_procs_running(&stat),
        cpus,
        io_errors,
    );
    let (memory_trend, memory_trend_delta_pp, memory_sample_age_secs) =
        memory_trend_two_sample(memory.map(|m| m.used_percent()));
    let (cpu_trend, cpu_trend_delta_pp, cpu_trend_sample_age_secs) =
        cpu_trend_two_sample(cpu_busy_percent);
    let disk_rate_level = thresholds::worst_level(
        disk_rates
            .iter()
            .map(|r| thresholds::disk_rate_level(r.read_bytes_per_sec, r.written_bytes_per_sec)),
    );
    let net_rate_level = thresholds::worst_level(
        net_rates
            .iter()
            .map(|r| thresholds::net_rate_level(r.rx_bytes_per_sec, r.tx_bytes_per_sec)),
    );
    let overall = thresholds::mega_overall(
        &levels,
        disk_rate_level,
        net_rate_level,
        cpu_trend,
        memory_trend,
    );
    let alert_list = alerts::alerts_for(
        &levels,
        disk_rate_level,
        net_rate_level,
        cpu_trend,
        memory_trend,
    );
    let (history_json, spark_cpu, spark_memory) = match HISTORY.lock() {
        Ok(mut held) => {
            held.push(history::MegaSample::new(
                now,
                cpu_busy_percent,
                memory.map(|m| m.used_percent()),
                load.map(|l| l.one),
                overall,
            ));
            let cpu_stats = held.cpu_stats();
            let memory_stats = held.memory_stats();
            (
                json!({
                    "samples": held.len(),
                    "span_secs": held.span_secs(),
                    "worst_overall": held.worst_overall().label(),
                    "warn_or_worse_samples": held.count_at_least(thresholds::Level::Warn),
                    "cpu_average_percent": cpu_stats.map(|s| s.average),
                    "cpu_max_percent": cpu_stats.map(|s| s.max),
                    "memory_average_percent": memory_stats.map(|s| s.average),
                    "memory_max_percent": memory_stats.map(|s| s.max),
                }),
                held.cpu_sparkline(),
                held.memory_sparkline(),
            )
        }
        Err(_) => (json!({ "samples": 0 }), String::new(), String::new()),
    };
    let gate = software::stamped_gate_progress();
    let sw = software::summary();
    let ci_state = ci::from_env();
    let sw_health = match software::health(&sw) {
        software::SoftwareHealth::Ok => "ok",
        software::SoftwareHealth::Warn => "warn",
        software::SoftwareHealth::Critical => "critical",
    };
    let room_rows: Vec<Value> = software::room_rows()
        .iter()
        .map(|(name, agents, tasks)| {
            json!({ "room": name, "agents": agents, "tasks": tasks })
        })
        .collect();
    // Pinned totals from the live store, same rows the
    // owner-only /owner/pinned listing judges; counts only,
    // no bodies on the mega payload.
    let pinned_messages = Message::query()
        .order_by(Message::id)
        .limit(10_000)
        .get()
        .await?;
    let mega_rooms = Room::query().get().await?;
    let mega_room_names: std::collections::HashMap<u64, String> =
        mega_rooms.into_iter().map(|r| (r.id, r.name)).collect();
    let pinned_rows: Vec<PinnedRow> = pinned_messages
        .iter()
        .filter(|m| m.pinned)
        .map(|m| PinnedRow {
            id: m.id as i64,
            room: mega_room_names
                .get(&m.room_id)
                .cloned()
                .unwrap_or_else(|| format!("room-{}", m.room_id)),
            agent_name: String::new(),
            body: String::new(),
            posted_at_secs: 0,
        })
        .collect();
    let pin_counts = pin::counts(&pinned_rows);

    Ok((
        StatusCode::OK,
        Json(json!({
            "hardware": {
                "cpu_model": system::parse_cpu_model(&cpuinfo),
                "cpu_cores": cores.len(),
                "cpu_ticks_total": aggregate.map(|a| a.total()),
                "cpu_ticks_idle": aggregate.map(|a| a.idle_all()),
                "cpu_busy_percent": cpu_busy_percent,
                "cpu_sample_age_secs": cpu_sample_age_secs,
                "context_switches": hardware::parse_context_switches(&stat),
                "procs_running": hardware::parse_procs_running(&stat),
                "memory_total_kb": memory.map(|m| m.total_kb),
                "memory_available_kb": memory.map(|m| m.available_kb),
                "memory_used_percent": memory.map(|m| m.used_percent()),
                "disks": disks,
                "networks": networks,
                "io_sample_age_secs": io_sample_age_secs,
                "disk_rates": disk_rates.iter().map(|r| json!({
                    "name": r.name,
                    "read_bytes_per_sec": r.read_bytes_per_sec,
                    "written_bytes_per_sec": r.written_bytes_per_sec,
                    "level": thresholds::disk_rate_level(
                        r.read_bytes_per_sec,
                        r.written_bytes_per_sec,
                    ).label(),
                })).collect::<Vec<_>>(),
                "net_rates": net_rates.iter().map(|r| json!({
                    "name": r.name,
                    "rx_bytes_per_sec": r.rx_bytes_per_sec,
                    "tx_bytes_per_sec": r.tx_bytes_per_sec,
                    "level": thresholds::net_rate_level(
                        r.rx_bytes_per_sec,
                        r.tx_bytes_per_sec,
                    ).label(),
                })).collect::<Vec<_>>(),
                "memory_trend": memory_trend.label(),
                "memory_trend_delta_pp": memory_trend_delta_pp,
                "memory_sample_age_secs": memory_sample_age_secs,
                "cpu_trend": cpu_trend.label(),
                "cpu_trend_delta_pp": cpu_trend_delta_pp,
                "cpu_trend_sample_age_secs": cpu_trend_sample_age_secs,
                "thresholds": {
                    "cpu": levels.cpu.label(),
                    "memory": levels.memory.label(),
                    "load": levels.load.label(),
                    "procs": levels.procs.label(),
                    "io_errors": levels.io_errors.label(),
                    "io_error_total": io_errors,
                    "disk_rate": disk_rate_level.label(),
                    "net_rate": net_rate_level.label(),
                    "overall": overall.label(),
                },
            },
            "alerts": {
                "summary": alerts::alert_summary(&alert_list),
                "items": alert_list.iter().map(|a| json!({
                    "metric": a.metric,
                    "level": a.level.label(),
                    "headline": a.headline,
                    "check_next": a.check_next,
                })).collect::<Vec<_>>(),
            },
            "history": history_json,
            "sparkline": { "cpu": spark_cpu, "memory": spark_memory },
            "digest": digest::team_paragraph(),
            "system": {
                "load_one": load.map(|l| l.one),
                "load_five": load.map(|l| l.five),
                "load_fifteen": load.map(|l| l.fifteen),
                "uptime_secs": system::parse_uptime_secs(&read_proc("uptime")),
                "memory_health": memory.map(|m| health_name(system::memory_health(&m))),
                "load_health": load.map(|l| health_name(system::load_health(&l, cpus))),
            },
            "software": {
                "rooms": sw.rooms,
                "agents": sw.agents,
                "tasks_total": sw.tasks_total,
                "tasks_working": sw.tasks_working,
                "tasks_open": sw.tasks_open,
                "tasks_other": sw.tasks_other,
                "health": sw_health,
                "line_gate": software::LINE_GATE,
                "lines_stamped": gate.map(|g| g.lines),
                "lines_remaining": gate.map(|g| g.remaining),
                "line_gate_percent": gate.map(|g| g.percent),
                "version_claim_allowed": gate.map(|g| g.claim_allowed).unwrap_or(false),
                "ci": {
                    "label": ci_state.label(),
                    "green": ci_state.is_green(),
                    "sha": ci_state.sha,
                    "run_id": ci_state.run_id,
                },
                "room_rows": room_rows,
                "pinned_total": pin_counts.total,
                "pinned_summary": pin_counts.summary_line(),
                "pinned_by_room": pin_counts.by_room.iter().map(|(room, count)| {
                    json!({ "room": room, "count": count })
                }).collect::<Vec<_>>(),
            },
        })),
    ))
}

/// Mega dashboard page. The shell renders for anyone, but it carries
/// no metrics: the payload stays behind the owner-only
/// `/api/owner/mega` gate, so hardware/system data never leaks
/// through the page props.
pub async fn page() -> Page {
    let mega = Value::Null;
    inertia::render("Mega/Index", props! { mega => mega })
}

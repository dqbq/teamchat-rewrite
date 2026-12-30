//! Disk and network counters, parsed from /proc/diskstats and
//! /proc/net/dev text. Pure parsers: the caller reads the files,
//! this module judges. Owner-only data — never expose publicly.

/// One whole-disk line from /proc/diskstats.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct DiskStats {
    pub name: String,
    pub reads_completed: u64,
    pub sectors_read: u64,
    pub writes_completed: u64,
    pub sectors_written: u64,
    pub ios_in_progress: u64,
}

impl DiskStats {
    /// Kernel sectors are always 512 bytes in diskstats, whatever
    /// the device's physical sector size.
    pub fn bytes_read(&self) -> u64 {
        self.sectors_read.saturating_mul(512)
    }

    pub fn bytes_written(&self) -> u64 {
        self.sectors_written.saturating_mul(512)
    }
}

/// Whole disks only: partitions (sda1, nvme0n1p1) and virtual
/// devices (loop, ram, dm-) would double-count the same bytes.
fn is_whole_disk(name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = name.strip_prefix("nvme") {
        // nvme0n1 whole, nvme0n1p1 partition.
        return match rest.split_once('n') {
            Some((ctrl, ns)) => digits(ctrl) && digits(ns),
            None => false,
        };
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return digits(rest);
    }
    for prefix in ["sd", "vd", "xvd", "hd"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_lowercase());
        }
    }
    false
}

pub fn parse_diskstats(text: &str) -> Vec<DiskStats> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 14 || !is_whole_disk(f[2]) {
                return None;
            }
            let num = |i: usize| f[i].parse::<u64>().ok();
            Some(DiskStats {
                name: f[2].to_owned(),
                reads_completed: num(3)?,
                sectors_read: num(5)?,
                writes_completed: num(7)?,
                sectors_written: num(9)?,
                ios_in_progress: num(11)?,
            })
        })
        .collect()
}

/// One interface line from /proc/net/dev.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct NetStats {
    pub name: String,
    pub rx_bytes: u64,
    pub rx_packets: u64,
    pub rx_errors: u64,
    pub tx_bytes: u64,
    pub tx_packets: u64,
    pub tx_errors: u64,
}

impl NetStats {
    pub fn total_bytes(&self) -> u64 {
        self.rx_bytes.saturating_add(self.tx_bytes)
    }
}

/// Interfaces except loopback, which is local chatter, not traffic.
pub fn parse_net_dev(text: &str) -> Vec<NetStats> {
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let name = name.trim();
            if name.is_empty() || name == "lo" {
                return None;
            }
            let f: Vec<&str> = rest.split_whitespace().collect();
            if f.len() < 16 {
                return None;
            }
            let num = |i: usize| f[i].parse::<u64>().ok();
            Some(NetStats {
                name: name.to_owned(),
                rx_bytes: num(0)?,
                rx_packets: num(1)?,
                rx_errors: num(2)?,
                tx_bytes: num(8)?,
                tx_packets: num(9)?,
                tx_errors: num(10)?,
            })
        })
        .collect()
}


/// Per-second rates between two counter samples. A rate is
/// honest only with a real earlier sample: first read, a
/// same-second read, a stale sample (>600s), a vanished device,
/// or a counter that went backwards (reset/wrap) all yield
/// None for that device — never a fabricated zero.
#[derive(Debug, PartialEq, Clone)]
pub struct DiskRates {
    pub name: String,
    pub read_bytes_per_sec: Option<f64>,
    pub written_bytes_per_sec: Option<f64>,
}

#[derive(Debug, PartialEq, Clone)]
pub struct NetRates {
    pub name: String,
    pub rx_bytes_per_sec: Option<f64>,
    pub tx_bytes_per_sec: Option<f64>,
}

fn rate(earlier: u64, current: u64, age_secs: u64) -> Option<f64> {
    if age_secs == 0 || age_secs > 600 || current < earlier {
        return None;
    }
    Some((current - earlier) as f64 / age_secs as f64)
}

pub fn disk_rates(
    earlier: Option<&[DiskStats]>,
    current: &[DiskStats],
    age_secs: Option<u64>,
) -> Vec<DiskRates> {
    current
        .iter()
        .map(|d| {
            let prev = earlier
                .and_then(|list| list.iter().find(|p| p.name == d.name));
            let (read, written) = match (prev, age_secs) {
                (Some(p), Some(age)) => (
                    rate(p.bytes_read(), d.bytes_read(), age),
                    rate(p.bytes_written(), d.bytes_written(), age),
                ),
                _ => (None, None),
            };
            DiskRates {
                name: d.name.clone(),
                read_bytes_per_sec: read,
                written_bytes_per_sec: written,
            }
        })
        .collect()
}

pub fn net_rates(
    earlier: Option<&[NetStats]>,
    current: &[NetStats],
    age_secs: Option<u64>,
) -> Vec<NetRates> {
    current
        .iter()
        .map(|n| {
            let prev = earlier
                .and_then(|list| list.iter().find(|p| p.name == n.name));
            let (rx, tx) = match (prev, age_secs) {
                (Some(p), Some(age)) => (
                    rate(p.rx_bytes, n.rx_bytes, age),
                    rate(p.tx_bytes, n.tx_bytes, age),
                ),
                _ => (None, None),
            };
            NetRates {
                name: n.name.clone(),
                rx_bytes_per_sec: rx,
                tx_bytes_per_sec: tx,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISKSTATS: &str = "\
   8       0 sda 100 0 2000 10 50 0 1000 5 0 15 15\n\
   8       1 sda1 90 0 1800 9 40 0 900 4 0 13 13\n\
 259       0 nvme0n1 200 0 4000 20 80 0 1600 8 2 28 28\n\
 259       1 nvme0n1p1 190 0 3800 19 70 0 1500 7 0 26 26\n\
   7       0 loop0 10 0 80 1 0 0 0 0 0 1 1\n\
garbage line\n";

    const NET_DEV: &str = "\
Inter-|   Receive                                                |  Transmit\n\
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
    lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0\n\
  eth0: 500000 4000 3 0 0 0 0 0 250000 2000 1 0 0 0 0 0\n\
badline without colon\n";

    #[test]
    fn whole_disks_only_no_double_count() {
        let disks = parse_diskstats(DISKSTATS);
        let names: Vec<&str> = disks.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["sda", "nvme0n1"]);
        assert_eq!(disks[0].reads_completed, 100);
        assert_eq!(disks[0].bytes_read(), 2000 * 512);
        assert_eq!(disks[1].bytes_written(), 1600 * 512);
        assert_eq!(disks[1].ios_in_progress, 2);
    }

    #[test]
    fn interfaces_except_loopback() {
        let nets = parse_net_dev(NET_DEV);
        assert_eq!(nets.len(), 1);
        assert_eq!(nets[0].name, "eth0");
        assert_eq!(nets[0].rx_bytes, 500_000);
        assert_eq!(nets[0].tx_bytes, 250_000);
        assert_eq!(nets[0].rx_errors, 3);
        assert_eq!(nets[0].total_bytes(), 750_000);
    }

    #[test]
    fn empty_and_malformed_input_is_empty_not_panic() {
        assert!(parse_diskstats("").is_empty());
        assert!(parse_net_dev("").is_empty());
        assert!(parse_diskstats("8 0 sda x x x").is_empty());
        assert!(parse_net_dev("eth0: 1 2 3").is_empty());
    }

    #[test]
    fn rates_need_real_earlier_sample() {
        let now = parse_diskstats(DISKSTATS);
        let first = disk_rates(None, &now, None);
        assert!(first.iter().all(|r| r.read_bytes_per_sec.is_none()));
        let same_second = disk_rates(Some(&now), &now, Some(0));
        assert!(same_second.iter().all(|r| r.read_bytes_per_sec.is_none()));
        let stale = disk_rates(Some(&now), &now, Some(601));
        assert!(stale.iter().all(|r| r.read_bytes_per_sec.is_none()));
    }

    #[test]
    fn rates_are_delta_over_age_and_reset_is_unknown() {
        let earlier = parse_diskstats(DISKSTATS);
        let mut later = earlier.clone();
        later[0].sectors_read += 200; // 200*512 bytes over 10s
        later[0].sectors_written += 100;
        later[1].sectors_read = 0; // counter reset
        let rates = disk_rates(Some(&earlier), &later, Some(10));
        assert_eq!(rates[0].read_bytes_per_sec, Some(200.0 * 512.0 / 10.0));
        assert_eq!(rates[0].written_bytes_per_sec, Some(100.0 * 512.0 / 10.0));
        assert_eq!(rates[1].read_bytes_per_sec, None);
        let nets = parse_net_dev(NET_DEV);
        let mut nets_later = nets.clone();
        nets_later[0].rx_bytes += 50_000;
        nets_later[0].tx_bytes += 25_000;
        let nr = net_rates(Some(&nets), &nets_later, Some(5));
        assert_eq!(nr[0].rx_bytes_per_sec, Some(10_000.0));
        assert_eq!(nr[0].tx_bytes_per_sec, Some(5_000.0));
        assert_eq!(net_rates(None, &nets, None)[0].rx_bytes_per_sec, None);
    }
}

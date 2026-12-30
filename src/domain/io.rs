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
}

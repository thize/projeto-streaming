//! One CSV row per second with what is needed to locate latency. The media path only touches
//! atomics. Sampling, formatting and disk writes happen on a separate thread, so a stalled
//! session still produces rows. `STREAM_SESSION_METRICS=0` turns it off.
use crate::audio::Reception;
use quinn::Connection;
use std::{
    fmt::Write as _,
    fs::{self, File},
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_FILES: usize = 20;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const STEP: Duration = Duration::from_secs(1);

fn take(v: &AtomicU64) -> u64 {
    v.swap(0, Relaxed)
}
fn micros(d: Duration) -> u64 {
    d.as_micros().min(u128::from(u64::MAX)) as u64
}
fn ms(us: u64) -> f64 {
    us as f64 / 1000.
}

/// Stops the sampler and writes the last partial second when dropped.
pub struct Recorder(#[allow(dead_code)] mpsc::Sender<()>);

/// `sample` appends its columns to the row and receives the seconds since the previous one.
fn record(
    role: &str,
    columns: &str,
    mut sample: impl FnMut(&mut String, f64) + Send + 'static,
) -> Option<Recorder> {
    if std::env::var("STREAM_SESSION_METRICS").as_deref() == Ok("0") || cfg!(test) {
        return None;
    }
    let dir = crate::session_log::ensure_log_dir().ok()?;
    let name = format!(
        "metrics-{role}-{}-{}.csv",
        crate::session_log::file_timestamp(),
        std::process::id()
    );
    prune(&dir, MAX_FILES - 1);
    let path = dir.join(name);
    let mut file = File::options().create(true).append(true).open(&path).ok()?;
    writeln!(file, "unix_ms,elapsed_s,{columns}").ok()?;
    crate::session_log::info(role, &format!("metrics_file={}", path.display()));
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("metrics".into())
        .spawn(move || {
            let start = Instant::now();
            let (mut last, mut next, mut written) = (start, start + STEP, 0u64);
            loop {
                let stop = !matches!(
                    rx.recv_timeout(next.saturating_duration_since(Instant::now())),
                    Err(mpsc::RecvTimeoutError::Timeout)
                );
                let now = Instant::now();
                let unix = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                let mut row = format!("{unix},{:.3},", (now - start).as_secs_f64());
                sample(&mut row, (now - last).as_secs_f64().max(0.001));
                row.push('\n');
                written += row.len() as u64;
                if file.write_all(row.as_bytes()).is_err() || stop || written > MAX_FILE_BYTES {
                    break;
                }
                last = now;
                next = (next + STEP).max(now);
            }
        })
        .ok()?;
    Some(Recorder(tx))
}

fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("metrics-") && name.ends_with(".csv")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}

/// Network path as QUIC sees it. Both ends share these columns.
#[derive(Default)]
struct Path1s {
    tx: u64,
    rx: u64,
    lost: u64,
    congestion: u64,
}
const PATH_COLUMNS: &str = "rtt_ms,cwnd_kb,udp_tx_kbps,udp_rx_kbps,quic_lost,congestion_events";
impl Path1s {
    fn sample(&mut self, c: &Connection, row: &mut String, secs: f64) {
        let s = c.stats();
        let kbps = |now: u64, old: u64| now.saturating_sub(old) as f64 * 8. / 1000. / secs;
        let _ = write!(
            row,
            "{:.1},{},{:.0},{:.0},{},{}",
            s.path.rtt.as_secs_f64() * 1000.,
            s.path.cwnd / 1024,
            kbps(s.udp_tx.bytes, self.tx),
            kbps(s.udp_rx.bytes, self.rx),
            s.path.lost_packets.saturating_sub(self.lost),
            s.path.congestion_events.saturating_sub(self.congestion),
        );
        *self = Self {
            tx: s.udp_tx.bytes,
            rx: s.udp_rx.bytes,
            lost: s.path.lost_packets,
            congestion: s.path.congestion_events,
        };
    }
}

/// Last `capture_tick` line printed by the capture process, already formatted as CSV columns.
static CAPTURE: Mutex<Option<String>> = Mutex::new(None);
const CAPTURE_KEYS: [&str; 7] = [
    "encoded",
    "desktop",
    "merged",
    "merged_max",
    "enc_ms",
    "enc_max_ms",
    "write_max_ms",
];
fn capture_columns(line: &str) -> Option<String> {
    let fields = line.trim().strip_prefix("capture_tick ")?;
    let value = |key: &str| {
        fields
            .split(' ')
            .filter_map(|f| f.split_once('='))
            .find(|(k, v)| *k == key && v.parse::<f64>().is_ok())
            .map_or("", |(_, v)| v)
    };
    Some(CAPTURE_KEYS.map(value).join(","))
}
/// Consumes the capture process line. Returns true when it was a measurement and needs no log.
pub fn capture_line(line: &str) -> bool {
    let Some(columns) = capture_columns(line) else {
        return false;
    };
    if let Ok(mut slot) = CAPTURE.lock() {
        *slot = Some(columns);
    }
    true
}

pub struct Host {
    p_frames: AtomicU64,
    p_bytes: AtomicU64,
    p_max: AtomicU64,
    key_frames: AtomicU64,
    key_bytes: AtomicU64,
    key_max: AtomicU64,
    wire_bytes: AtomicU64,
    p_send_us: AtomicU64,
    p_send_max_us: AtomicU64,
    key_send_max_us: AtomicU64,
    buffer_min: AtomicU64,
    pub timeouts: AtomicU64,
    pub dropped: AtomicU64,
    pub idr_seen: AtomicU64,
    pub idr_sent: AtomicU64,
    pub rfi_seen: AtomicU64,
    pub rfi_sent: AtomicU64,
    pub fec: AtomicU64,
    pub target_kbps: AtomicU64,
}
impl Default for Host {
    fn default() -> Self {
        let zero = || AtomicU64::new(0);
        Self {
            p_frames: zero(),
            p_bytes: zero(),
            p_max: zero(),
            key_frames: zero(),
            key_bytes: zero(),
            key_max: zero(),
            wire_bytes: zero(),
            p_send_us: zero(),
            p_send_max_us: zero(),
            key_send_max_us: zero(),
            buffer_min: AtomicU64::new(u64::MAX),
            timeouts: zero(),
            dropped: zero(),
            idr_seen: zero(),
            idr_sent: zero(),
            rfi_seen: zero(),
            rfi_sent: zero(),
            fec: zero(),
            target_kbps: zero(),
        }
    }
}
const HOST_COLUMNS: &str = "p_frames,p_avg_kb,p_max_kb,key_frames,key_max_kb,useful_kbps,wire_kbps,p_send_avg_ms,p_send_max_ms,key_send_max_ms,buffer_min_kb,send_timeouts,dropped_frames,idr_seen,idr_sent,rfi_seen,rfi_sent,fec_pct,target_kbps";
impl Host {
    /// `useful` is the encoded frame, `wire` adds headers and parity, `took` covers its send loop.
    pub fn frame(&self, key: bool, useful: usize, wire: usize, took: Duration) {
        let (useful, took) = (useful as u64, micros(took));
        self.wire_bytes.fetch_add(wire as u64, Relaxed);
        if key {
            self.key_frames.fetch_add(1, Relaxed);
            self.key_bytes.fetch_add(useful, Relaxed);
            self.key_max.fetch_max(useful, Relaxed);
            self.key_send_max_us.fetch_max(took, Relaxed);
        } else {
            self.p_frames.fetch_add(1, Relaxed);
            self.p_bytes.fetch_add(useful, Relaxed);
            self.p_max.fetch_max(useful, Relaxed);
            self.p_send_us.fetch_add(took, Relaxed);
            self.p_send_max_us.fetch_max(took, Relaxed);
        }
    }
    /// Free space of the QUIC datagram queue. The row keeps the worst value of the second.
    pub fn buffer(&self, free: usize) {
        self.buffer_min.fetch_min(free as u64, Relaxed);
    }
    fn row(&self, row: &mut String, secs: f64) {
        let (p, key) = (take(&self.p_frames), take(&self.key_frames));
        let p_bytes = take(&self.p_bytes);
        let useful = p_bytes + take(&self.key_bytes);
        let kbps = |bytes: u64| bytes as f64 * 8. / 1000. / secs;
        let kb = |bytes: u64| bytes as f64 / 1024.;
        let _ = write!(
            row,
            "{p},{:.1},{:.1},{key},{:.1},{:.0},{:.0},{:.2},{:.2},{:.2},",
            kb(p_bytes / p.max(1)),
            kb(take(&self.p_max)),
            kb(take(&self.key_max)),
            kbps(useful),
            kbps(take(&self.wire_bytes)),
            ms(take(&self.p_send_us) / p.max(1)),
            ms(take(&self.p_send_max_us)),
            ms(take(&self.key_send_max_us)),
        );
        // An idle second has no sample of the queue.
        match self.buffer_min.swap(u64::MAX, Relaxed) {
            u64::MAX => {}
            free => {
                let _ = write!(row, "{}", free / 1024);
            }
        }
        let _ = write!(
            row,
            ",{},{},{},{},{},{},{},{}",
            take(&self.timeouts),
            take(&self.dropped),
            take(&self.idr_seen),
            take(&self.idr_sent),
            take(&self.rfi_seen),
            take(&self.rfi_sent),
            self.fec.load(Relaxed),
            self.target_kbps.load(Relaxed),
        );
    }
    pub fn start(self: &Arc<Self>, c: Connection) -> Option<Recorder> {
        let (this, mut path) = (self.clone(), Path1s::default());
        if let Ok(mut slot) = CAPTURE.lock() {
            *slot = None;
        }
        let capture = CAPTURE_KEYS.map(|k| format!("capture_{k}")).join(",");
        record(
            "host",
            &format!("{PATH_COLUMNS},{HOST_COLUMNS},{capture}"),
            move |row, secs| {
                path.sample(&c, row, secs);
                row.push(',');
                this.row(row, secs);
                row.push(',');
                let last = CAPTURE.lock().ok().and_then(|mut slot| slot.take());
                match last {
                    Some(columns) => row.push_str(&columns),
                    None => row.push_str(&",".repeat(CAPTURE_KEYS.len() - 1)),
                }
            },
        )
    }
}

#[derive(Default)]
pub struct Client {
    delivered: AtomicU64,
    lost: AtomicU64,
    recovered: AtomicU64,
    late: AtomicU64,
    bytes: AtomicU64,
    /// Frames waiting for the player process. The row keeps the worst value of the second.
    queue_max: AtomicU64,
    pub queue_full: AtomicU64,
    pub idr_sent: AtomicU64,
    pub rfi_sent: AtomicU64,
}
const CLIENT_COLUMNS: &str = "delivered,lost,recovered,late,video_kbps,queue_max,queue_full,idr_sent,rfi_sent,sound_packets,sound_lost,sound_late";
impl Client {
    pub fn totals(&self, s: &engine::packet::Stats) {
        self.delivered.store(u64::from(s.delivered), Relaxed);
        self.lost.store(u64::from(s.lost), Relaxed);
        self.recovered.store(u64::from(s.recovered), Relaxed);
        self.late.store(u64::from(s.late), Relaxed);
        self.bytes.store(s.bytes, Relaxed);
    }
    pub fn queued(&self, depth: usize) {
        self.queue_max.fetch_max(depth as u64, Relaxed);
    }
    fn row(&self, sound: &Reception, last: &mut [u64; 8], row: &mut String, secs: f64) {
        let now = [
            self.delivered.load(Relaxed),
            self.lost.load(Relaxed),
            self.recovered.load(Relaxed),
            self.late.load(Relaxed),
            self.bytes.load(Relaxed),
            sound.received.load(Relaxed),
            sound.lost.load(Relaxed),
            sound.late.load(Relaxed),
        ];
        let d: [u64; 8] = std::array::from_fn(|i| now[i].saturating_sub(last[i]));
        *last = now;
        let _ = write!(
            row,
            "{},{},{},{},{:.0},{},{},{},{},{},{},{}",
            d[0],
            d[1],
            d[2],
            d[3],
            d[4] as f64 * 8. / 1000. / secs,
            take(&self.queue_max),
            take(&self.queue_full),
            take(&self.idr_sent),
            take(&self.rfi_sent),
            d[5],
            d[6],
            d[7],
        );
    }
    pub fn start(self: &Arc<Self>, c: Connection, sound: Arc<Reception>) -> Option<Recorder> {
        let (this, mut path, mut last) = (self.clone(), Path1s::default(), [0; 8]);
        record(
            "client",
            &format!("{PATH_COLUMNS},{CLIENT_COLUMNS}"),
            move |row, secs| {
                path.sample(&c, row, secs);
                row.push(',');
                this.row(&sound, &mut last, row, secs);
            },
        )
    }
}

#[test]
fn host_row_matches_header_and_resets_each_second() {
    let m = Host::default();
    m.frame(false, 10 * 1024, 11 * 1024, Duration::from_millis(4));
    m.frame(false, 30 * 1024, 33 * 1024, Duration::from_millis(8));
    m.frame(true, 200 * 1024, 220 * 1024, Duration::from_millis(40));
    m.buffer(900 * 1024);
    m.buffer(300 * 1024);
    m.idr_seen.fetch_add(3, Relaxed);
    m.fec.store(10, Relaxed);
    let mut row = String::new();
    m.row(&mut row, 1.);
    let header: Vec<_> = HOST_COLUMNS.split(',').collect();
    let cells: Vec<_> = row.split(',').collect();
    assert_eq!(cells.len(), header.len(), "{row}");
    let get = |k: &str| cells[header.iter().position(|h| *h == k).unwrap()];
    assert_eq!(get("p_frames"), "2");
    assert_eq!(get("p_avg_kb"), "20.0");
    assert_eq!(get("p_max_kb"), "30.0");
    assert_eq!(get("key_max_kb"), "200.0");
    assert_eq!(get("p_send_avg_ms"), "6.00");
    assert_eq!(get("key_send_max_ms"), "40.00");
    assert_eq!(get("buffer_min_kb"), "300");
    assert_eq!(get("idr_seen"), "3");
    row.clear();
    m.row(&mut row, 1.);
    let cells: Vec<_> = row.split(',').collect();
    assert_eq!(cells.len(), header.len(), "{row}");
    assert_eq!((cells[0], cells[10], cells[17]), ("0", "", "10"));
}

#[test]
fn client_row_reports_deltas() {
    let m = Client::default();
    let sound = Reception::default();
    let (mut last, mut row) = ([0; 8], String::new());
    let mut stats = engine::packet::Stats {
        delivered: 60,
        bytes: 1_000_000,
        ..Default::default()
    };
    m.totals(&stats);
    m.queued(3);
    m.queued(1);
    sound.received.store(200, Relaxed);
    m.row(&sound, &mut last, &mut row, 1.);
    assert_eq!(row, "60,0,0,0,8000,3,0,0,0,200,0,0");
    assert_eq!(row.split(',').count(), CLIENT_COLUMNS.split(',').count());
    stats.delivered += 58;
    stats.lost += 2;
    m.totals(&stats);
    row.clear();
    sound.received.store(397, Relaxed);
    sound.lost.store(3, Relaxed);
    sound.late.store(1, Relaxed);
    m.row(&sound, &mut last, &mut row, 1.);
    assert_eq!(row, "58,2,0,0,0,0,0,0,0,197,3,1");
}

#[test]
fn capture_line_keeps_only_known_numbers() {
    assert_eq!(capture_columns("capture_ready=1 frame=1"), None);
    assert_eq!(
        capture_columns("capture_tick encoded=60 desktop=61 merged=2 merged_max=1 enc_ms=2.91 enc_max_ms=4.20 write_max_ms=0.40\r\n").as_deref(),
        Some("60,61,2,1,2.91,4.20,0.40")
    );
    assert_eq!(
        capture_columns("capture_tick encoded=60 enc_ms=x,1").as_deref(),
        Some("60,,,,,,")
    );
}

#[test]
fn prune_keeps_the_newest_files_and_ignores_others() {
    let dir = std::env::temp_dir().join(format!("stream-metrics-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for i in 0..5u64 {
        let f = File::create(dir.join(format!("metrics-host-{i}.csv"))).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(1000 + i))
            .unwrap();
    }
    File::create(dir.join("session-host.log")).unwrap();
    prune(&dir, 2);
    let mut left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "metrics-host-3.csv",
            "metrics-host-4.csv",
            "session-host.log"
        ]
    );
    fs::remove_dir_all(dir).unwrap();
}

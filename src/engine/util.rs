//! Platform-free helpers of the measurement engine. Compiled natively for the
//! unit tests and in the browser build.

use std::collections::VecDeque;

use crate::model::result::{ProgressSample, TWO_WAY_HTTP_STREAMS};

/// Size of the binary frames the client sends (SPEC §5.5).
pub const CHUNK_BYTES: usize = 64 * 1024;

/// Upload pacing: keep at most this many bytes queued in a socket (SPEC §5.5).
pub const MAX_BUFFERED_BYTES: u32 = 8 * 1024 * 1024;

/// Size of the random upload buffer (a multiple of [`CHUNK_BYTES`]).
pub const UPLOAD_BUFFER_BYTES: usize = 4 * 1024 * 1024;

/// Sliding window of the live throughput meter.
pub const LIVE_WINDOW_MS: f64 = 250.0;

/// Interval between live throughput updates.
pub const LIVE_INTERVAL_MS: u32 = 100;

/// Turns an `http(s)://host[:port]` origin into the `ws(s)://` URL of `path`.
/// A trailing slash on the origin is ignored.
pub fn ws_url(origin: &str, path: &str) -> String {
    let origin = origin.trim_end_matches('/');
    let rest = if let Some(r) = origin.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = origin.strip_prefix("http://") {
        format!("ws://{r}")
    } else {
        origin.to_string()
    };
    format!("{rest}{path}")
}

/// Splits `total` bytes over `streams` sockets; the first sockets take the
/// remainder. Never returns zero-sized parts unless `total < streams`, in
/// which case only `total` sockets get one byte each.
pub fn split_bytes(total: u64, streams: u8) -> Vec<u64> {
    let s = u64::from(streams.max(1));
    let base = total / s;
    let rem = total % s;
    (0..s)
        .map(|i| base + u64::from(i < rem))
        .filter(|&b| b > 0)
        .collect()
}

/// Extracts the `dur` of the first metric in a `Server-Timing` header,
/// e.g. `app;dur=12.5` → `12.5`. Prefers a metric named `app`.
pub fn parse_server_timing(header: &str) -> Option<f64> {
    let mut first = None;
    for metric in header.split(',') {
        let mut parts = metric.split(';').map(str::trim);
        let name = parts.next().unwrap_or("");
        let dur = parts.find_map(|p| {
            let (k, v) = p.split_once('=')?;
            if k.trim().eq_ignore_ascii_case("dur") {
                v.trim().trim_matches('"').parse::<f64>().ok()
            } else {
                None
            }
        });
        if let Some(d) = dur.filter(|d| d.is_finite() && *d >= 0.0) {
            if name == "app" {
                return Some(d);
            }
            first.get_or_insert(d);
        }
    }
    first
}

/// Instantaneous throughput over a sliding window, fed with a cumulative byte
/// counter at a fixed interval (not per frame, so the hot path stays a counter
/// increment).
#[derive(Debug, Clone, Default)]
pub struct LiveMeter {
    samples: VecDeque<(f64, u64)>,
}

impl LiveMeter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the cumulative `bytes` at time `t_ms` and returns the bps over
    /// roughly the last [`LIVE_WINDOW_MS`], once two samples exist.
    pub fn push(&mut self, t_ms: f64, bytes: u64) -> Option<f64> {
        self.samples.push_back((t_ms, bytes));
        // Keep the newest sample at or before the window start as the anchor.
        while self.samples.len() > 2 && self.samples[1].0 <= t_ms - LIVE_WINDOW_MS {
            self.samples.pop_front();
        }
        let &(t0, b0) = self.samples.front()?;
        let dt = t_ms - t0;
        if dt <= 0.0 {
            return None;
        }
        let db = bytes.saturating_sub(b0);
        Some(db as f64 * 8.0 / (dt / 1000.0))
    }
}

/// Duration of an HTTP-mode upload (SPEC §5.8). This server's `Server-Timing`
/// on `POST /api/__up` is the time it spent reading the body (first to last
/// byte), i.e. the transfer itself, so it is used directly, as in WebSocket
/// mode. Without it, `requestStart → responseStart` is the client estimate.
pub fn http_upload_duration_ms(request_to_response_ms: f64, server_ms: Option<f64>) -> f64 {
    match server_ms {
        Some(s) if s > 0.0 => s,
        _ => request_to_response_ms,
    }
}

/// Upload duration from the server's timer and the client's view.
///
/// The server times reading the body, but anything that buffers the upload first
/// (Docker's userland port proxy, a reverse proxy) makes the server read it at memory
/// speed and the result far too fast. The client's span (first byte sent until the
/// server's reply) minus the round trips it includes is a lower bound for the real
/// transfer time, so the longer of the two is used.
pub fn upload_duration_ms(
    server_ms: f64,
    client_ms: Option<f64>,
    round_trips: u32,
    rtt_ms: Option<f64>,
) -> f64 {
    let client = client_ms
        .filter(|c| c.is_finite())
        .map(|c| c - f64::from(round_trips) * rtt_ms.unwrap_or(0.0).max(0.0));
    match client {
        Some(c) if c > server_ms || !server_ms.is_finite() || server_ms <= 0.0 => c.max(0.0),
        _ => server_ms,
    }
}

/// Largest HTTP upload request; bigger uploads are sent as several back-to-back requests.
pub const HTTP_UPLOAD_CHUNK_BYTES: u64 = 16 * 1024 * 1024;

/// `total` bytes as consecutive pieces of at most `chunk` bytes (nothing for 0).
pub fn chunk_sizes(total: u64, chunk: u64) -> impl Iterator<Item = u64> {
    let chunk = chunk.max(1);
    (0..total.div_ceil(chunk)).map(move |i| chunk.min(total - i * chunk))
}

/// Timed steps grow the request size while requests are shorter than this.
pub const TIMED_GROW_BELOW_MS: f64 = 250.0;

/// Uploads of a two-way stage over HTTP grow while a request is shorter than this. They count
/// only when they are finished, so they have to stay short.
pub const TWO_WAY_GROW_BELOW_MS: f64 = 100.0;

/// Smallest request size of a timed transfer.
pub const TIMED_MIN_BYTES: u64 = 64 * 1024;

const TWO_WAY_SHARE_S: f64 = 0.25;

/// First request size of a timed transfer whose speed isn't known yet.
pub const TIMED_FIRST_BYTES: u64 = 1_000_000;

/// What each of the `streams` streams of a direction moves in a quarter second of a two-way
/// stage, at the speed this direction had alone; at most `max`.
///
/// About as much as may be on the way in a stream, in a few requests. It has to be enough for a
/// long round trip, and no more: browsers take in WebSocket data without slowing the server
/// down (one endless download filled the memory of Firefox, and a long queue there delays
/// uploads and timers), and they send all they hold before they close a socket, so a long
/// upload queue would go on after the test.
pub fn two_way_share(one_way_bps: Option<f64>, streams: u8, max: u64) -> u64 {
    let all = match one_way_bps.filter(|b| b.is_finite() && *b > 0.0) {
        Some(bps) => (bps / 8.0 * TWO_WAY_SHARE_S) as u64,
        None => TIMED_FIRST_BYTES,
    };
    (all / u64::from(streams.max(1))).clamp(TIMED_MIN_BYTES.min(max), max.max(1))
}

/// Without a confirmation for this long, an upload counts as stalled. Shorter than
/// [`SERIES_GAP_MS`](crate::model::result::SERIES_GAP_MS), so that the graph shows it as 0.
const CONFIRM_SILENCE_MS: f64 = 900.0;

/// A reading (time, bytes) of the upload counter in a stage that started at `start_ms` with
/// `before` bytes, from the last confirmation of the server.
///
/// The browser's own counter would be wrong: it takes in data long before it has passed a slow
/// link, so the live speed would start far too high and then drop to 0. The reading is as old as
/// the confirmation, because what has arrived since isn't known until the next one.
pub fn confirmed_reading(
    now_ms: f64,
    start_ms: f64,
    before: u64,
    last: Option<&ProgressSample>,
) -> (f64, u64) {
    let (t, bytes) = last.map_or((start_ms, 0), |r| (r.t_ms, r.bytes));
    let silent = now_ms - t >= CONFIRM_SILENCE_MS;
    (if silent { now_ms } else { t }, before + bytes)
}

/// The bytes a server has confirmed during a stage (`start_ms` to `stop_ms`), as readings of a
/// counter that starts at 0. Empty when nothing was confirmed.
///
/// At the end, a request is usually still on its way, so the last reading is the last
/// confirmation. But when the silence after it is longer than any before, the upload had
/// stalled, and a reading at the end makes that time count.
pub fn stage_readings(
    start_ms: f64,
    stop_ms: f64,
    confirmed: Vec<ProgressSample>,
) -> Vec<ProgressSample> {
    if confirmed.is_empty() {
        return confirmed;
    }
    let in_time = confirmed.partition_point(|r| r.t_ms <= stop_ms);
    let at = |t_ms, bytes| ProgressSample { t_ms, bytes };
    let mut out = vec![at(start_ms, 0)];
    out.extend(&confirmed[..in_time]);
    let last = out[out.len() - 1];
    let gaps = out.windows(2).map(|w| w[1].t_ms - w[0].t_ms);
    if stop_ms - last.t_ms > gaps.fold(0.0, f64::max) {
        out.push(at(stop_ms, last.bytes));
    }
    out.extend(&confirmed[in_time..]);
    out
}

/// Streams per direction of a two-way stage: as many as the one-way transfers used, and over
/// HTTP always [`TWO_WAY_HTTP_STREAMS`]. An upload stream pauses after each request there, and the
/// second one fills those pauses. Both directions get the same number.
pub fn two_way_streams(one_way: u8, http: bool) -> u8 {
    if http {
        TWO_WAY_HTTP_STREAMS
    } else {
        one_way.max(1)
    }
}

/// Size of the next request of a timed transfer: double while requests take
/// less than [`TIMED_GROW_BELOW_MS`], but never more than the last request's
/// rate can move in the time left (with a [`TIMED_MIN_BYTES`] floor).
pub fn next_timed_size(size: u64, duration_ms: f64, left_ms: f64, cap: u64) -> u64 {
    let mut next = size;
    if duration_ms < TIMED_GROW_BELOW_MS {
        next = next.saturating_mul(2);
    }
    if duration_ms > 0.0 && left_ms > 0.0 {
        let fits = (size as f64 / duration_ms * left_ms) as u64;
        next = next.min(fits);
    }
    next.clamp(TIMED_MIN_BYTES.min(cap), cap.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_urls() {
        assert_eq!(
            ws_url("http://127.0.0.1:3400", "/ws/data"),
            "ws://127.0.0.1:3400/ws/data"
        );
        assert_eq!(
            ws_url("https://nas.lan/", "/ws/probe"),
            "wss://nas.lan/ws/probe"
        );
    }

    #[test]
    fn splits() {
        assert_eq!(split_bytes(10, 1), vec![10]);
        assert_eq!(split_bytes(10, 3), vec![4, 3, 3]);
        assert_eq!(split_bytes(2, 4), vec![1, 1]);
        assert_eq!(split_bytes(8, 0), vec![8]);
        assert_eq!(
            split_bytes(1_000_000_000, 4).iter().sum::<u64>(),
            1_000_000_000
        );
    }

    #[test]
    fn server_timing() {
        assert_eq!(parse_server_timing("app;dur=12.5"), Some(12.5));
        assert_eq!(parse_server_timing("db;dur=3, app;dur=7"), Some(7.0));
        assert_eq!(parse_server_timing("cache;desc=hit, x;dur=2"), Some(2.0));
        assert_eq!(parse_server_timing("app;dur=\"4\""), Some(4.0));
        assert_eq!(parse_server_timing("app"), None);
        assert_eq!(parse_server_timing(""), None);
        assert_eq!(parse_server_timing("app;dur=-1"), None);
    }

    #[test]
    fn live_meter_window() {
        let mut m = LiveMeter::new();
        assert_eq!(m.push(0.0, 0), None);
        // 1.25 MB per 100 ms = 100 Mbps
        let bps = m.push(100.0, 1_250_000).unwrap();
        assert!((bps - 1e8).abs() < 1.0);
        m.push(200.0, 2_500_000);
        m.push(300.0, 3_750_000);
        // Rate drops to zero: the window only reaches back ~300 ms.
        m.push(400.0, 3_750_000);
        m.push(500.0, 3_750_000);
        let bps = m.push(600.0, 3_750_000).unwrap();
        assert_eq!(bps, 0.0);
        assert!(m.samples.len() <= 5);
    }

    #[test]
    fn live_meter_same_time() {
        let mut m = LiveMeter::new();
        m.push(5.0, 10);
        assert_eq!(m.push(5.0, 20), None);
    }

    #[test]
    fn upload_duration() {
        assert_eq!(http_upload_duration_ms(100.0, Some(90.0)), 90.0);
        assert_eq!(http_upload_duration_ms(100.0, Some(0.0)), 100.0);
        assert_eq!(http_upload_duration_ms(100.0, None), 100.0);
    }

    #[test]
    fn timed_request_sizes_fit_the_time_left() {
        // Short requests double...
        assert_eq!(
            next_timed_size(1_000_000, 50.0, 10_000.0, u64::MAX),
            2_000_000
        );
        // ...but never past what fits in the time left (1 MB per 100 ms, 300 ms left).
        assert_eq!(
            next_timed_size(1_000_000, 100.0, 300.0, u64::MAX),
            2_000_000
        );
        assert_eq!(
            next_timed_size(4_000_000, 400.0, 300.0, u64::MAX),
            3_000_000
        );
        // Floor and cap.
        assert_eq!(
            next_timed_size(1_000_000, 1000.0, 1.0, u64::MAX),
            TIMED_MIN_BYTES
        );
        assert_eq!(
            next_timed_size(1_000_000, 10.0, 10_000.0, 1_500_000),
            1_500_000
        );
        assert_eq!(next_timed_size(10, 10.0, 10_000.0, 10), 10);
    }

    #[test]
    fn chunk_sizes_cover_the_total() {
        assert_eq!(chunk_sizes(0, 16).count(), 0);
        assert_eq!(chunk_sizes(10, 16).collect::<Vec<_>>(), vec![10]);
        assert_eq!(chunk_sizes(32, 16).collect::<Vec<_>>(), vec![16, 16]);
        assert_eq!(chunk_sizes(33, 16).collect::<Vec<_>>(), vec![16, 16, 1]);
        let gb = 1_000_000_000;
        let parts: Vec<u64> = chunk_sizes(gb, HTTP_UPLOAD_CHUNK_BYTES).collect();
        assert_eq!(parts.iter().sum::<u64>(), gb);
        assert!(parts.iter().all(|&p| p <= HTTP_UPLOAD_CHUNK_BYTES));
    }

    #[test]
    fn upload_duration_is_never_shorter_than_the_client_saw() {
        // Normal LAN: server 80 ms; client 84 ms incl. one 3 ms round trip = 81 ms.
        assert_eq!(upload_duration_ms(80.0, Some(84.0), 1, Some(3.0)), 81.0);
        assert_eq!(upload_duration_ms(80.0, Some(82.0), 1, Some(3.0)), 80.0);
        // A proxy buffered the body: server read it in 5 ms, the client needed 800 ms.
        assert_eq!(upload_duration_ms(5.0, Some(800.0), 1, Some(3.0)), 797.0);
        // Chunked HTTP: 4 requests, so 4 round trips are subtracted.
        assert_eq!(upload_duration_ms(10.0, Some(412.0), 4, Some(3.0)), 400.0);
        // No client view, or no latency yet.
        assert_eq!(upload_duration_ms(80.0, None, 1, Some(3.0)), 80.0);
        assert_eq!(upload_duration_ms(5.0, Some(50.0), 1, None), 50.0);
        // Missing server time falls back to the client.
        assert_eq!(upload_duration_ms(0.0, Some(50.0), 1, Some(3.0)), 47.0);
    }

    #[test]
    fn a_two_way_request_is_a_quarter_second_of_its_stream() {
        let max = 8_000_000;
        assert_eq!(two_way_share(Some(64e6), 1, max), 2_000_000);
        assert_eq!(two_way_share(Some(64e6), 4, max), 500_000);
        // Not too small on a slow link, not above the limit on a fast one.
        assert_eq!(two_way_share(Some(1e6), 8, max), TIMED_MIN_BYTES);
        assert_eq!(two_way_share(Some(10e9), 1, max), max);
        assert_eq!(two_way_share(Some(1e6), 1, 1_000), 1_000);
        for unknown in [None, Some(0.0), Some(f64::NAN)] {
            assert_eq!(two_way_share(unknown, 2, max), 500_000);
        }
    }

    #[test]
    fn a_confirmed_reading_is_as_old_as_the_confirmation() {
        let last = ProgressSample {
            t_ms: 2_000.0,
            bytes: 9,
        };
        let read = |now_ms| confirmed_reading(now_ms, 1_000.0, 5, Some(&last));
        assert_eq!(read(2_050.0), (2_000.0, 14));
        assert_eq!(read(2_899.0), (2_000.0, 14));
        // The upload has stalled: the time counts.
        assert_eq!(read(2_900.0), (2_900.0, 14));
        // Nothing confirmed yet: the start of the stage.
        assert_eq!(confirmed_reading(1_300.0, 1_000.0, 5, None), (1_000.0, 5));
    }

    #[test]
    fn confirmed_uploads_cover_the_whole_stage() {
        let at = |t_ms, bytes| ProgressSample { t_ms, bytes };
        // The upload got nothing through after 3 s: the time until the end counts.
        assert_eq!(
            stage_readings(1_000.0, 11_000.0, vec![at(2_000.0, 5), at(4_000.0, 9)]),
            vec![
                at(1_000.0, 0),
                at(2_000.0, 5),
                at(4_000.0, 9),
                at(11_000.0, 9)
            ]
        );
        // The next one was still on its way at the end: measured up to the last one.
        let steady = vec![at(4_000.0, 5), at(7_000.0, 9), at(9_000.0, 14)];
        let mut readings = vec![at(1_000.0, 0)];
        readings.extend(&steady);
        assert_eq!(stage_readings(1_000.0, 11_000.0, steady), readings);
        // The first confirmation came after the end.
        assert_eq!(
            stage_readings(1_000.0, 11_000.0, vec![at(12_000.0, 5)]),
            vec![at(1_000.0, 0), at(11_000.0, 0), at(12_000.0, 5)]
        );
        assert_eq!(stage_readings(1_000.0, 11_000.0, vec![]), vec![]);
    }

    #[test]
    fn streams_of_a_two_way_stage() {
        assert_eq!(
            [(8, false), (4, true), (1, true)].map(|(s, h)| two_way_streams(s, h)),
            [8, 2, 2]
        );
    }
}

//! Side tasks that run alongside a transfer step: loaded-latency probes
//! (SPEC §5.6) and the live throughput meter.

use std::cell::{Cell, RefCell};

use super::EngineEvent;
use super::js::{now, sleep};
use super::runner::Link;
use super::util::{LIVE_INTERVAL_MS, LiveMeter};
use crate::model::profile::Direction;
use crate::model::result::Measurements;

/// Every `throttle_ms`, while a request is running (`request_start` is not
/// NaN), sends one probe and passes its RTT and the request's elapsed time
/// at send to `record`. Returns when the probe channel fails.
pub async fn probe_loop(
    link: &Link,
    throttle_ms: u32,
    request_start: &Cell<f64>,
    record: &dyn Fn(f64, f64),
) {
    loop {
        sleep(throttle_ms).await;
        let started = request_start.get();
        if started.is_nan() {
            continue;
        }
        let elapsed = now() - started;
        match link.ping().await {
            Ok(ms) => record(ms, elapsed),
            Err(_) => return,
        }
    }
}

/// Emits [`EngineEvent::Live`] every [`LIVE_INTERVAL_MS`] from `reading`, the cumulative byte
/// counter with its time since the run started, and records each new reading in
/// `measurements` for the throughput series and the timed peak/average.
/// Never returns.
pub async fn live_loop(
    direction: Direction,
    reading: &dyn Fn() -> (f64, u64),
    measurements: &RefCell<Measurements>,
    emit: &dyn Fn(EngineEvent),
) {
    let mut meter = LiveMeter::new();
    let mut last = f64::NEG_INFINITY;
    loop {
        let (t, bytes) = reading();
        if t > last {
            last = t;
            measurements.borrow_mut().push_progress(direction, t, bytes);
            if let Some(bps) = meter.push(t, bytes) {
                emit(EngineEvent::Live { direction, bps });
            }
        }
        sleep(LIVE_INTERVAL_MS).await;
    }
}

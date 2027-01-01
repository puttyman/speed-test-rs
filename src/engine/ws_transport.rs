//! WebSocket transport (SPEC §5.4, §5.5): ping/pong latency on the probe
//! socket, downloads timed on the client, uploads timed by the server, and
//! parallel streams over several data sockets.
//!
//! A transfer uses the first data sockets, one per stream. For the two-way stage
//! [`WsTransport::prepare_two_way`] gives each direction its own set, because a socket
//! carries one transfer at a time.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::future::{join_all, try_join, try_join_all};
use uuid::Uuid;

use super::js::{EngineError, Result, now, sleep, timeout};
use super::socket::Socket;
use super::util::{CHUNK_BYTES, MAX_BUFFERED_BYTES, split_bytes, ws_url};
use super::{Sample, UploadBuffer};
use crate::model::protocol::{ClientMsg, Limits, PROTOCOL_VERSION, Role, ServerMsg};

const CONNECT_TIMEOUT_MS: u32 = 5000;
const PING_TIMEOUT_MS: u32 = 10_000;

/// The data sockets of each direction of a two-way stage.
struct TwoWaySockets {
    download: Vec<Rc<Socket>>,
    upload: Vec<Rc<Socket>>,
}

pub struct WsTransport {
    origin: String,
    session: Uuid,
    auth: Option<String>,
    probe: Socket,
    /// Every data socket of the run. Closed ones stay, so the byte counters never go back.
    data: RefCell<Vec<Rc<Socket>>>,
    two_way: RefCell<Option<TwoWaySockets>>,
    upload: UploadBuffer,
    next_id: Cell<u32>,
    next_seq: Cell<u32>,
}

/// Opens a socket on `path` and greets the server.
pub async fn open(
    origin: &str,
    path: &str,
    session: Uuid,
    role: Role,
    auth: Option<String>,
    device: Option<crate::model::protocol::DeviceInfo>,
) -> Result<Socket> {
    let hello = ClientMsg::Hello {
        session,
        role,
        device,
        auth,
        protocol_version: Some(PROTOCOL_VERSION),
    };
    Socket::connect(&ws_url(origin, path), &hello, CONNECT_TIMEOUT_MS).await
}

impl WsTransport {
    /// Opens the probe socket and `streams` data sockets in parallel.
    pub async fn connect(
        origin: &str,
        session: Uuid,
        auth: Option<String>,
        streams: u8,
        upload: UploadBuffer,
    ) -> Result<Self> {
        let probe = open(
            origin,
            "/ws/probe",
            session,
            Role::Probe,
            auth.clone(),
            None,
        );
        let data = try_join_all(
            (0..streams.max(1))
                .map(|_| open(origin, "/ws/data", session, Role::Data, auth.clone(), None)),
        );
        let (probe, data) = futures::future::try_join(probe, data).await?;
        Ok(Self {
            origin: origin.to_string(),
            session,
            auth,
            probe,
            data: RefCell::new(data.into_iter().map(Rc::new).collect()),
            two_way: RefCell::new(None),
            upload,
            next_id: Cell::new(1),
            next_seq: Cell::new(1),
        })
    }

    pub fn limits(&self) -> Limits {
        self.probe.welcome.limits
    }

    /// Gives each direction its own `streams` data sockets for the transfers that follow.
    /// Sockets that are still open are used again and the missing ones are opened now: the
    /// server closes a socket that receives nothing for 30 s, so they can't be opened when
    /// the run starts. Does nothing once it has worked.
    pub async fn prepare_two_way(&self, streams: u8) -> Result<()> {
        if self.two_way.borrow().is_some() {
            return Ok(());
        }
        let streams = usize::from(streams.max(1));
        let mut open_now: Vec<Rc<Socket>> = self
            .data
            .borrow()
            .iter()
            .filter(|s| !s.is_closed())
            .cloned()
            .collect();
        let missing = (2 * streams).saturating_sub(open_now.len());
        let opened = try_join_all((0..missing).map(|_| {
            open(
                &self.origin,
                "/ws/data",
                self.session,
                Role::Data,
                self.auth.clone(),
                None,
            )
        }))
        .await?;
        let opened: Vec<Rc<Socket>> = opened.into_iter().map(Rc::new).collect();
        self.data.borrow_mut().extend(opened.iter().cloned());
        open_now.extend(opened);
        let upload = open_now[streams..2 * streams].to_vec();
        open_now.truncate(streams);
        *self.two_way.borrow_mut() = Some(TwoWaySockets {
            download: open_now,
            upload,
        });
        Ok(())
    }

    /// The sockets a transfer of `bytes` over `streams` streams uses, with their shares.
    fn split(&self, download: bool, bytes: u64, streams: u8) -> (Vec<Rc<Socket>>, Vec<u64>) {
        let data = self.data.borrow();
        let two_way = self.two_way.borrow();
        let set = match two_way.as_ref() {
            Some(t) if download => &t.download,
            Some(t) => &t.upload,
            None => &*data,
        };
        let parts = split_bytes(bytes, streams.min(set.len() as u8));
        (set[..parts.len()].to_vec(), parts)
    }

    fn id(&self) -> u32 {
        let id = self.next_id.get();
        self.next_id.set(id.wrapping_add(1));
        id
    }

    /// One ping/pong round trip on the probe socket, in ms.
    pub async fn ping(&self) -> Result<f64> {
        let seq = self.next_seq.get();
        self.next_seq.set(seq.wrapping_add(1));
        let sent = now();
        self.probe.send(&ClientMsg::Ping { seq })?;
        timeout(PING_TIMEOUT_MS, "a pong", async {
            loop {
                let m = self.probe.recv().await?;
                match m.msg {
                    ServerMsg::Pong { seq: s } if s == seq => return Ok(m.at - sent),
                    ServerMsg::Error { code, message } => {
                        return Err(EngineError::Server { code, message });
                    }
                    // Late pongs of abandoned probes, presence, …
                    _ => {}
                }
            }
        })
        .await
    }

    /// Cumulative progress counter for the live meter.
    pub fn progress(&self, download: bool) -> u64 {
        let data = self.data.borrow();
        if download {
            data.iter().map(|s| s.rx_bytes()).sum()
        } else {
            data.iter()
                .map(|s| s.tx_bytes().saturating_sub(u64::from(s.buffered_amount())))
                .sum()
        }
    }

    /// Downloads `bytes` split over `streams` sockets. Duration: first byte
    /// on any socket → last byte on all sockets, timed on the client.
    pub async fn download(&self, bytes: u64, streams: u8) -> Result<Sample> {
        let (sockets, parts) = self.split(true, bytes, streams);
        let mut ids = Vec::with_capacity(parts.len());
        let mut start_rx = Vec::with_capacity(parts.len());
        for (s, &n) in sockets.iter().zip(&parts) {
            s.reset_rx_timing();
            start_rx.push(s.rx_bytes());
            let id = self.id();
            ids.push(id);
            s.send(&ClientMsg::Download { id, bytes: n })?;
        }
        let server = join_all(
            sockets
                .iter()
                .zip(&ids)
                .map(|(s, &id)| wait_download_done(s, id)),
        )
        .await;
        let mut server_ms: f64 = 0.0;
        let mut first = f64::INFINITY;
        let mut last = f64::NEG_INFINITY;
        for (i, r) in server.into_iter().enumerate() {
            server_ms = server_ms.max(r?);
            let s = &sockets[i];
            let got = s.rx_bytes() - start_rx[i];
            if got != parts[i] {
                return Err(EngineError::Protocol(format!(
                    "download {}: received {got} of {} bytes",
                    ids[i], parts[i]
                )));
            }
            if let Some((a, b)) = s.rx_timing() {
                first = first.min(a);
                last = last.max(b);
            }
        }
        let client_ms = last - first;
        // A tiny transfer can land within one timer tick; fall back to the
        // server's send time rather than reporting an infinite rate.
        let duration_ms = if client_ms.is_finite() && client_ms > 0.0 {
            client_ms
        } else {
            server_ms
        };
        Ok(Sample {
            duration_ms,
            server_ms: Some(server_ms),
            client_ms: None,
            round_trips: 0,
        })
    }

    /// Uploads `bytes` split over `streams` sockets, paced by
    /// `bufferedAmount`. Duration: the server-measured time (the longest
    /// stream when parallel).
    pub async fn upload(&self, bytes: u64, streams: u8) -> Result<Sample> {
        let (sockets, parts) = self.split(false, bytes, streams);
        let mut ids = Vec::with_capacity(parts.len());
        for (s, &n) in sockets.iter().zip(&parts) {
            let id = self.id();
            ids.push(id);
            s.send(&ClientMsg::Upload { id, bytes: n })?;
        }
        let t_start = now();
        let mut remaining = parts.clone();
        let mut offsets = vec![0usize; parts.len()];
        let buf_len = self.upload.len();
        loop {
            let mut pending = false;
            for (i, s) in sockets.iter().enumerate() {
                while remaining[i] > 0 && s.buffered_amount() < MAX_BUFFERED_BYTES {
                    let off = offsets[i];
                    let n = self.send_chunk(s, off, remaining[i])?;
                    remaining[i] -= n;
                    offsets[i] = (off + CHUNK_BYTES) % buf_len;
                }
                pending |= remaining[i] > 0;
            }
            if !pending {
                break;
            }
            // Let the socket drain (and timers run).
            sleep(1).await;
        }
        let results = join_all(
            sockets
                .iter()
                .zip(&ids)
                .map(|(s, &id)| wait_upload_done(s, id)),
        )
        .await;
        let client_ms = now() - t_start;
        let mut server_ms: f64 = 0.0;
        for (i, r) in results.into_iter().enumerate() {
            let (got, ms) = r?;
            if got != parts[i] {
                return Err(EngineError::Protocol(format!(
                    "upload {}: server received {got} of {} bytes",
                    ids[i], parts[i]
                )));
            }
            server_ms = server_ms.max(ms);
        }
        Ok(Sample {
            duration_ms: server_ms,
            server_ms: Some(server_ms),
            // `upload` request out, `upload_done` back: one round trip.
            client_ms: Some(client_ms),
            round_trips: 1,
        })
    }

    /// Downloads on all sockets of a two-way stage until it is dropped, without a pause: each
    /// socket always has requests on order, together less than `share` bytes. `arrived` hears of
    /// every finished one.
    pub async fn download_nonstop(&self, share: u64, arrived: &dyn Fn()) -> Result<()> {
        let sockets = self.two_way_sockets(|t| &t.download)?;
        let bytes = (share / 4).max(1);
        let each = sockets.iter().map(|s| async move {
            let order = || {
                s.send(&ClientMsg::Download {
                    id: self.id(),
                    bytes,
                })
            };
            let mut expected = s.rx_bytes();
            order()?;
            order()?;
            loop {
                order()?;
                next_download_done(s).await?;
                expected += bytes;
                // Parts of the next one may already be there.
                if s.rx_bytes() < expected {
                    return Err(EngineError::Protocol(format!(
                        "two-way download: received {} of {expected} bytes",
                        s.rx_bytes()
                    )));
                }
                arrived();
            }
        });
        try_join_all(each).await.map(|_: Vec<()>| ())
    }

    fn two_way_sockets(
        &self,
        direction: impl Fn(&TwoWaySockets) -> &Vec<Rc<Socket>>,
    ) -> Result<Vec<Rc<Socket>>> {
        match self.two_way.borrow().as_ref() {
            Some(t) => Ok(direction(t).clone()),
            None => Err(EngineError::Protocol("no two-way sockets".into())),
        }
    }

    /// Uploads on all sockets of a two-way stage until it is dropped, without a pause: each
    /// socket sends one request of at most `max_request` bytes after the other and doesn't
    /// wait for the replies. At most `share` bytes wait in each socket. `arrived` gets the
    /// size of every request the server has confirmed.
    pub async fn upload_nonstop(
        &self,
        share: u64,
        max_request: u64,
        arrived: &dyn Fn(u64),
    ) -> Result<()> {
        let sockets = self.two_way_sockets(|t| &t.upload)?;
        let bytes = (share / 4).min(max_request).max(1);
        let each = sockets.iter().map(|s| async move {
            let send = async {
                let (mut offset, mut since_pause) = (0, 0);
                loop {
                    s.send(&ClientMsg::Upload {
                        id: self.id(),
                        bytes,
                    })?;
                    let mut left = bytes;
                    while left > 0 {
                        // Let the socket drain (and timers run).
                        while since_pause >= share || u64::from(s.buffered_amount()) >= share {
                            sleep(1).await;
                            since_pause = 0;
                        }
                        let n = self.send_chunk(s, offset, left)?;
                        left -= n;
                        since_pause += n;
                        offset = (offset + CHUNK_BYTES) % self.upload.len();
                    }
                }
            };
            let receive = async {
                loop {
                    let (id, got, _) = next_upload_done(s).await?;
                    if got != bytes {
                        return Err(EngineError::Protocol(format!(
                            "upload {id}: server received {got} of {bytes} bytes"
                        )));
                    }
                    arrived(got);
                }
            };
            try_join::<_, _>(send, receive).await.map(|((), ())| ())
        });
        try_join_all(each).await.map(|_| ())
    }

    /// Sends the next piece of a request with `left` bytes to go; returns its size.
    fn send_chunk(&self, s: &Socket, offset: usize, left: u64) -> Result<u64> {
        let n = left.min(CHUNK_BYTES as u64) as usize;
        if n == CHUNK_BYTES {
            s.send_view(self.upload.chunk(offset / CHUNK_BYTES))?;
        } else {
            s.send_view(&self.upload.view(offset, n))?;
        }
        Ok(n as u64)
    }
}

async fn wait_download_done(s: &Socket, id: u32) -> Result<f64> {
    loop {
        let (i, server_ms) = next_download_done(s).await?;
        if i == id {
            return Ok(server_ms);
        }
    }
}

/// ID and server-measured duration of the next finished download.
async fn next_download_done(s: &Socket) -> Result<(u32, f64)> {
    loop {
        match s.recv().await?.msg {
            ServerMsg::DownloadDone { id, server_ms } => return Ok((id, server_ms)),
            ServerMsg::Error { code, message } => {
                return Err(EngineError::Server { code, message });
            }
            _ => {}
        }
    }
}

async fn wait_upload_done(s: &Socket, id: u32) -> Result<(u64, f64)> {
    loop {
        let (i, bytes, server_ms) = next_upload_done(s).await?;
        if i == id {
            return Ok((bytes, server_ms));
        }
    }
}

/// ID, size and server-measured duration of the next finished upload.
async fn next_upload_done(s: &Socket) -> Result<(u32, u64, f64)> {
    loop {
        match s.recv().await?.msg {
            ServerMsg::UploadDone {
                id,
                bytes,
                server_ms,
            } => return Ok((id, bytes, server_ms)),
            ServerMsg::Error { code, message } => {
                return Err(EngineError::Server { code, message });
            }
            _ => {}
        }
    }
}

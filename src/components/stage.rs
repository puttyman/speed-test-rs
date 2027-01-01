//! The stage of the test page (SPEC §7.3): the server on the left, one row
//! per device on the right, and the live streams between them. The rows are
//! plain HTML (a list with names and speeds); the canvas only illustrates them.

use leptos::prelude::*;
use uuid::Uuid;

use super::charts::Series;
use super::devices_panel::phase_title;
use super::group_view::share_text;
use super::icons;
use super::motion::stream::{chip_size, row_height};
use super::motion::{FlowLane, FlowMode, StreamCanvas};
use super::presence::{others_testing, slot_of};
use crate::model::protocol::{DeviceKind, Peer, PeerState, Phase};
use crate::model::result::GroupResult;
use crate::model::units::{Unit, format_rate};
use crate::ui_state::use_ui_state;

/// Rows from which the layout drops second lines.
const DENSE_FROM: usize = 9;

/// One device on the stage.
#[derive(Debug, Clone, PartialEq)]
pub struct StageLane {
    /// Nil for this device, so its row survives solo and group changes.
    pub id: Uuid,
    /// Categorical color `1..=8`.
    pub slot: u8,
    pub name: String,
    pub label: Option<String>,
    pub kind: DeviceKind,
    pub you: bool,
    pub down_bps: f64,
    pub up_bps: f64,
    /// In a two-way stage: both streams are drawn, one above the other.
    pub two_way: bool,
    /// The speed shown next to the name.
    pub rate: Option<f64>,
    /// One or two words: "Joined", "Download", "32%".
    pub note: String,
    /// Not joined (yet), or dropped out: drawn dashed.
    pub linked: bool,
}

// ---------------------------------------------------------------------------------------------
// Who is on the stage
// ---------------------------------------------------------------------------------------------

/// A lane for `peer` without traffic. `me` is this page's session.
fn peer_lane(peer: &Peer, me: Option<Uuid>, slot: Series, note: &str) -> StageLane {
    let you = peer.is_you || me == Some(peer.id);
    StageLane {
        id: if you { Uuid::nil() } else { peer.id },
        slot: match slot {
            Series::Device(n) => n,
            _ => 1,
        },
        name: peer.device_name.clone(),
        label: peer.label.clone(),
        kind: peer.device_kind,
        you,
        down_bps: 0.0,
        up_bps: 0.0,
        two_way: false,
        rate: None,
        note: note.to_string(),
        linked: true,
    }
}

/// Live speeds of `state` on the lane, and its phase as the note.
fn with_state(mut lane: StageLane, state: &PeerState) -> StageLane {
    if let PeerState::Testing {
        phase,
        down_bps,
        up_bps,
        ..
    } = *state
    {
        // The server's rates cover the last second, so they outlast a transfer.
        if matches!(phase, Phase::Download | Phase::Upload | Phase::TwoWay) {
            lane.two_way = phase == Phase::TwoWay;
            lane.down_bps = down_bps;
            lane.up_bps = up_bps;
            lane.rate = Some(down_bps + up_bps);
        }
        lane.note = phase_title(phase).to_string();
    }
    lane
}

/// A solo test: this device, and others while they are testing.
/// `live` is this device's own (phase, download bps, upload bps) while it runs.
pub fn solo_lanes(
    peers: &[Peer],
    order: &[Uuid],
    fallback_name: &str,
    live: Option<(Phase, f64, f64)>,
) -> Vec<StageLane> {
    let you = peers.iter().find(|p| p.is_you).cloned().unwrap_or(Peer {
        id: Uuid::nil(),
        device_name: String::new(),
        device_kind: Default::default(),
        label: None,
        is_you: true,
        state: PeerState::Idle,
    });
    let mut mine = peer_lane(&you, None, slot_of(order, you.id), "");
    mine.label = None;
    if mine.name.trim().is_empty() {
        mine.name = if fallback_name.trim().is_empty() {
            "This device".into()
        } else {
            fallback_name.trim().into()
        };
    }
    if let Some((phase, down_bps, up_bps)) = live {
        // The page's own reading is ahead of the server's peer updates.
        mine = with_state(
            mine,
            &PeerState::Testing {
                phase,
                down_bps,
                up_bps,
                latency_ms: None,
            },
        );
    }
    let others = others_testing(peers);
    std::iter::once(mine)
        .chain(
            others
                .iter()
                .map(|p| with_state(peer_lane(p, None, slot_of(order, p.id), ""), &p.state)),
        )
        .collect()
}

/// An invite this device hasn't answered: the host, and this device dashed.
pub fn invite_lanes(peers: &[Peer], order: &[Uuid], host: &str) -> Vec<StageLane> {
    let host = peers.iter().find(|p| !p.is_you && p.device_name == host);
    let you = peers.iter().find(|p| p.is_you);
    host.map(|p| peer_lane(p, None, slot_of(order, p.id), "Host"))
        .into_iter()
        .chain(you.map(|p| StageLane {
            linked: false,
            ..peer_lane(p, None, slot_of(order, p.id), "Invited")
        }))
        .collect()
}

/// A forming group: its members, then the other visible devices as invited.
pub fn lobby_lanes(
    members: &[Peer],
    host: Uuid,
    peers: &[Peer],
    order: &[Uuid],
    me: Option<Uuid>,
) -> Vec<StageLane> {
    let joined = members.iter().map(|m| {
        let note = if m.id == host { "Host" } else { "Joined" };
        peer_lane(m, me, slot_of(order, m.id), note)
    });
    let invited = peers
        .iter()
        .filter(|p| !members.iter().any(|m| m.id == p.id))
        .map(|p| StageLane {
            linked: false,
            ..peer_lane(p, me, slot_of(order, p.id), "Invited")
        });
    joined.chain(invited).collect()
}

/// A group test: every member, with its share of the traffic right now.
/// `ready` during the countdown.
pub fn group_lanes(
    members: &[Peer],
    peers: &[Peer],
    me: Option<Uuid>,
    ready: bool,
) -> Vec<StageLane> {
    let mut lanes: Vec<StageLane> = members
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let lane = peer_lane(
                m,
                me,
                Series::slot(i),
                if ready { "Ready" } else { "Waiting" },
            );
            match peers.iter().find(|p| p.id == m.id) {
                Some(p) if !ready => with_state(lane, &p.state),
                Some(_) => lane,
                None => StageLane {
                    linked: false,
                    note: "Disconnected".into(),
                    ..lane
                },
            }
        })
        .collect();
    let total: f64 = lanes.iter().filter_map(|l| l.rate).sum();
    if total > 0.0 {
        for l in &mut lanes {
            if let Some(r) = l.rate {
                l.note = share_text(Some(r / total));
            }
        }
    }
    lanes
}

/// The result of a group test: download speeds, shares and uploads.
pub fn result_lanes(result: &GroupResult, me: Option<Uuid>, unit: Unit) -> Vec<StageLane> {
    result
        .members
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let you = me == Some(m.session);
            let note = match (m.incomplete, m.upload_bps) {
                (true, _) => "Dropped out".to_string(),
                (_, Some(up)) => {
                    let (v, _) = format_rate(up, unit);
                    format!("{}, {v} up", share_text(m.download_share))
                }
                _ => share_text(m.download_share),
            };
            StageLane {
                id: if you { Uuid::nil() } else { m.session },
                slot: (i % 8) as u8 + 1,
                name: m.device_name.clone(),
                label: m.label.clone(),
                kind: m.device_kind,
                you,
                down_bps: m.download_bps.unwrap_or(0.0),
                up_bps: 0.0,
                two_way: false,
                rate: m.download_bps,
                note,
                linked: !m.incomplete,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------------------------

#[component]
pub fn Stage(
    #[prop(into)] lanes: Signal<Vec<StageLane>>,
    #[prop(into)] mode: Signal<FlowMode>,
    #[prop(into)] pulses: Signal<u32>,
    #[prop(into)] lost: Signal<u64>,
) -> impl IntoView {
    let n = Memo::new(move |_| lanes.with(Vec::len));
    let flow = Signal::derive(move || {
        lanes.with(|lanes| {
            let alone = lanes.len() == 1;
            lanes
                .iter()
                .map(|l| FlowLane {
                    id: l.id,
                    slot: if alone { 0 } else { l.slot },
                    down_bps: l.down_bps,
                    up_bps: l.up_bps,
                    split: l.two_way,
                    linked: l.linked,
                })
                .collect::<Vec<_>>()
        })
    });
    view! {
        <div
            class="stage"
            class:is-solo=move || { n.get() <= 1 }
            class:is-dense=move || { n.get() >= DENSE_FROM }
            style=move || {
                let n = n.get();
                format!("--lanes:{n};--lane-h:{}px;--chip:{}px", row_height(n), chip_size(n))
            }
        >
            <div class="stage-server">
                <span class="stage-chip" aria-hidden="true">{icons::server()}</span>
                <span class="stage-name">"Server"</span>
            </div>
            <StreamCanvas lanes=flow mode=mode pulses=pulses lost=lost/>
            <ul class="lanes" aria-label="Devices in this test">
                <For
                    each=move || lanes.with(|l| l.iter().map(|l| l.id).collect::<Vec<_>>())
                    key=|id| *id
                    let:id
                >
                    <LaneRow lane=Signal::derive(move || {
                        lanes.with(|l| l.iter().find(|l| l.id == id).cloned())
                    })/>
                </For>
            </ul>
        </div>
    }
}

#[component]
fn LaneRow(#[prop(into)] lane: Signal<Option<StageLane>>) -> impl IntoView {
    let ui = use_ui_state();
    let lane = Memo::new(move |_| lane.get());
    // The parts change at different rates: names rarely, speeds four times a second.
    let part = move |f: fn(&StageLane) -> String| {
        Memo::new(move |_| lane.with(|l| l.as_ref().map(f).unwrap_or_default()))
    };
    let name = part(|l| l.name.clone());
    let label = part(|l| l.label.clone().unwrap_or_default());
    let note = part(|l| l.note.clone());
    let kind = Memo::new(move |_| lane.with(|l| l.as_ref().map(|l| l.kind).unwrap_or_default()));
    let is = move |f: fn(&StageLane) -> bool| move || lane.with(|l| l.as_ref().is_some_and(f));
    let slot = Memo::new(move |_| lane.with(|l| l.as_ref().map_or(1, |l| l.slot)));
    view! {
        <li
            class=move || format!("lane series-device-{}", slot.get())
            class:is-you=is(|l| l.you)
            class:is-out=is(|l| !l.linked)
        >
            <span class="stage-chip" aria-hidden="true">{move || icons::device_kind(kind.get())}</span>
            <span class="lane-text">
                <span class="stage-name">
                    <span class="lane-name">{move || name.get()}</span>
                    <Show when=is(|l| l.you)>
                        <span class="you-tag">"You"</span>
                    </Show>
                </span>
                <span class="lane-label">{move || label.get()}</span>
            </span>
            <span class="lane-value">
                {move || {
                    lane.with(|l| l.as_ref().and_then(|l| l.rate))
                        .map(|r| {
                            let (v, u) = format_rate(r, ui.units.get());
                            view! {
                                <span class="lane-speed">
                                    <strong>{v}</strong>
                                    " "
                                    {u}
                                </span>
                            }
                        })
                }}
                <span class="lane-note">{move || note.get()}</span>
            </span>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(n: u128, you: bool, state: PeerState) -> Peer {
        Peer {
            id: Uuid::from_u128(n),
            device_name: format!("D{n}"),
            device_kind: Default::default(),
            label: Some("Kitchen".into()),
            is_you: you,
            state,
        }
    }

    fn testing(phase: Phase, down_bps: f64, up_bps: f64) -> PeerState {
        PeerState::Testing {
            phase,
            down_bps,
            up_bps,
            latency_ms: None,
        }
    }

    #[test]
    fn solo_shows_you_and_whoever_is_testing() {
        // Before presence connects there is still one lane.
        let l = solo_lanes(&[], &[], "", None);
        assert_eq!((l.len(), l[0].name.as_str()), (1, "This device"));
        let peers = [
            peer(1, true, PeerState::Idle),
            peer(2, false, PeerState::Idle),
            peer(3, false, testing(Phase::Upload, 0.0, 5e6)),
        ];
        let order: Vec<Uuid> = peers.iter().map(|p| p.id).collect();
        let l = solo_lanes(&peers, &order, "", Some((Phase::Download, 9e6, 0.0)));
        assert_eq!(l.len(), 2);
        assert_eq!(
            (l[0].id, l[0].down_bps, l[0].rate),
            (Uuid::nil(), 9e6, Some(9e6))
        );
        assert_eq!(
            (l[1].slot, l[1].up_bps, l[1].note.as_str()),
            (3, 5e6, "Upload")
        );
        // Latency has no speed to show.
        let l = solo_lanes(&peers, &order, "", Some((Phase::Latency, 0.0, 0.0)));
        assert_eq!((l[0].rate, l[0].note.as_str()), (None, "Latency"));
    }

    #[test]
    fn lobby_lists_members_then_invited() {
        let peers = [
            peer(1, true, PeerState::Idle),
            peer(2, false, PeerState::Idle),
            peer(3, false, PeerState::Idle),
        ];
        let l = lobby_lanes(
            &peers[..2],
            Uuid::from_u128(1),
            &peers,
            &[],
            Some(Uuid::from_u128(1)),
        );
        let shape: Vec<(&str, bool, bool)> = l
            .iter()
            .map(|l| (l.note.as_str(), l.linked, l.you))
            .collect();
        assert_eq!(
            shape,
            vec![
                ("Host", true, true),
                ("Joined", true, false),
                ("Invited", false, false)
            ]
        );
        let l = invite_lanes(&peers, &[], "D2");
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].note.as_str(), l[1].linked), ("Host", false));
    }

    #[test]
    fn group_shares_and_dropouts() {
        let members = [
            peer(1, true, PeerState::Idle),
            peer(2, false, PeerState::Idle),
            peer(3, false, PeerState::Idle),
        ];
        let now = [
            peer(1, true, testing(Phase::Download, 75e6, 0.0)),
            peer(2, false, testing(Phase::Download, 25e6, 0.0)),
        ];
        let l = group_lanes(&members, &now, None, false);
        let notes: Vec<&str> = l.iter().map(|l| l.note.as_str()).collect();
        assert_eq!(notes, vec!["75%", "25%", "Disconnected"]);
        assert!(!l[2].linked);
        let l = group_lanes(&members, &now, None, true);
        assert_eq!((l[0].note.as_str(), l[0].rate), ("Ready", None));
    }

    #[test]
    fn a_two_way_lane_carries_both_directions() {
        let lanes = solo_lanes(&[], &[], "Laptop", Some((Phase::TwoWay, 340e6, 210e6)));
        assert_eq!(
            (lanes[0].down_bps, lanes[0].up_bps, lanes[0].rate),
            (340e6, 210e6, Some(550e6))
        );
        assert!(lanes[0].two_way);
        assert_eq!(lanes[0].note, "Two-way");
        // A one-way lane is drawn as before.
        let lanes = solo_lanes(&[], &[], "Laptop", Some((Phase::Upload, 0.0, 210e6)));
        assert!(!lanes[0].two_way);
        // Other devices, and the lanes of a group test.
        let peers = [
            peer(1, true, testing(Phase::TwoWay, 75e6, 15e6)),
            peer(2, false, testing(Phase::TwoWay, 25e6, 5e6)),
        ];
        let l = solo_lanes(&peers, &[], "", None);
        assert_eq!((l[1].two_way, l[1].rate), (true, Some(30e6)));
        let l = group_lanes(&peers, &peers, None, false);
        assert!(l.iter().all(|l| l.two_way));
        assert_eq!((l[0].note.as_str(), l[1].note.as_str()), ("75%", "25%"));
    }
}

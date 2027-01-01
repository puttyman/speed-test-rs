//! The controls of "Test together" in the hero (SPEC §7.11): answering an
//! invite, waiting for devices to join, and leaving or closing a group test.

use leptos::prelude::*;

use super::length_slider::{LengthSlider, format_length};
use super::presence::{GroupStage, GroupView, Invite, use_presence};
use super::two_way::{TwoWaySwitch, switch_note};

/// `"10 s download, then 10 s upload"`, and `", then 10 s both ways"` with the two-way stage.
fn plan_text(direction_ms: Option<u32>, two_way: bool) -> String {
    let l = format_length(direction_ms.unwrap_or(10_000));
    let both = if two_way {
        format!(", then {l} both ways")
    } else {
        String::new()
    };
    format!("{l} download, then {l} upload{both}")
}

pub fn invite_caption(invite: &Invite) -> String {
    format!(
        "{}, on every device at the same moment.",
        plan_text(invite.direction_ms, invite.two_way)
    )
}

/// Title and caption of a forming group with `visible` devices around.
pub fn lobby_text(
    group: &GroupView,
    host: bool,
    visible: usize,
    direction_ms: Option<u32>,
) -> (String, String) {
    let n = group.members.len();
    if !host {
        let name = group
            .members
            .iter()
            .find(|m| m.id == group.host)
            .map_or("the host", |m| m.device_name.as_str());
        return (
            format!("Waiting for {name} to start"),
            format!("You're in. {}.", plan_text(direction_ms, group.two_way)),
        );
    }
    if n >= visible.max(2) {
        (
            "Everyone is in".into(),
            format!("{n} devices start at the same moment."),
        )
    } else {
        let caption = if n < 2 {
            "Every other device with this page open is invited.".to_string()
        } else {
            format!("{n} of {visible} are in. You can start without the rest.")
        };
        ("Waiting for the others to join".into(), caption)
    }
}

/// Join / Not now.
#[component]
pub fn InviteActions() -> impl IntoView {
    let presence = use_presence();
    let join = move |_| {
        if let Some(i) = presence.invite.get_untracked() {
            presence.join_group(i.group);
        }
    };
    view! {
        <div class="hero-buttons">
            <button type="button" class="start-button invite-join" on:click=join>
                "Join"
            </button>
            <button
                type="button"
                class="pill-button pill-ghost"
                on:click=move |_| presence.invite.set(None)
            >
                "Not now"
            </button>
        </div>
    }
}

/// Start now (host), and Cancel or Leave.
#[component]
pub fn LobbyActions() -> impl IntoView {
    let presence = use_presence();
    let host = Memo::new(move |_| presence.is_host());
    let ready = Memo::new(move |_| {
        presence
            .group
            .with(|g| g.as_ref().is_some_and(|g| g.members.len() >= 2))
    });
    view! {
        <div class="hero-buttons">
            <Show when=move || host.get()>
                <button
                    type="button"
                    class="start-button group-start"
                    disabled=move || !ready.get()
                    on:click=move |_| presence.start_group()
                >
                    "Start now"
                </button>
            </Show>
            <button
                type="button"
                class="pill-button pill-ghost"
                on:click=move |_| presence.leave_group()
            >
                {move || if host.get() { "Cancel" } else { "Leave" }}
            </button>
        </div>
    }
}

/// The host's choices: the length slider and the two-way switch.
#[component]
pub fn LobbyOptions() -> impl IntoView {
    let presence = use_presence();
    let length = Signal::derive(move || lobby_length(presence).unwrap_or(10_000));
    let host = Memo::new(move |_| presence.is_host());
    view! {
        <Show when=move || host.get()>
            <div class="group-length">
                <label class="group-length-label" for="group-length">
                    "Length"
                </label>
                <LengthSlider
                    id="group-length"
                    value=length
                    on_change=Callback::new(move |ms| presence.group_length.set(Some(ms)))
                />
                <span class="group-length-note">"each way"</span>
            </div>
            <TwoWaySwitch
                id="two-way-lobby"
                checked=Signal::derive(move || lobby_two_way(presence))
                on_change=Callback::new(move |on| presence.group_two_way.set(Some(on)))
                note=Signal::derive(move || switch_note(length.get()))
            />
        </Show>
    }
}

/// The host's pick in this lobby, else the group's length (tracked).
pub fn lobby_length(presence: super::presence::PresenceCtx) -> Option<u32> {
    presence
        .group_length
        .get()
        .or_else(|| presence.group.with(|g| g.as_ref()?.direction_ms))
}

/// Whether the group test gets a two-way stage: the host's choice in this lobby, else what
/// the group was created with (tracked).
pub fn lobby_two_way(presence: super::presence::PresenceCtx) -> bool {
    presence.group_two_way.get().unwrap_or_else(|| {
        presence
            .group
            .with(|g| g.as_ref().is_some_and(|g| g.two_way))
    })
}

/// Leave while a group test runs, Done afterwards.
#[component]
pub fn GroupActions() -> impl IntoView {
    let presence = use_presence();
    let over = Memo::new(move |_| {
        presence
            .stage
            .with(|s| matches!(s, GroupStage::Done | GroupStage::Failed(_)))
    });
    view! {
        <div class="hero-buttons">
            <button
                type="button"
                class="start-button"
                class:is-running=move || !over.get()
                on:click=move |_| presence.leave_group()
            >
                {move || if over.get() { "Done" } else { "Leave" }}
            </button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::protocol::{GroupState, Peer};
    use uuid::Uuid;

    fn group(n: u128) -> GroupView {
        GroupView {
            id: Uuid::nil(),
            host: Uuid::from_u128(1),
            members: (1..=n)
                .map(|i| Peer {
                    id: Uuid::from_u128(i),
                    device_name: format!("D{i}"),
                    device_kind: Default::default(),
                    label: None,
                    is_you: false,
                    state: Default::default(),
                })
                .collect(),
            state: GroupState::Forming,
            direction_ms: Some(4000),
            two_way: false,
        }
    }

    #[test]
    fn plan_texts() {
        assert_eq!(
            plan_text(Some(10_000), true),
            "10 s download, then 10 s upload, then 10 s both ways"
        );
        assert_eq!(plan_text(None, false), "10 s download, then 10 s upload");
        let invite = Invite {
            group: Uuid::nil(),
            host: "D1".into(),
            direction_ms: Some(4000),
            two_way: true,
        };
        assert_eq!(
            invite_caption(&invite),
            "4 s download, then 4 s upload, then 4 s both ways, on every device at the same moment."
        );
        // A member reads what the group will do, not what its own switch says.
        let mut g = group(3);
        g.two_way = true;
        assert_eq!(
            lobby_text(&g, false, 3, Some(4000)).1,
            "You're in. 4 s download, then 4 s upload, then 4 s both ways."
        );
    }

    #[test]
    fn lobby_texts() {
        let (t, c) = lobby_text(&group(1), true, 3, None);
        assert_eq!(t, "Waiting for the others to join");
        assert!(c.contains("invited"));
        let (_, c) = lobby_text(&group(2), true, 3, None);
        assert_eq!(c, "2 of 3 are in. You can start without the rest.");
        let (t, _) = lobby_text(&group(3), true, 3, None);
        assert_eq!(t, "Everyone is in");
        let (t, c) = lobby_text(&group(3), false, 3, Some(4000));
        assert_eq!(t, "Waiting for D1 to start");
        assert_eq!(c, "You're in. 4 s download, then 4 s upload.");
    }
}

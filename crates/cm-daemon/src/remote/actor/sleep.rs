//! Sleep and wake, the computer's last word to its phones, and keeping it awake.

use std::time::Duration;

use cm_remote::api::PartingReason;
use tokio::time::Instant;

use super::transmit::Pace;
use super::{Actor, Queued};
use crate::remote::awake::Inputs;
use crate::remote::power::PowerSignal;
use crate::remote::relay::frame::{self, ComputerStatus};

/// Within the platform's grace before sleep (one second).
const SLEEP_FLUSH: Duration = Duration::from_millis(900);

impl Actor {
    /// Every established session says `reason` and ends once it is out; with `status`, the
    /// relay also keeps "remote control off" (or "asleep") for the phones that are not
    /// connected. Goes out at once, past the pacing: it is a handful of small frames.
    pub(super) fn part_all(&mut self, reason: PartingReason, status: bool) {
        if self.socket.is_none() {
            return;
        }
        for peer in self.peers.values_mut() {
            peer.part(reason);
        }
        if status {
            let status = match reason {
                PartingReason::Asleep => ComputerStatus::Asleep,
                _ => ComputerStatus::RemoteOff,
            };
            self.control
                .push_front(Queued::Relay(frame::status(status)));
        }
        self.transmit_with(Pace::Unpaced);
    }

    pub(super) fn on_power(&mut self, signal: Option<PowerSignal>) {
        match signal {
            Some(PowerSignal::WillSleep(hold)) => {
                tracing::info!("the computer is going to sleep");
                self.say_live(cm_remote::live::LivePhase::Asleep);
                self.part_all(PartingReason::Asleep, true);
                match self.request_flush() {
                    Some(token) => {
                        self.sleeping = Some((token, Instant::now() + SLEEP_FLUSH, hold))
                    }
                    None => drop(hold),
                }
            }
            Some(PowerSignal::Woke) => {
                tracing::info!("the computer woke");
                self.connect_now();
            }
            None => self.power_events = None,
        }
    }

    pub(super) fn tick_sleep(&mut self, now: Instant) {
        if self
            .sleeping
            .as_ref()
            .is_some_and(|(_, deadline, _)| *deadline <= now)
        {
            self.sleeping = None;
        }
    }

    /// Holds or releases the computer awake as the rule says now.
    pub(super) fn decide_awake(&mut self) {
        let now = Instant::now();
        let is_eligible = self.is_enabled && self.member.is_signed_in() && !self.rows.is_empty();
        let last_request = self
            .peers
            .values()
            .filter(|peer| peer.is_connected())
            .filter_map(|peer| peer.last_request)
            .max();
        let is_crew_working =
            is_eligible && self.shared.crews.crew().is_ok_and(|crew| crew.is_busy());
        let inputs = Inputs {
            is_eligible,
            turns: *self.turns.borrow(),
            is_crew_working,
            last_request,
        };
        let decision = self.awake.decide(&inputs, now);
        self.awake_at = decision.next;
        if decision.hold != self.is_keeping_awake {
            self.is_keeping_awake = self.power.keep_awake(decision.hold);
        }
    }
}

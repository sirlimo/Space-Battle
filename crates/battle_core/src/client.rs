//! Player side: rebuilds the battle from the packets that arrive.

use std::collections::VecDeque;

use crate::bits::BitReader;
use crate::protocol::{AGE_BITS, ClientPacket, HISTORY, INPUT_COPIES, Own, widen};
use crate::sim::{Body, Class, Input};
use crate::state::{ID_BITS, MAX_SHIPS, NetState};
use crate::wrecks::Wreck;

#[derive(Clone, Copy)]
struct Received {
    seq: u32,
    tick: u32,
    state: NetState,
}

#[derive(Default)]
struct Known {
    /// Every state still usable as a reference, in order of arrival.
    history: VecDeque<Received>,
    latest: Option<(u32, NetState)>,
}

#[derive(Default)]
pub struct ClientView {
    /// Tick of the most recent packet.
    pub tick: u32,
    own: Option<Own>,
    ships: Vec<Known>,
    /// Of destroyed ships, oldest first.
    wrecks: Vec<Wreck>,
    newest_seq: Option<u32>,
    ack_bits: u32,
    /// Inputs the host has not confirmed yet, with their numbers.
    pending: VecDeque<(u32, Input)>,
    input_number: u32,
    recent: [Input; INPUT_COPIES],
}

/// Where the player's ship is once every input so far is counted.
#[derive(Clone, Copy, Debug)]
pub struct Predicted {
    pub tick: u32,
    pub body: Body,
}

impl ClientView {
    /// The last known state of a ship and the tick it dates from.
    pub fn known(&self, id: usize) -> Option<(u32, &NetState)> {
        self.ships.get(id)?.latest.as_ref().map(|(t, s)| (*t, s))
    }

    /// Best guess of a ship's state at `tick`.
    pub fn estimate(&self, id: usize, tick: u32) -> Option<NetState> {
        let (t, s) = self.known(id)?;
        Some(s.extrapolated(tick.saturating_sub(t)))
    }

    pub fn wrecks(&self) -> &[Wreck] {
        &self.wrecks
    }

    pub fn ship_slots(&self) -> usize {
        self.ships.len()
    }

    /// Returns None, and changes nothing, if the packet cannot be used.
    pub fn receive(&mut self, bytes: &[u8]) -> Option<()> {
        let r = &mut BitReader::new(bytes);
        let low = r.read(16)?;
        let seq = widen(low, self.newest_seq.unwrap_or(low));
        let tick = r.read(32)?;
        let own = Own::read(r, self.own.map(|o| o.brief).unwrap_or_default())?;
        let mut wrecks = Vec::new();
        while r.flag()? {
            wrecks.push(Wreck::read(r).filter(|w| w.born <= tick)?);
        }
        let mut updates: Vec<(usize, NetState)> = Vec::new();
        while r.flag()? {
            let id = r.read(ID_BITS)? as usize;
            let state = if r.flag()? {
                let base_seq = seq.checked_sub(r.read(AGE_BITS)?)?;
                let base = self.ships.get(id)?.history.iter().rev().find(|h| h.seq == base_seq)?;
                NetState::read(r, Some(&base.state.extrapolated(tick.checked_sub(base.tick)?)))?
            } else {
                NetState::read(r, None)?
            };
            updates.push((id, state));
        }

        let newest = self.newest_seq.unwrap_or(seq);
        if seq >= newest {
            let shift = seq - newest;
            self.ack_bits = self.ack_bits.checked_shl(shift).unwrap_or(0) | 1;
            self.newest_seq = Some(seq);
            self.tick = tick;
            self.own = Some(own);
            self.pending.retain(|p| p.0 > own.input_done);
        } else if newest - seq < 32 {
            self.ack_bits |= 1 << (newest - seq);
        }
        for w in wrecks {
            self.add_wreck(w);
        }
        // Another battle has begun since.
        if let Some(first) = self.own.map(|o| o.brief.first) {
            self.wrecks.retain(|w| w.serial.wrapping_sub(first[w.state.class as usize]) as i16 >= 0);
        }
        let now = self.tick;
        for class in [Class::Fighter, Class::Frigate] {
            let of = |w: &Wreck| w.state.class == class;
            if let Some(newest) = self.wrecks.iter().rev().find(|w| of(w)).map(|w| w.serial) {
                self.wrecks.retain(|w| !of(w) || !w.over(now, newest));
            }
        }
        for (id, state) in updates {
            debug_assert!(id < MAX_SHIPS);
            if id >= self.ships.len() {
                self.ships.resize_with(id + 1, Known::default);
            }
            let k = &mut self.ships[id];
            while k.history.front().is_some_and(|h| h.seq + 2 * HISTORY < seq) {
                k.history.pop_front();
            }
            k.history.push_back(Received { seq, tick, state });
            if k.latest.is_none_or(|(t, _)| t < tick) {
                k.latest = Some((tick, state));
            }
        }
        Some(())
    }

    /// Keeps those of each class in order, whatever order they arrive in.
    fn add_wreck(&mut self, new: Wreck) {
        let same = |w: &Wreck| w.state.class == new.state.class;
        if self.wrecks.iter().any(|w| same(w) && w.serial == new.serial) {
            return;
        }
        let later = |w: &Wreck| same(w) && (w.serial.wrapping_sub(new.serial) as i16) > 0;
        let at = self.wrecks.iter().position(later).unwrap_or(self.wrecks.len());
        self.wrecks.insert(at, new);
    }

    pub fn own(&self) -> Option<&Own> {
        self.own.as_ref()
    }

    /// Records the player's input for one tick.
    pub fn input(&mut self, input: Input) {
        self.input_number += 1;
        self.recent.rotate_right(1);
        self.recent[0] = input;
        self.pending.push_back((self.input_number, input));
        // About two seconds: past that, the connection is as good as lost.
        if self.pending.len() > 120 {
            self.pending.pop_front();
        }
    }

    /// Replays, from the last state confirmed by the host, the inputs it has
    /// not used yet.
    pub fn predict(&self) -> Option<Predicted> {
        let own = self.own?;
        let mut body = own.body;
        let class = self.known(own.ship as usize).map_or(Class::Fighter, |(_, s)| s.class);
        for (_, input) in &self.pending {
            if input.stand && class == Class::Frigate { body.drift() } else { body.fly(class, own.able, input) }
        }
        Some(Predicted { tick: self.tick + self.pending.len() as u32, body })
    }

    /// The packet to send to the host now.
    pub fn build(&self) -> Vec<u8> {
        ClientPacket {
            ack: self.newest_seq.unwrap_or(0) as u16,
            ack_bits: self.ack_bits,
            newest_input: self.input_number as u16,
            inputs: self.recent,
        }
        .encode()
    }
}

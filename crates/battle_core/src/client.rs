//! Player side: rebuilds the battle from the packets that arrive.

use std::collections::VecDeque;

use crate::bits::BitReader;
use crate::protocol::{AGE_BITS, ClientPacket, HISTORY, INPUT_COPIES, widen};
use crate::sim::Input;
use crate::state::{ID_BITS, MAX_SHIPS, NetState};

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
    pub ship: u16,
    /// Tick of the most recent packet.
    pub tick: u32,
    ships: Vec<Known>,
    newest_seq: Option<u32>,
    ack_bits: u32,
    out_seq: u16,
    inputs: [Input; INPUT_COPIES],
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

    pub fn ship_slots(&self) -> usize {
        self.ships.len()
    }

    /// Returns None, and changes nothing, if the packet cannot be used.
    pub fn receive(&mut self, bytes: &[u8]) -> Option<()> {
        let r = &mut BitReader::new(bytes);
        let low = r.read(16)?;
        let seq = widen(low, self.newest_seq.unwrap_or(low));
        let tick = r.read(32)?;
        let ship = r.read(ID_BITS)? as u16;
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
            self.ship = ship;
        } else if newest - seq < 32 {
            self.ack_bits |= 1 << (newest - seq);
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

    pub fn build(&mut self, input: Input) -> Vec<u8> {
        self.out_seq = self.out_seq.wrapping_add(1);
        self.inputs.rotate_right(1);
        self.inputs[0] = input;
        ClientPacket {
            seq: self.out_seq,
            ack: self.newest_seq.unwrap_or(0) as u16,
            ack_bits: self.ack_bits,
            inputs: self.inputs,
        }
        .encode()
    }
}

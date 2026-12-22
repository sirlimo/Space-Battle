//! Packet headers shared by both ends.

use crate::bits::{BitReader, BitWriter};
use crate::sim::Input;
use crate::state::ID_BITS;

/// States sent more than this many packets ago can no longer be a reference.
pub const HISTORY: u32 = 128;
pub const AGE_BITS: u32 = 7;

/// Inputs repeated in each client packet, so one lost packet costs nothing.
pub const INPUT_COPIES: usize = 3;

/// Restores a full sequence number from its low 16 bits and a nearby value.
pub fn widen(low: u32, near: u32) -> u32 {
    near.wrapping_add((low as u16).wrapping_sub(near as u16) as i16 as i32 as u32)
}

/// What a client sends: which packets it received, and its latest inputs.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientPacket {
    pub seq: u16,
    pub ack: u16,
    /// Bit n set: packet `ack - n` was received.
    pub ack_bits: u32,
    /// Latest first.
    pub inputs: [Input; INPUT_COPIES],
}

impl ClientPacket {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::default();
        w.write(self.seq as u32, 16);
        w.write(self.ack as u32, 16);
        w.write(self.ack_bits, 32);
        for i in &self.inputs {
            w.write(i.pitch as u8 as u32, 8);
            w.write(i.yaw as u8 as u32, 8);
            w.write(i.roll as u8 as u32, 8);
            w.write(i.throttle as u32, 8);
            w.flag(i.fire);
            w.write(i.target as u32, ID_BITS);
        }
        w.finish()
    }
    pub fn decode(bytes: &[u8]) -> Option<ClientPacket> {
        let r = &mut BitReader::new(bytes);
        let (seq, ack, ack_bits) = (r.read(16)? as u16, r.read(16)? as u16, r.read(32)?);
        let mut inputs = [Input::default(); INPUT_COPIES];
        for i in &mut inputs {
            *i = Input {
                pitch: r.read(8)? as u8 as i8,
                yaw: r.read(8)? as u8 as i8,
                roll: r.read(8)? as u8 as i8,
                throttle: r.read(8)? as u8,
                fire: r.flag()?,
                target: r.read(ID_BITS)? as u16,
            };
        }
        Some(ClientPacket { seq, ack, ack_bits, inputs })
    }
}

//! What Raziel takes by walking up to it: health, glyphs and their energy
//! (`docs/notes/player-health.md` §5b).

use crate::engine::frame::FrameState;
use crate::engine::live::LiveId;
use crate::engine::realm::{MORPH_DONE, Plane};
use crate::object;

const TUNING: usize = 0x1C;
const PHYSICAL: u16 = 0xB00B;
const PICKUP_FAMILY: u16 = 5;
/// The low byte of a glyph's amount are ability bits, counted from here.
const FIRST_GLYPH: u32 = 17;
const MOST_ENERGY: i64 = 52;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gift {
    /// `healthu`: a fifth of one more material bar. It is gone afterwards.
    Piece,
    /// `healthr`: a full bar. It stays.
    Fill,
    /// `saggot`: energy for the glyphs. He leaves it when he is full.
    Energy(i64),
    /// `gfire`: abilities, and room for that much more energy.
    Glyph { abilities: u32, room: i64 },
    /// `eaggotu`: room for more energy.
    Room(i64),
    /// `eaggotr`: all the energy he has room for. It stays.
    Recharge,
    /// `fkefrce`: it only goes away.
    Nothing,
}

/// What he has for the glyphs, and the most he can have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Energy {
    pub now: i64,
    pub most: i64,
}

impl Energy {
    /// More room, and all of it full.
    pub fn widen(&mut self, room: i64) {
        self.most = (self.most + room).min(MOST_ENERGY);
        self.now = self.most;
    }

    pub fn pay(&mut self, cost: i64) {
        self.now = (self.now - cost).max(0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pickup {
    pub gift: Gift,
    /// How near him it is taken.
    pub reach: i64,
}

impl Pickup {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        Self::read(object::object_view(bytes)?.0)
    }

    fn read(data: &[u8]) -> Option<Self> {
        let at = u32::from_le_bytes(data.get(TUNING..TUNING + 4)?.try_into().ok()?) as usize;
        let record = data.get(at..at.checked_add(16)?).filter(|_| at != 0)?;
        let word = |at: usize| u16::from_le_bytes([record[at], record[at + 1]]);
        if word(4) != PHYSICAL || word(2) != PICKUP_FAMILY {
            return None;
        }
        let gift = match word(8) {
            1 => Gift::Piece,
            2 => Gift::Energy(word(0xA).into()),
            3 => Gift::Glyph { abilities: u32::from(word(0xA) & 0xFF) << FIRST_GLYPH, room: i64::from(word(0xA) >> 8) },
            4 => Gift::Nothing,
            5 => Gift::Room(word(0xA).into()),
            6 => Gift::Fill,
            7 => Gift::Recharge,
            _ => return None,
        };
        Some(Self { gift, reach: i64::from(word(0xC)) })
    }
}

impl FrameState {
    /// He takes what lies within reach of his feet or his hips.
    pub(super) fn tick_pickups(&mut self) {
        let Some(feet) = self.player_position() else { return };
        if !self.can_take() {
            return;
        }
        let hips = std::array::from_fn(|axis| feet[axis] + self.sight_point()[axis]);
        let near = |at: [i32; 3], reach: i64| {
            [feet, hips].iter().any(|point: &[i32; 3]| {
                (0..3).map(|axis| i64::from(at[axis] - point[axis]).pow(2)).sum::<i64>() < reach.pow(2)
            })
        };
        let there = |id: LiveId| self.live().get(id).ok().filter(|object| object.visible).map(|object| object.position);
        let taken: Vec<_> = self
            .pickups()
            .filter(|&(id, pickup)| !self.cast().away(id) && there(id).is_some_and(|at| near(at, pickup.reach)))
            .collect();
        for (id, pickup) in taken {
            self.take_pickup(id, pickup.gift);
        }
    }

    fn take_pickup(&mut self, id: LiveId, gift: Gift) {
        let plane = self.realm().player_plane();
        let (energy, now) = (self.energy, self.ticks());
        let gone = match gift {
            Gift::Piece => {
                self.player_health.piece(plane);
                true
            }
            Gift::Fill => {
                self.player_health.fill(plane);
                false
            }
            Gift::Energy(amount) => {
                let room = self.energy.now < self.energy.most;
                if room {
                    self.energy.now = (self.energy.now + amount).min(self.energy.most);
                }
                room
            }
            Gift::Glyph { abilities, room } => {
                // One that he has gives him nothing more.
                if self.player_abilities & abilities == 0 {
                    self.player_abilities |= abilities;
                    self.energy.widen(room);
                }
                true
            }
            Gift::Room(room) => {
                self.energy.widen(room);
                true
            }
            Gift::Recharge => {
                self.energy.now = self.energy.most;
                false
            }
            Gift::Nothing => true,
        };
        if energy != self.energy && !matches!(gift, Gift::Glyph { .. }) || gift == Gift::Recharge {
            self.took_energy = Some(now);
        }
        if gone {
            self.forget_pickup(id);
        }
    }

    /// Not while the world changes, nor with no health to speak of.
    fn can_take(&self) -> bool {
        let least = match self.realm().player_plane() {
            Plane::Material => 100_100,
            Plane::Spectral => 100,
        };
        self.realm().morph_time() == MORPH_DONE && self.player_health.value() >= least
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_says_what_it_gives() {
        let object = |family: u16, kind: u16, amount: u16| {
            let mut data = vec![0u8; 0x40];
            data[TUNING] = 0x20;
            for (at, value) in [(0x22, family), (0x24, PHYSICAL), (0x28, kind), (0x2A, amount), (0x2C, 165)] {
                data[at..at + 2].copy_from_slice(&value.to_le_bytes());
            }
            Pickup::read(&data)
        };
        assert_eq!(object(5, 1, 1), Some(Pickup { gift: Gift::Piece, reach: 165 }));
        assert_eq!(object(5, 6, 1), Some(Pickup { gift: Gift::Fill, reach: 165 }));
        let glyph = |amount| object(5, 3, amount).map(|pickup| pickup.gift);
        assert_eq!(glyph(0x202), Some(Gift::Glyph { abilities: 1 << 18, room: 2 }), "force");
        assert_eq!(glyph(0xA40), Some(Gift::Glyph { abilities: 1 << 23, room: 10 }), "sunlight");
        assert_eq!(object(5, 8, 1), None);
        assert_eq!(object(3, 1, 1), None);
    }

    #[test]
    fn a_glyph_gives_an_ability_and_room_for_its_energy() {
        let mut frame = crate::engine::frame::tests::with_light();
        let mut take = |gift| {
            let at = frame.player_position().expect("him").map(|axis| axis as i16);
            frame.queue_spawn_monster("thing", None, at, [0; 3], None, None);
            frame.furnish_pickup(Some(Pickup { gift, reach: 150 }));
            for _ in 0..3 {
                frame.run_tick(crate::engine::clock::ObjectTick::step(0)).expect("a tick");
            }
            let left = frame.pickups().count();
            frame.pickups().map(|(id, _)| id).collect::<Vec<_>>().into_iter().for_each(|id| frame.forget_pickup(id));
            (frame.energy.now, frame.energy.most, left)
        };
        assert_eq!(take(Gift::Energy(1)), (0, 0, 0), "without a glyph there is none");
        let fire = Gift::Glyph { abilities: 1 << 22, room: 8 };
        assert_eq!(take(fire), (8, 8, 0));
        assert_eq!(take(Gift::Energy(1)), (8, 8, 1), "he has no room for it");
        assert_eq!(take(fire), (8, 8, 0), "a second one only goes away");
        assert_eq!(take(Gift::Room(50)), (52, 52, 0));
        assert_eq!(take(Gift::Recharge), (52, 52, 1), "it stays");
        assert_ne!(frame.player_view().abilities & 1 << 22, 0, "and the scripts know");
    }
}

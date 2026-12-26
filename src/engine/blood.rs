//! What a blow draws from the body it meets (`docs/notes/particles.md` §11).

use crate::engine::live::LiveId;
use crate::monster_moves::BurningBones;

/// The drops that each hand, a weapon and a monster's blow draw.
pub const HAND_DROPS: i32 = 0x20;
pub const WEAPON_DROPS: i32 = 0x32;
pub const PLAYER_DROPS: i32 = 0x40;
/// Those of a marker that goes in, of the world that kills, and of every
/// frame that a body bleeds.
pub const MARKER_DROPS: i32 = 0x10;
pub const WORLD_DROPS: i32 = 1;
pub const GUSH_DROPS: i32 = 4;

/// The blood of a body that is run through, how many drops burst out and for how
/// many frames they live, and for how many it runs then.
pub const THROUGH: [u8; 3] = [0xFF, 0, 0x18];
pub const BURST_DROPS: i32 = 63;
pub const BURST_LIVES: i32 = 22;
pub const RUNS: i32 = 0x50;

/// What comes out of a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blood {
    /// Most monsters.
    Red,
    /// The sluagh and the wraith.
    Green,
    /// Raziel.
    Blue,
    /// The bosses: the blow only flashes.
    Dry,
    /// A soul: nothing at all.
    Nothing,
}

impl Blood {
    /// By the flags of the monster's model.
    pub fn of(model_flags: u32) -> Self {
        match model_flags {
            0x4 => Self::Nothing,
            0x802 | 0x1002 => Self::Green,
            0x10002 | 0x10042 | 0x10082 | 0x10102 | 0x10202 => Self::Dry,
            _ => Self::Red,
        }
    }

    /// Its colour, how big the drops are and how they fall.
    pub fn drops(self) -> Option<([u8; 3], i32, [i32; 3])> {
        match self {
            Self::Red => Some(([0xD0, 0, 0x18], 16, [0, 0, -2])),
            Self::Green => Some(([0, 0x80, 0x30], 16, [0, 0, -2])),
            Self::Blue => Some(([0x10, 0x80, 0xFF], 8, [0; 3])),
            Self::Dry | Self::Nothing => None,
        }
    }

    /// Whether the blow also flashes.
    pub fn flashes(self) -> bool {
        !matches!(self, Self::Blue | Self::Nothing)
    }
}

/// How the blood of a wound comes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// This many drops, that go the way of what struck.
    Drops(i32),
    /// A weapon goes through: a burst that goes the way of the bone.
    Burst,
    /// It runs out of the bone for a while.
    Runs,
}

/// One blow that drew something: where, and how much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wound {
    /// What struck, and with which bone. The drops go the way it moves.
    pub by: LiveId,
    pub bone: usize,
    /// The place is a bone of the victim, so its moves do not count.
    pub still: bool,
    pub flow: Flow,
    pub blood: Blood,
    /// The body that it marks, and whether what strikes burns.
    pub on: Option<LiveId>,
    pub burns: bool,
}

/// What a monster loses in every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bleeding {
    /// Blood from this bone.
    Gush(usize, Blood),
    /// Blue sparks from any of its bones.
    Sparks,
    /// Flames and light: it burns.
    Fire(BurningBones),
    /// Steam from all its bones: water killed it.
    Steam,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_bleeds_its_own_colour() {
        assert_eq!([0x42, 0x2008, 0x802, 0x10002, 4].map(Blood::of), [Blood::Red, Blood::Red, Blood::Green, Blood::Dry, Blood::Nothing]);
        assert!(Blood::Dry.flashes() && Blood::Dry.drops().is_none());
        assert!(!Blood::Blue.flashes() && Blood::Blue.drops().is_some());
    }
}

//! The force bolt Raziel throws with his bare hands (`docs/notes/force.md`), and
//! the one of the Soul Reaver (`docs/notes/soul-reaver.md` §6).

use crate::engine::glows::Shape;
use crate::engine::monster_hurt::Blow;
use crate::engine::reaver;
use crate::engine::weapons::Missile;

/// The ability bit that lets him throw it.
pub const FORCE: u32 = 0x4;
/// The class of its throw record.
pub const CLASS: usize = 5;
pub const REAVER_CLASS: usize = 6;
/// Its sphere, which its place is the middle of.
const RADIUS: i32 = 107;
const REAVER_RADIUS: i32 = 105;
/// Its weapon record: damage, and how far and how long it pushes.
const DAMAGE: i64 = 0x1000;
const PUSH: [i64; 2] = [200, 4];

/// The row of the bolt of Rahab in the table of all, counted as the kinds of the
/// Soul Reaver are.
const RAHAB: u8 = 8;

/// Its light: a ring that faces the camera, bright along its rim. The inner
/// edge comes and goes, and at first it fades in.
const RIM: f32 = 120.0;
const WIDTH: f32 = 32.0;
const SWAY: f32 = 16.0;
const SWAY_FRAMES: f32 = 32.0;
const COMES_FRAMES: f32 = 32.0;
const COLOUR: f32 = 32.0;

/// One in the air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bolt {
    pub at: [i32; 3],
    pub missile: Missile,
    /// Ticks since it appeared in his hand, or left the Soul Reaver.
    pub age: u32,
    /// The kind of the Soul Reaver that threw it.
    pub kind: Option<u8>,
    /// What it takes from Raziel, when a monster threw it.
    pub foe: Option<i64>,
    /// Which of all that he threw.
    pub number: u32,
    /// Ticks since it met something: it ends where it is.
    pub over: Option<u32>,
}

/// How long its end takes, and that of one of the Soul Reaver.
const ENDS: u32 = 22;
const REAVER_ENDS: u32 = 40;

impl Bolt {
    /// One of Rahab, who throws it at a place.
    pub fn hostile(from: [i32; 3], at: [i32; 3], speed: i64, number: u32) -> Self {
        Self { at: from, missile: Missile::thrown(from, 0, Some(at), speed), age: 0, kind: Some(RAHAB), foe: Some(DAMAGE), number, over: None }
    }

    /// The sphere that meets things.
    pub fn radius(&self) -> i32 {
        if self.kind.is_some() { REAVER_RADIUS } else { RADIUS }
    }

    /// One tick of its end. Returns whether there is more.
    pub fn end(&mut self) -> bool {
        self.over = self.over.map(|ticks| ticks + 1);
        let ends = if self.kind.is_some() { REAVER_ENDS } else { ENDS };
        self.over.is_none_or(|ticks| ticks < ends)
    }

    /// Its blow on a monster, which is `spectral` or not.
    pub fn blow(&self, from: [i32; 3], spectral: bool) -> Blow {
        match self.kind {
            Some(kind) => Blow { from, damage: reaver::damage(kind, spectral), push_distance: 0, push_frames: 1, fire: kind == reaver::FIRE },
            None => blow(from),
        }
    }
}

fn blow(from: [i32; 3]) -> Blow {
    Blow { from, damage: DAMAGE, push_distance: PUSH[0], push_frames: PUSH[1], fire: false }
}

/// The light of one that is `age` ticks old.
pub fn halo(at: [f32; 3], age: u32) -> Shape {
    let frames = age as f32 / 2.0;
    let sway = SWAY * (frames / SWAY_FRAMES * std::f32::consts::TAU).sin();
    let light = (COLOUR * (frames / COMES_FRAMES).min(1.0)) as u8;
    Shape::Halo { at, radii: [RIM - WIDTH - sway, RIM], colour: [light; 3] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_light_fades_in_and_sways() {
        let of = |age| match halo([0.0; 3], age) {
            Shape::Halo { radii, colour, .. } => (radii[0].round(), radii[1], colour[0]),
            other => panic!("{other:?}"),
        };
        assert_eq!([of(0), of(16), of(32), of(48), of(64)], [(88.0, 120.0, 0), (72.0, 120.0, 8), (88.0, 120.0, 16), (104.0, 120.0, 24), (88.0, 120.0, 32)]);
    }
}

//! The heads of monsters follow whom they look at
//! (`docs/notes/monster-perception.md` §10).

use crate::engine::monster::MonsterBrain;
use crate::engine::perception::facing_toward;

/// How far to a side its head turns, of 4096.
const MOST: i64 = 0x31C;
/// How far it turns in a frame, of two ticks, and back with nothing to look at.
const TURNS: i64 = 0x111;
const RETURNS: i64 = 100;
/// The head does this part of it in percent, and the neck the rest.
const OF_HEAD: i64 = 70;
/// What it does as it looks at its enemy: it chases, stands, comes back, fights
/// and notices one.
const LOOKS: [i32; 6] = [1, 2, 5, 13, 24, 25];

/// Which way the head of a monster is turned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Head {
    /// From where it faces, positive to its left.
    turned: i64,
    /// The place that a script has it look at.
    place: Option<[i32; 3]>,
}

impl MonsterBrain {
    /// A script has it look at a place, or leaves it to itself.
    pub fn told_to_look(&mut self, place: Option<[i32; 3]>) {
        self.head.place = place;
    }

    /// What it looks at, when its enemy is at `foe`. One that a scene holds only looks
    /// where that says.
    fn looks_to(&self, foe: [i32; 3], free: bool) -> Option<[i32; 3]> {
        let own = || {
            if !free || !LOOKS.contains(&self.state()) {
                return None;
            }
            self.way_back().filter(|_| self.state() == 1).or(self.enemy().map(|_| foe))
        };
        self.head.place.or_else(own)
    }

    /// One tick of its head.
    pub fn turns_head(&mut self, position: [i32; 3], foe: [i32; 3], free: bool, tick: u64) {
        let half = |frame: i64| frame / 2 + frame % 2 * (tick % 2) as i64;
        let to = self.looks_to(foe, free).map(|to| {
            let off = (facing_toward(position, to) - self.facing() + 0x800).rem_euclid(0x1000) - 0x800;
            off.clamp(-MOST, MOST)
        });
        let (to, by) = to.map_or((0, half(RETURNS)), |to| (to, half(TURNS)));
        self.head.turned += (to - self.head.turned).clamp(-by, by);
    }

    /// The bones that turn with it, about z, and how much: the neck comes first, as the
    /// head hangs from it.
    pub(super) fn head_bends(&self) -> impl Iterator<Item = (usize, usize, i64)> + use<> {
        let (turned, [neck, head]) = (self.head.turned, self.setup.neck);
        let of_head = if neck == 0 || neck == head { turned } else { turned * OF_HEAD / 100 };
        [(neck, turned - of_head), (head, of_head)].into_iter().filter(move |(_, angle)| head != 0 && *angle != 0).map(|(bone, angle)| (bone, 2, angle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::monster::MonsterSetup;
    use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};

    fn monster(neck: [usize; 2]) -> MonsterBrain {
        let attributes = MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, false)])).expect("monster record");
        MonsterBrain::new(MonsterSetup { neck, ..MonsterSetup::new(&attributes, &[]).expect("setup") })
    }

    fn turn(brain: &mut MonsterBrain, ticks: std::ops::Range<u64>) -> i64 {
        ticks.for_each(|tick| brain.turns_head([0; 3], [0; 3], false, tick));
        brain.head.turned
    }

    #[test]
    fn a_head_follows_a_place_as_far_as_the_neck_lets_it() {
        // It faces along -y, and the place is straight to a side of it.
        let mut brain = monster([10, 18]);
        let yaw = facing_toward([0; 3], [900, 0, 0]);
        let side = if yaw == 0x400 { 1 } else { -1 };
        brain.told_to_look(Some([900, 0, 0]));
        assert_eq!(turn(&mut brain, 0..2), side * TURNS, "a frame");
        assert_eq!(turn(&mut brain, 2..20), side * MOST);
        let bends: Vec<_> = brain.head_bends().collect();
        assert_eq!(bends, [(10, 2, side * (MOST - MOST * 70 / 100)), (18, 2, side * (MOST * 70 / 100))]);
        brain.told_to_look(None);
        assert_eq!(turn(&mut brain, 20..22), side * (MOST - RETURNS));
        assert_eq!(turn(&mut brain, 22..60), 0);
        assert_eq!(brain.head_bends().count(), 0);
    }

    #[test]
    fn one_without_a_neck_turns_its_head_alone_and_one_without_a_head_nothing() {
        for (neck, bends) in [([2, 2], vec![(2, 2, -MOST)]), ([0, 0], Vec::new())] {
            let mut brain = monster(neck);
            brain.head.turned = -MOST;
            assert_eq!(brain.head_bends().collect::<Vec<_>>(), bends);
        }
    }
}

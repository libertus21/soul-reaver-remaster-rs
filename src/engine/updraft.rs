//! The columns of rising air (`updraft`) that carry Raziel up while he glides
//! (`docs/notes/player-physics.md` §5h).

use crate::engine::player_physics::{GLIDE_DESCENT, GLIDE_FORWARD, GLIDE_SLOW_FORWARD, GLIDE_SLOWS};
use crate::object;

const TUNING: usize = 0x1C;
const RECORD: usize = 0x14;
const PHYSICAL: u16 = 0xB00B;
const FAMILY: u16 = 4;
const LIFTS: u16 = 0x100;
/// The placed parameter that names the record.
const WHICH: u16 = 0x13;
/// What is left of the push after a frame, in 4096.
const KEEPS: i64 = 0xFFC;
/// The frames he takes to go back to the plain glide.
const SETTLES: i64 = 10;

/// One column: how hard it pushes, how wide and high it is, how much of the push
/// weakens toward the side rather than toward the top (of 4096), and the speed
/// at which it stops pushing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Updraft {
    push: i64,
    radius: i64,
    sideways: i64,
    fastest: i64,
    height: i64,
}

impl Updraft {
    /// Every record of a model, when it is such a column.
    pub fn all(bytes: &[u8]) -> Vec<Self> {
        object::object_view(bytes).map_or_else(Vec::new, |(data, _)| Self::records(data))
    }

    fn records(data: &[u8]) -> Vec<Self> {
        let Some(at) = data.get(TUNING..TUNING + 4).map(|at| u32::from_le_bytes([at[0], at[1], at[2], at[3]]) as usize) else { return Vec::new() };
        let records = data.get(at..).filter(|_| at != 0).unwrap_or_default().chunks_exact(RECORD);
        records
            .map_while(|record| {
                let word = |at: usize| u16::from_le_bytes([record[at], record[at + 1]]);
                let field = |at: usize| i64::from(word(at));
                (word(4) == PHYSICAL && word(2) == FAMILY && word(6) & LIFTS != 0).then(|| Self {
                    push: i64::from(word(8) as i16),
                    radius: field(10),
                    sideways: field(12),
                    fastest: field(14),
                    height: field(16),
                })
            })
            .collect()
    }

    /// The one a placed object is: its parameter picks the record.
    pub fn placed(all: &[Self], params: &[crate::level::InstanceParam]) -> Option<Self> {
        let which = params.iter().find(|param| param.command == WHICH).and_then(|param| param.args.first());
        all.get(usize::try_from(which.copied().unwrap_or(0)).ok()?).copied()
    }

    /// How hard it pushes at a place, from its foot. `None` outside.
    pub fn at(&self, from_foot: [i32; 3]) -> Option<Draft> {
        let [x, y, above] = from_foot.map(i64::from);
        let away = (x * x + y * y).isqrt();
        if away >= self.radius || above <= 0 || above >= self.height {
            return None;
        }
        let part = |value: i64| value / 4096;
        let by_height = part((4096 - (above << 12) / self.height) * self.push);
        let by_side = part((4096 - (away << 12) / self.radius) * self.push);
        let push = part(by_height * (4096 - self.sideways)) + part(by_side * self.sideways);
        Some(Draft { push, fastest: self.fastest })
    }
}

/// What a column does to him where he is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Draft {
    pub push: i64,
    fastest: i64,
}

/// What the rising air does to Raziel's fall and glide. Counted in the
/// original's frames, two ticks each.
#[derive(Debug, Clone, Default)]
pub struct Lift {
    second: bool,
    riding: bool,
    /// The sneak button slows the glide.
    slow: bool,
    push: i64,
    /// Back to the plain glide: a step of the vertical and the forward speed,
    /// and how many frames are left.
    settling: Option<([i64; 2], i64)>,
    forward: Option<i64>,
    pull: i64,
}

impl Lift {
    /// The forward speed of the glide.
    pub fn forward(&self) -> i64 {
        self.forward.unwrap_or(GLIDE_FORWARD)
    }

    /// The sneak button slows the glide, or no longer.
    pub fn slows(&mut self, slow: bool, velocity: i64) {
        if slow != self.slow && !self.riding {
            let wanted = if slow { GLIDE_SLOW_FORWARD } else { GLIDE_FORWARD };
            let steps = [GLIDE_DESCENT - velocity, wanted - self.forward()].map(|left| left / GLIDE_SLOWS);
            self.settling = Some((steps, GLIDE_SLOWS));
        }
        self.slow = slow;
    }

    /// One tick in the air: what it adds to his vertical acceleration.
    /// `velocity` is his vertical speed, `steers` whether the stick is held.
    pub fn tick(&mut self, draft: Option<Draft>, gliding: bool, steers: bool, velocity: i64) -> i64 {
        if !gliding {
            (self.riding, self.slow, self.settling, self.forward) = (false, false, None, None);
        }
        self.second = !self.second;
        if !self.second {
            return self.pull;
        }
        let wanted = if steers { GLIDE_FORWARD } else { 0 };
        match draft.filter(|_| gliding) {
            Some(draft) => {
                self.push = if velocity > draft.fastest { 0 } else { draft.push };
                (self.riding, self.forward) = (true, Some(wanted));
            }
            None if self.riding => {
                self.riding = false;
                let steps = [GLIDE_DESCENT - velocity, wanted - self.forward()].map(|left| left / SETTLES);
                self.settling = Some((steps, SETTLES));
            }
            None => {}
        }
        self.pull = self.push;
        self.push = self.push * KEEPS / 4096;
        if let Some(([vertical, forward], left)) = self.settling {
            self.pull += vertical;
            self.forward = Some(self.forward() + forward);
            self.settling = (left > 1).then_some(([vertical, forward], left - 1));
        }
        self.pull
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn column() -> Updraft {
        Updraft { push: 8, radius: 320, sideways: 0, fastest: 192, height: 1600 }
    }

    #[test]
    fn the_records_are_read_and_a_placed_one_picks_its_own() {
        let mut data = vec![0u8; 0x40 + 3 * RECORD];
        data[TUNING] = 0x40;
        for (index, words) in [[0, 4, 0xB00B, 0x100, 8, 2400, 2048, 192, 18880], [0, 4, 0xB00B, 0x100, 8, 320, 0, 192, 1600], [0, 6, 0xB00B, 0x100, 1, 1, 1, 1, 1]].iter().enumerate() {
            for (at, word) in words.iter().enumerate() {
                data[0x40 + index * RECORD + at * 2..][..2].copy_from_slice(&(*word as u16).to_le_bytes());
            }
        }
        let all = Updraft::records(&data);
        assert_eq!(all.len(), 2, "the third is something else");
        let param = |command, value| crate::level::InstanceParam { command, args: vec![value] };
        assert_eq!(Updraft::placed(&all, &[param(9, 0), param(WHICH, 1)]), Some(column()));
        assert_eq!(Updraft::placed(&all, &[]), Some(all[0]));
        assert_eq!(Updraft::placed(&all, &[param(WHICH, 5)]), None);
    }

    #[test]
    fn it_pushes_inside_the_column_and_less_toward_its_top_and_sides() {
        let push = |at| column().at(at).map(|draft| draft.push);
        assert_eq!([push([0, 0, 1]), push([319, 0, 800]), push([0, 0, 1599])], [Some(7), Some(4), Some(0)]);
        assert_eq!([push([320, 0, 800]), push([0, 0, 0]), push([0, 0, 1600])], [None; 3]);
        let wide = Updraft { sideways: 4096, ..column() };
        assert_eq!(wide.at([160, 0, 1500]).map(|draft| draft.push), Some(4));
    }

    #[test]
    fn the_sneak_button_slows_the_glide_in_four_frames() {
        let mut lift = Lift::default();
        let mut speeds = |slow: bool| {
            (0..5).map(|_| {
                lift.slows(slow, GLIDE_DESCENT);
                assert_eq!([0; 2].map(|_| lift.tick(None, true, true, GLIDE_DESCENT)), [0; 2], "he sinks as before");
                lift.forward()
            }).collect::<Vec<_>>()
        };
        assert_eq!((speeds(true), speeds(false)), (vec![45, 38, 31, 24, 24], vec![31, 38, 45, 52, 52]));
    }

    #[test]
    fn he_hangs_in_it_and_goes_back_to_the_glide_after() {
        let (mut lift, mut velocity) = (Lift::default(), GLIDE_DESCENT);
        let mut run = |lift: &mut Lift, draft, steers, ticks| {
            for _ in 0..ticks {
                velocity = crate::engine::player_physics::integrate(velocity, lift.tick(draft, true, steers, velocity)).1;
            }
            velocity
        };
        assert!(run(&mut lift, Some(Draft { push: 8, fastest: 192 }), false, 40) > 0, "it carries him up");
        assert_eq!(lift.forward(), 0, "without the stick he stays in it");
        // By the edge or the top the push is weak.
        run(&mut lift, Some(Draft { push: 3, fastest: 192 }), false, 2);
        let after = run(&mut lift, None, true, 40);
        assert!((GLIDE_DESCENT..0).contains(&after), "he sinks again: {after}");
        assert_eq!(lift.forward(), 50, "ten steps of a tenth, rounded down");
        lift.tick(None, false, true, -40);
        assert_eq!(lift.forward(), GLIDE_FORWARD);
        // The limit is looked at before the push, so the last one goes over it.
        let top = run(&mut lift, Some(Draft { push: 8, fastest: 192 }), true, 400);
        assert!((193..=200).contains(&top), "no faster than its limit: {top}");
    }
}

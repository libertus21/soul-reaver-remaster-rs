//! Running away, and the end of the creatures of the spectral realm
//! (`docs/notes/monster-combat.md` §8b): a `sluagh` without health runs until
//! Raziel sucks it in.

use crate::engine::collision::{Body, CollisionMesh};
use crate::engine::fading;
use crate::engine::glows::{Glow, FRAME};
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::{ahead, raised, RUN};
use crate::engine::monster_wander::WANDERING;
use crate::engine::perception::{self, Prey, Sensed};
use crate::engine::player_physics::TIME_MULT_PER_TICK as T;
use crate::engine::realm::Realm;
use crate::engine::soul::{his_side, integrate, pull, BOB, DRAWN, PLACED_JUICE, REACH};

pub const FLEEING: i32 = 19;
/// Behaviour: it runs from whoever comes near.
pub(super) const TIMID: u8 = 9;

/// The models of `sluagh` and `vwraith`.
pub(super) const SLUAGH: u32 = 0x802;
pub const WRAITH: u32 = 0x1002;
/// What he gets for a `vwraith`. A `sluagh` gives him as much as a soul.
const WRAITH_JUICE: i16 = 0x3000;
const GHOSTS: [u32; 2] = [SLUAGH, WRAITH];
/// The glow of a `sluagh` is this half as wide and high; that of a `vwraith`
/// goes between two bones.
const OVAL: [i32; 2] = [0x68, 0x70];
const BACK: [usize; 2] = [0x21, 0x1A];
/// The colour of that glow with a health of less than two, of two and so on, in
/// 4096ths, and of six or more.
const TINTS: [[u8; 3]; 6] = [[0x7C, 0, 0], [0x7C, 0x40, 0], [0x7C, 0x7C, 0], [0, 0x7C, 0], [0, 0x40, 0x40], [0, 0, 0x7C]];
/// A part of the colour rises this much in a frame.
const RISES: u8 = 4;
/// How transparent it is without health, of 4096, and the frames it takes.
const FAINT: i32 = 0x800;
const FAINTS_IN: i32 = 0x14;
/// The frames in which a monster appears.
const APPEARS_IN: i32 = 0x14;
/// With less health they run away.
const HURT_ENOUGH: i64 = 0x2000;
/// Its clips: shaking without health, and sucked in.
pub(super) const SHAKE: usize = 0x18;
const SUCKED: usize = 0x2D;
/// This near his mouth it plays that clip and is his when it ends.
const LAST_PULL: i64 = 0x500;
/// And no more than this over or under it.
const LEVEL: i64 = 200;
/// With a number under this, of 100, it leaves a maggot, and with one from this on
/// it is the second kind.
const LEAVES: i64 = 25;
const SECOND: i64 = 80;
/// Running, it turns to a way this far free of walls.
const WAY_FREE: i32 = 1000;
/// Its body gets at least part of this far that way.
const BODY_FITS: i32 = 200;

/// What a monster that runs, wanders or is sucked in remembers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ghost {
    /// Raziel's bone 15 while he sucks.
    mouth: Option<[i32; 3]>,
    /// Its speed toward it, in 1/4096 units per 1/30 s, and what is left of
    /// its last step.
    speed: Option<[i64; 3]>,
    carry: [i64; 3],
    /// Ticks since he sucks, and the frames since it last looked for a wall.
    drawn_for: u64,
    looked: u32,
    swallowed: bool,
    /// The colour of its glow, and how transparent it is.
    tint: Option<[u8; 3]>,
    faint: i32,
    /// It sucks a soul in.
    pub(super) eats: bool,
    /// It leaves a maggot now, `true` for the second kind, and has done it or not.
    leaves: Option<bool>,
    left: bool,
}

/// How it goes to him.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pull {
    Step([i32; 3]),
    Place([i32; 3]),
}

/// The glow that the record of a monster gives it, in no colour yet.
pub fn aura(data: &[u8], record: usize) -> Option<Glow> {
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    match word(record + 0x10)? {
        SLUAGH => Some(Glow::about(usize::from(*data.get(record + 0x19)?), OVAL)),
        WRAITH => {
            let own = word(record + 4)? as usize;
            let half = i16::from_le_bytes(data.get(own..own + 2)?.try_into().ok()?);
            Some(Glow::along(BACK, half.into()))
        }
        _ => None,
    }
}

/// The colour of the glow of a ghost with this much health.
fn tint(health: i64) -> [u8; 3] {
    TINTS[((health >> 12) - 1).clamp(0, 5) as usize]
}

/// A part of the colour a frame later: it falls at once and rises slowly.
fn toward(now: u8, goal: u8) -> u8 {
    if now > goal { now.saturating_sub((now - goal).max(RISES)) } else { now + (goal - now).min(RISES) }
}

impl MonsterBrain {
    /// Its glow and its transparency, a frame later.
    pub(super) fn haunt(&mut self) {
        if !self.ghostly() || self.clock() % 2 != 0 {
            return;
        }
        let (weak, goal) = (self.weak(), tint(self.health()));
        self.ghost.tint = (!weak).then(|| self.ghost.tint.map_or(goal, |now| [0, 1, 2].map(|part| toward(now[part], goal[part]))));
        let step = FAINT / FAINTS_IN;
        self.ghost.faint = (self.ghost.faint + if weak { step } else { -step }).clamp(0, FAINT);
    }

    /// Its glow now, and for how many milliseconds it has had it.
    pub fn aura(&self) -> Option<(Glow, i32)> {
        let glow = self.setup.moves.as_ref()?.aura.as_ref()?.tinted(self.ghost.tint?);
        Some((glow, (self.clock() / 2) as i32 * FRAME))
    }

    /// How transparent it is in its realm, 4096 for all.
    pub fn faint(&self) -> i32 {
        let melchiah = self.haze_of_melchiah().map_or(0, |[material, _]| material);
        melchiah.max(self.ghost.faint).max(self.fading.now()).max(self.ashes().unwrap_or(0)).clamp(0, fading::ALL)
    }

    /// The bosses that are in both realms, and how transparent they are in the
    /// material and in the spectral one.
    fn both_realms(&self) -> Option<[i32; 2]> {
        if self.is_dumah() {
            Some([0; 2])
        } else if self.zephon.is_some() {
            Some([self.peek.shows(), fading::ALL - self.peek.shows()])
        } else {
            self.haze_of_melchiah()
        }
    }

    /// How transparent it is in the world as it is now.
    pub fn haze(&self, realm: &Realm) -> i32 {
        match self.both_realms() {
            Some(_) if self.lifeless() => self.faint(),
            Some(both) => fading::both_realms(both, realm),
            None => fading::one_realm(self.faint(), self.setup.spectral, realm),
        }
    }

    /// The realm it is of, `true` for the spectral one. `None` for both.
    pub fn realm(&self) -> Option<bool> {
        self.both_realms().is_none().then_some(self.setup.spectral)
    }

    /// Born where he can see it, it appears bit by bit.
    pub fn appears(&mut self) {
        if self.both_realms().is_none() {
            self.fading.set(fading::ALL);
            self.fading.to(0, APPEARS_IN);
        }
    }

    /// A tick of how it fades, though it does nothing else.
    pub fn fades_on(&mut self, realm: &Realm, frame: bool) {
        if frame {
            self.fading.frame();
        }
        if self.zephon.is_some() {
            self.peek.tick(realm);
            self.zephon_sees(realm);
        }
    }

    /// One that Raziel devours instead of finishing it.
    pub(super) fn ghostly(&self) -> bool {
        GHOSTS.contains(&self.setup.model_flags)
    }

    /// A creature of the spectral realm without health: no blow reaches it,
    /// and he can suck it in.
    pub fn weak(&self) -> bool {
        self.ghostly() && self.reach() > 0 && self.health() == 0
    }

    /// `true` when it runs from an enemy that near.
    pub(super) fn scared(&self, distance: i64) -> bool {
        let near = distance < i64::from(self.setup.variant.close_range);
        near && !self.hunts_food() && (self.setup.behaviour == TIMID || self.flocks() && self.health() < HURT_ENOUGH && !self.has_company() || self.weak())
    }

    /// Where he sucks from in this tick, if he does.
    pub fn suck(&mut self, mouth: Option<[i32; 3]>) {
        self.ghost.mouth = mouth.filter(|_| self.weak());
    }

    /// It is his.
    pub fn swallowed(&self) -> bool {
        self.ghost.swallowed
    }

    /// What he gets for it.
    pub fn juice(&self) -> i16 {
        if self.flies() { WRAITH_JUICE } else { PLACED_JUICE }
    }

    /// It dies, loses its last health or its soul: one time in four it leaves a maggot.
    pub(super) fn leaves_maggot(&mut self) {
        if self.fight.roll < LEAVES {
            self.ghost.leaves = Some(self.fight.random() % 100 >= SECOND);
        }
    }

    /// The entry of state 16 of a ghost: only the first time.
    pub(super) fn ghost_falls(&mut self) {
        if self.ghostly() && !std::mem::replace(&mut self.ghost.left, true) {
            self.leaves_maggot();
        }
    }

    /// The maggot that it leaves now, `true` for the second kind, and how high over its feet.
    pub fn takes_maggot(&mut self) -> Option<(bool, i32)> {
        let pelvis = self.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
        self.ghost.leaves.take().map(|second| (second, pelvis))
    }

    /// State 10: the step that takes it to his mouth, in height too if it flies. `None`
    /// when he does not suck it in.
    pub(super) fn drawn(&mut self, position: [i32; 3], walls: &CollisionMesh) -> Option<Pull> {
        let flies = self.flies();
        let delta = self.ghost.mouth.map(|mouth| [0, 1, 2].map(|axis| if axis < 2 || flies { i64::from(mouth[axis] - position[axis]) } else { 0 }));
        let distance = delta.map(|delta| delta.iter().map(|part| (part * part) as f64).sum::<f64>().sqrt() as i64);
        let Some((delta, distance)) = delta.zip(distance.filter(|&distance| distance < REACH)) else {
            (self.ghost.drawn_for, self.ghost.looked) = (0, 0);
            if self.ghost.speed.take().is_some() {
                self.switch(FLEEING);
                self.run_pending_entry();
            }
            return None;
        };
        let mut speed = self.ghost.speed.unwrap_or_default();
        let mut step = [0; 3];
        let last = self.action(SUCKED).filter(|_| distance <= LAST_PULL && delta[2].abs() < LEVEL);
        if let Some(anim) = last {
            let playing = self.fight.play.filter(|play| play.anim() == anim);
            if playing.is_none() && distance > 50 {
                self.play_action(SUCKED, false);
            }
            let clip = self.setup.moves.as_ref().and_then(|moves| moves.clip(anim));
            let left = self.fight.play.zip(clip).map_or(0, |(play, clip)| ((clip.duration() - play.time()) << 12) / (clip.speed * 100).max(1));
            if playing.is_some_and(|play| play.ended) || playing.is_none() && distance <= 50 || left <= 0 {
                self.ghost.swallowed = true;
                return Some(Pull::Step([0; 3]));
            }
            // It arrives when the clip ends, looking at him.
            speed = delta.map(|part| (part << 12) / left);
            step = speed.map(|part| part * T / 4096);
            self.face(perception::facing_toward(position, [position[0] + delta[0] as i32, position[1] + delta[1] as i32, position[2]]));
        } else {
            // What flies goes up and down on the way.
            let bob = if !flies { 0 } else if self.ghost.drawn_for / 2 & 31 < 16 { BOB } else { -BOB };
            for axis in 0..3 {
                let accel = pull(delta[axis], speed[axis] >> 12, distance) + if axis == 2 { bob } else { 0 };
                step[axis] = integrate(&mut speed[axis], accel, DRAWN[axis]);
            }
        }
        self.ghost.speed = Some(speed);
        self.ghost.drawn_for += 1;
        let frame = self.ghost.drawn_for % 2 == 0;
        // What walks is looked for at the height of its bone 1, not at its feet.
        let hip = self.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
        let him = self.ghost.mouth.map(|mouth| if flies { mouth } else { [mouth[0], mouth[1], position[2] + hip] });
        let own = [position[0], position[1], position[2] + hip];
        if let Some([x, y, z]) = his_side(&mut self.ghost.looked, frame, him, own, speed, walls) {
            return Some(Pull::Place([x, y, if flies { z - hip } else { position[2] }]));
        }
        Some(Pull::Step([0, 1, 2].map(|axis| {
            let total = self.ghost.carry[axis] + step[axis];
            self.ghost.carry[axis] = total & 0xfff;
            (total >> 12) as i32
        })))
    }

    /// The entry of state 19.
    pub(super) fn start_running(&mut self) {
        if !self.play_action(RUN, true) {
            self.stand();
        }
    }

    /// State 19: away from the enemy, and from walls, until he is far.
    pub(super) fn flee(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, allowed: bool, walls: &CollisionMesh) {
        if self.cowers(position, prey, enemy) {
            return;
        }
        let Some(record) = enemy else {
            self.setup.behaviour = self.setup.initial_behaviour;
            return self.switch(2);
        };
        // One of its kind is nearer than the enemy: they go for him.
        if self.flocks() && self.ally.is_some_and(|ally| ally.distance < record.distance) && !self.weak() {
            return self.switch(1);
        }
        if record.distance > i64::from(self.setup.variant.close_range) {
            return self.switch(WANDERING);
        }
        if !allowed {
            return self.switch(1);
        }
        let away = perception::facing_toward(position, prey.position) + 0x800;
        // The line may pass where its body does not (ours).
        let body = self.setup.moves.as_ref().and_then(|moves| Body::of(&moves.body)).unwrap_or_default();
        let fits = |angle: i64| {
            let goal = ahead(position, angle, BODY_FITS);
            let to = walls.sweep(position, [goal[0] - position[0], goal[1] - position[1], 0], body);
            f64::from(to[0] - goal[0]).hypot(f64::from(to[1] - goal[1])) < f64::from(BODY_FITS) * 0.75
        };
        let free = |angle: i64| walls.line_clear(raised(position), raised(ahead(position, angle, WAY_FREE))) && fits(angle);
        let ways = [0, 1, -1, 2, -2, 3, -3, 4].map(|eighths| away + eighths * 0x200);
        let way = ways.into_iter().find(|&angle| free(angle)).unwrap_or(away);
        let rate = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index)).map_or(0, |variant| variant.flee_turn);
        self.turn_at(position, ahead(position, way, WAY_FREE), rate.into());
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::engine::monster_hurt::{tests::wounded, Blow, DYING};

    pub(in crate::engine) fn prey(y: i32) -> Prey {
        Prey { position: [0, y, 0], sight_point: [0, y, 317], silent: false, moving: false, attacking: false, facing: 0x800, body: None, guard: Default::default() }
    }

    fn run(brain: &mut MonsterBrain, at: &mut [i32; 3], prey: &Prey, ticks: usize) {
        let walls = CollisionMesh::default();
        for _ in 0..ticks {
            brain.refresh_senses(*at, prey, &walls);
            let act = brain.think(*at, prey, None, &walls);
            (at[0], at[1]) = (at[0] + act.step[0], at[1] + act.step[1]);
        }
    }

    fn beaten() -> (MonsterBrain, [i32; 3]) {
        let mut brain = wounded(0x802);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].flee_turn = 240;
        moves.variants[0].enums[SUCKED] = 1;
        let blow = Blow { from: [0, -400, 0], damage: 0x2000, push_distance: 0, push_frames: 0, fire: false };
        assert!(brain.take_blow([0; 3], blow));
        (brain, [0; 3])
    }

    #[test]
    fn without_health_a_sluagh_runs_from_him_and_does_not_recover() {
        let (mut brain, mut at) = beaten();
        assert_eq!(brain.state(), DYING);
        assert!(brain.weak() && !brain.fades(), "it is not dead");
        run(&mut brain, &mut at, &prey(-400), 60);
        assert_eq!(brain.state(), FLEEING);
        run(&mut brain, &mut at, &prey(-400), 60);
        let from = at;
        run(&mut brain, &mut at, &prey(-400), 100);
        assert!(at[1] > from[1] + 500, "away from him: {from:?} {at:?}");
        assert!(brain.weak(), "it does not heal");
        let blow = Blow { from: [0; 3], damage: 0x2000, push_distance: 0, push_frames: 0, fire: false };
        assert!(!brain.take_blow(at, blow), "no blow reaches it");
    }

    #[test]
    fn its_glow_follows_its_health_and_goes_with_it() {
        let tints = [0, 0x1000, 0x1FFF, 0x2000, 0x3000, 0x4000, 0x5000, 0x6000, 0x9000].map(|health| TINTS.iter().position(|&one| one == tint(health)).unwrap());
        assert_eq!(tints, [0, 0, 0, 1, 2, 3, 4, 5, 5]);
        assert_eq!((toward(0x7C, 0), toward(2, 0), toward(0, 0x7C), toward(0x7B, 0x7C)), (0, 0, 4, 0x7C));
        let mut brain = wounded(0x802);
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).aura = Some(Glow::about(3, OVAL));
        let mut at = [0; 3];
        run(&mut brain, &mut at, &prey(-9000), 2);
        assert_eq!(brain.aura().map(|(glow, _)| glow), Some(Glow::about(3, OVAL).tinted(tint(0x2000))));
        assert_eq!(brain.faint(), 0);
        let blow = Blow { from: [0, -400, 0], damage: 0x2000, push_distance: 0, push_frames: 0, fire: false };
        assert!(brain.take_blow(at, blow));
        run(&mut brain, &mut at, &prey(-9000), 20);
        assert_eq!((brain.aura(), brain.faint()), (None, 10 * 0x66));
        run(&mut brain, &mut at, &prey(-9000), 40);
        assert_eq!(brain.faint(), 0x800, "half of it");
    }

    #[test]
    fn the_glow_of_a_wraith_is_as_wide_as_its_own_data_says() {
        let mut data = vec![0; 0x40];
        (data[4], data[0x10], data[0x19]) = (0x30, 2, 0x17);
        (data[0x11], data[0x30]) = (0x10, 0x46);
        assert_eq!(aura(&data, 0), Some(Glow::along([0x1A, 0x21], 0x46)));
        data[0x11] = 8;
        assert_eq!(aura(&data, 0), Some(Glow::about(0x17, OVAL)));
        data[0x11] = 4;
        assert_eq!(aura(&data, 0), None);
    }

    #[test]
    fn he_sucks_in_a_weak_one_and_no_other() {
        let mut brain = wounded(0x802);
        brain.suck(Some([0, -900, 300]));
        assert_eq!(brain.drawn([0; 3], &CollisionMesh::default()), None, "it has health");
        let (mut brain, mut at) = beaten();
        let taken = (0..600).find(|_| {
            brain.suck(Some([0, -2500, 300]));
            run(&mut brain, &mut at, &prey(-2500), 1);
            brain.swallowed()
        });
        assert!(taken.is_some_and(|ticks| ticks > 30), "it takes a while: {taken:?} {at:?}");
        assert!((-2500 - at[1]).abs() < 400, "its clip here is only two frames: {at:?}");
    }

    #[test]
    fn a_wraith_comes_to_his_mouth_in_height_too_and_is_worth_more() {
        let ends = [0x802, WRAITH].map(|kind| {
            let mut brain = wounded(kind);
            let blow = Blow { from: [0, -400, 0], damage: 0x2000, push_distance: 0, push_frames: 0, fire: false };
            assert!(brain.take_blow([0; 3], blow));
            let mut at = [0, 0, 4000];
            // Longer than it takes to go up and down once.
            for _ in 0..72 {
                brain.suck(Some([0, -4500, 300]));
                let Some(Pull::Step(step)) = brain.drawn(at, &CollisionMesh::default()) else { panic!("it is weak") };
                at = [0, 1, 2].map(|axis| at[axis] + step[axis]);
            }
            assert!(at[1] < 0, "toward him: {at:?}");
            (at[2], brain.juice())
        });
        assert_eq!(ends[0], (4000, 0x2000), "a sluagh stays at its height");
        assert!((3000..3950).contains(&ends[1].0) && ends[1].1 == 0x3000, "{ends:?}");
    }

    #[test]
    fn let_go_it_runs_again() {
        let (mut brain, mut at) = beaten();
        brain.suck(Some([0, -3000, 300]));
        run(&mut brain, &mut at, &prey(-3000), 20);
        assert!(at[1] < 0, "toward him: {at:?}");
        brain.suck(None);
        run(&mut brain, &mut at, &prey(-3000), 1);
        assert_eq!(brain.state(), FLEEING);
    }

    #[test]
    fn when_it_has_lost_him_it_is_as_it_was_placed() {
        let mut brain = wounded(10);
        brain.setup.initial_behaviour = 2;
        brain.switch(FLEEING);
        brain.run_pending_entry();
        brain.setup.behaviour = TIMID;
        brain.think([0; 3], &prey(-90_000), None, &CollisionMesh::default());
        assert_eq!((brain.state(), brain.setup.behaviour), (2, 2));
    }

    #[test]
    fn far_from_him_it_wanders() {
        let (mut brain, mut at) = beaten();
        run(&mut brain, &mut at, &prey(-400), 60);
        brain.switch(WANDERING);
        run(&mut brain, &mut at, &prey(-400), 1);
        assert_eq!(brain.state(), FLEEING, "he is near");
    }
}

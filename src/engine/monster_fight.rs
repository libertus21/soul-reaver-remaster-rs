//! How a monster chases and attacks (`docs/notes/monster-combat.md`): states 1,
//! 6 and 13 of [`MonsterBrain`], and the clip whose root travel moves it.

use std::sync::Arc;

use crate::engine::collision::CollisionMesh;
use crate::engine::drinking::DRINKING;
use crate::engine::monster::{CRAWLER, Duty, MonsterBrain, SWIMMER};
use crate::engine::flame_thrower::FIRING;
use crate::engine::monster_ghost::FLEEING;
use crate::engine::planner::{Around, Lead, Planner, Underfoot};
use crate::engine::perception::{self, Prey, SEEN, Sensed};
use crate::engine::player_health::approx_distance;
use crate::engine::player_physics::TIME_MULT_PER_TICK;
use crate::monster_moves::{MonsterAttack, MonsterClip, MonsterMoves};

/// Bits of [`MonsterBrain::doing`]: what the enemy is doing, the index of each
/// chance entry.
pub const MOVING: u16 = 1 << 0;
pub const BACK_TURNED: u16 = 1 << 1;
pub const GAVE_UP: u16 = 1 << 2;
pub const IN_REACH: u16 = 1 << 3;
pub const IDLE: u16 = 1 << 4;
pub const RUNNING_ATTACK: u16 = 1 << 5;
pub const JUST_MISSED: u16 = 1 << 9;
pub const HIT_ME: u16 = 1 << 10;
pub const ATTACK: u16 = 1 << 11;
/// What a new attack of the player makes it forget (`6` and `7` are grabs).
const BEFORE_ATTACK: u16 = GAVE_UP | RUNNING_ATTACK | 1 << 6 | 1 << 7;
/// What every refresh measures again; the rest stays until it is used up.
const MEASURED: u16 = MOVING | BACK_TURNED | IN_REACH | IDLE;
/// Standing still this long, in ticks (4950 ms), counts as [`IDLE`].
const IDLE_TICKS: u64 = 297;

/// An attack is thrown within this distance of its own.
const DISTANCE_MARGIN: i64 = 150;
/// The player's height must be within this of the attack's.
const HEIGHT_MARGIN: i64 = 100;
/// The player counts as facing the monster within this angle (60°).
const FACING_HALF_CONE: i64 = 0x2AA;
/// How far the monster feels for walls around it, and the room a step needs.
const FEELER_LENGTH: i32 = 0x500;
const FEELER_HEIGHT: i32 = 100;
const STEP_ROOM: i32 = 750;
/// The ground a step needs: not higher and not deeper than this.
pub(super) const STEP_UP: i32 = 200;
const STEP_DOWN: i32 = 400;

/// How near is there, when a scene sends it.
pub(super) const ARRIVED: i64 = 300;

pub(super) const WALK: usize = 2;
pub(super) const RUN: usize = 3;
const STEP_AHEAD: usize = 6;
const STEP_BACK: usize = 7;
const STEP_LEFT: usize = 8;
const STEP_RIGHT: usize = 9;
const ALERT: usize = 0x1D;
const DODGE: [usize; 2] = [0x28, 0x29];

/// What one tick of a monster does to the world.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MonsterAct {
    /// The step its clip takes, in world units.
    pub step: [i32; 2],
    /// Damage it deals to the player.
    pub damage: Option<i64>,
    /// How high the flames are that reach the player, and their damage.
    pub scorches: Option<(i32, i64)>,
    /// The light of Kain holds him: what he loses, without reeling.
    pub burns_him: Option<i64>,
    /// How many ticks the player cannot do anything from now on.
    pub holds: Option<u64>,
    /// Where it is at once.
    pub place: Option<[i32; 3]>,
    /// A wall is between it and him who sucks it in: it is put on his side.
    pub put: Option<[i32; 3]>,
    /// Where it swims to.
    pub swims: Option<[i32; 3]>,
    /// A bolt, an arrow or a knife that it throws.
    pub shot: Option<Shot>,
    /// It takes another knife.
    pub draws: bool,
    /// What it drains from him in a frame, `0x1000` for as much as he loses by himself.
    pub drains: Option<i64>,
    /// What Raziel sucks out of it.
    pub gives: Option<crate::engine::monster_sip::Draught>,
    /// The ground shakes.
    pub shakes: bool,
    /// How much higher it is: of one that flies.
    pub rises: i32,
    /// It sucks in the soul that is its enemy.
    pub eats: bool,
}

/// A bolt of a monster: where it leaves, what it flies at and how far in a frame
/// of 1/30 s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub from: [i32; 3],
    pub at: [i32; 3],
    pub speed: i64,
    pub what: crate::engine::thrown::Missile,
}

/// The clip a monster is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Play {
    /// The animation record.
    pub anim: usize,
    pub looping: bool,
    /// It has run to its end (once, for a looping clip).
    pub ended: bool,
    /// Blend-in and clip time in 1/4096 time units.
    blend: i64,
    time: i64,
    /// Which of this monster's clips it is, counted from 1, and its ticks.
    serial: u64,
    ticks: u64,
}

/// The clip a fighting monster shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    /// The animation record.
    pub anim: usize,
    pub looping: bool,
    /// Different for every clip it starts, also when the record repeats.
    pub serial: u64,
    /// Ticks since it started.
    pub ticks: u64,
}

impl Play {
    pub(super) fn new(anim: usize, clip: &MonsterClip, looping: bool, serial: u64) -> Self {
        let blend = (clip.blend * 100) << 12;
        let time = clip.start.min(clip.duration()) << 12;
        Self { anim, looping, ended: false, blend, time, serial, ticks: 0 }
    }

    /// Whole time units played.
    pub(super) fn time(&self) -> i64 {
        self.time >> 12
    }

    pub(super) fn anim(&self) -> usize {
        self.anim
    }

    pub(super) fn serial(&self) -> u64 {
        self.serial
    }

    /// Whether it has ended, or gone round once more, since the last call.
    pub(super) fn laps(&mut self) -> bool {
        std::mem::take(&mut self.ended)
    }

    /// One tick: the root's travel in the model's frame.
    pub(super) fn advance(&mut self, clip: &MonsterClip) -> [i32; 3] {
        self.ticks += 1;
        let mut passed = clip.speed * 100 * TIME_MULT_PER_TICK >> 12;
        // The clip waits while the old pose blends into it.
        let blended = passed.min(self.blend);
        self.blend -= blended;
        passed -= blended;
        let end = clip.duration() << 12;
        let before = clip.root_at(self.time());
        self.time += passed;
        let mut gained = [0; 3];
        if self.time >= end {
            self.ended = true;
            if self.looping && end > 0 {
                self.time %= end;
                gained = clip.root_at(clip.duration());
            } else {
                self.time = end;
            }
        }
        let after = clip.root_at(self.time());
        [0, 1, 2].map(|axis| gained[axis] + after[axis] - before[axis])
    }
}

/// The fight's own memory, reset by every state entry where the original does.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Fight {
    /// When its attack began.
    pub(super) began: u64,
    pub play: Option<Play>,
    /// Clips started so far.
    plays: u64,
    /// What the enemy is doing.
    pub doing: u16,
    /// The number from 0 to 99 the chances are compared with.
    pub roll: i64,
    /// The chosen attack and the clip of its chain.
    pub attack: Option<usize>,
    pub(super) chain_step: usize,
    /// The attack can still hit.
    hitting: bool,
    /// What has a weapon strikes only with the one in the hand of its attack: the
    /// spheres of it, from that hand.
    pub(super) weapon: Option<Vec<([i32; 3], i32)>>,
    landed: bool,
    /// A repositioning step or a dodge is playing.
    stepping: bool,
    dodging: bool,
    /// The side it last circled to.
    side: usize,
    idle_ticks: u64,
    /// The player was attacking at the last refresh.
    threatened: bool,
    seed: u32,
    /// What is left of the last step, in 1/4096 units.
    carry: [i64; 2],
    /// What its clip moved it in this tick, in its own frame.
    pub(super) stepped: [i32; 3],
}

impl Fight {
    pub fn new(seed: u32) -> Self {
        Self { side: STEP_LEFT, seed, ..Self::default() }
    }

    /// The C library's generator.
    pub(super) fn random(&mut self) -> i64 {
        self.seed = self.seed.wrapping_mul(214_013).wrapping_add(2_531_011);
        i64::from(self.seed >> 16 & 0x7fff)
    }

    /// A new number every second.
    pub fn tick_roll(&mut self, clock: u64) {
        if clock % 60 == 1 {
            self.roll = self.random() % 100;
        }
    }

    /// The sense refresh: what the player is doing now.
    pub fn watch(&mut self, position: [i32; 3], prey: &Prey, distance: i64, reach: i64) {
        let mut doing = self.doing & !MEASURED;
        for (bit, holds) in [
            (MOVING, prey.moving),
            (BACK_TURNED, angle_off(position, prey) > 0x400),
            (IN_REACH, distance < reach),
            (IDLE, self.idle_ticks >= IDLE_TICKS),
        ] {
            doing |= if holds { bit } else { 0 };
        }
        self.doing = doing;
    }

    /// The sense refresh of the player's attacks: one starts close by and
    /// aimed at it, or ends. `seen` is whether it sees him.
    pub fn watch_attack(&mut self, position: [i32; 3], prey: &Prey, distance: i64, threat: [i16; 2], seen: bool) {
        if prey.attacking == self.threatened {
            return;
        }
        self.threatened = prey.attacking;
        if prey.attacking {
            self.doing &= !BEFORE_ATTACK;
            let off = (perception::facing_toward(prey.position, position) + 0x200 - prey.facing) & 0xfff;
            if distance < i64::from(threat[usize::from(prey.moving)]) && off < 0x800 {
                self.doing |= ATTACK | if prey.moving { RUNNING_ATTACK } else { 0 };
            }
        } else {
            self.doing &= !(ATTACK | RUNNING_ATTACK);
            if seen && self.doing & HIT_ME == 0 {
                self.doing |= GAVE_UP;
            }
        }
    }

    /// Another one is its enemy now.
    pub(super) fn forgets(&mut self) {
        (self.doing, self.threatened, self.idle_ticks) = (0, false, 0);
    }

    pub(super) fn is_open(&self) -> bool {
        self.hitting && !self.landed
    }

    pub(super) fn lands(&mut self) {
        (self.hitting, self.landed) = (false, true);
    }

    pub(super) fn was_hit(&mut self) {
        self.doing |= HIT_ME;
    }
}

/// How far the player's facing is from the monster.
pub(super) fn angle_off(position: [i32; 3], prey: &Prey) -> i64 {
    let off = (perception::facing_toward(prey.position, position) - prey.facing) & 0xfff;
    off.min(0x1000 - off)
}

/// The percent chance of something given what the enemy is doing.
pub fn chance(doing: u16, table: &[i8; 12]) -> i64 {
    let (mut miss, mut scale) = (100, 100);
    for (bit, &percent) in table.iter().enumerate() {
        let percent = i64::from(percent);
        if doing & 1 << bit == 0 {
            continue;
        }
        if percent < 0 {
            scale = (percent + 100) * scale / 100;
        } else {
            miss = (100 - percent) * miss / 100;
        }
    }
    (100 - miss) * scale / 100
}

/// The point `distance` away in the direction `angle`.
pub fn ahead(position: [i32; 3], angle: i64, distance: i32) -> [i32; 3] {
    perception::body_point(position, [0, -distance, 0], angle)
}

pub(super) fn raised(point: [i32; 3]) -> [i32; 3] {
    [point[0], point[1], point[2].saturating_add(FEELER_HEIGHT)]
}

pub(super) fn distance(from: [i32; 3], to: [i32; 3]) -> i64 {
    [0, 1, 2].map(|axis| i64::from(to[axis] - from[axis]).pow(2)).iter().sum::<i64>().isqrt()
}

fn flat_distance(from: [i32; 3], to: [i32; 3]) -> i64 {
    approx_distance(i64::from(to[0]) - i64::from(from[0]), i64::from(to[1]) - i64::from(from[1]))
}

impl MonsterBrain {
    fn moves(&self) -> Option<Arc<MonsterMoves>> {
        self.setup.moves.clone()
    }

    /// Start the clip of an action. `false` without one.
    pub(super) fn play_action(&mut self, number: usize, looping: bool) -> bool {
        self.play(self.action(number), looping)
    }

    /// How near the player's attacks worry it, standing and running.
    pub(super) fn threat(&self) -> [i16; 2] {
        let variant = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index));
        variant.and_then(|variant| variant.combat.as_ref()).map_or([0; 2], |combat| combat.threat)
    }

    /// The combat reach, or `0` without a combat block.
    pub fn reach(&self) -> i64 {
        let moves = self.setup.moves.as_ref();
        let combat = moves.and_then(|moves| moves.variants.get(self.setup.variant_index)?.combat.as_ref());
        combat.map_or(0, |combat| i64::from(combat.reach))
    }

    /// The animation record of an action.
    pub(super) fn action(&self, number: usize) -> Option<usize> {
        let variant = self.setup.moves.as_ref()?.variants.get(self.setup.variant_index)?;
        usize::try_from(*variant.enums.get(number)?).ok()
    }

    pub(super) fn play(&mut self, anim: Option<usize>, looping: bool) -> bool {
        let moves = self.moves();
        let started = anim.zip(moves).and_then(|(anim, moves)| Some(Play::new(anim, moves.clip(anim)?, looping, self.fight.plays + 1)));
        if started.is_some() {
            self.fight.play = started;
            self.fight.plays += 1;
        }
        started.is_some()
    }

    /// Advance the clip and turn its root travel into a world step.
    pub(super) fn advance_clip(&mut self, prey: &Prey) -> [i32; 2] {
        self.fight.tick_roll(self.clock());
        self.fight.idle_ticks = if prey.moving { 0 } else { self.fight.idle_ticks + 1 };
        let facing = self.facing();
        let Some((play, moves)) = self.fight.play.as_mut().zip(self.setup.moves.as_ref()) else {
            return [0; 2];
        };
        let Some(clip) = moves.clip(play.anim) else { return [0; 2] };
        self.fight.stepped = play.advance(clip);
        let step = perception::turned(self.fight.stepped, facing);
        [0, 1].map(|axis| {
            let total = self.fight.carry[axis] + step[axis];
            self.fight.carry[axis] = total.rem_euclid(0x1000);
            total.div_euclid(0x1000) as i32
        })
    }

    /// The clip its state plays, or `None` when it stands idle.
    pub fn shown(&self) -> Option<Shown> {
        let play = self.fight.play?;
        Some(Shown { anim: play.anim, looping: play.looping, serial: play.serial, ticks: play.ticks })
    }

    /// The number of its clip, among all of its file, and the frame it is at.
    pub fn clip_played(&self) -> Option<[i32; 2]> {
        let play = self.fight.play?;
        let clip = (*self.setup.moves.as_ref()?.numbers.get(play.anim)?)?;
        Some([clip as i32, (play.time() / 100) as i32])
    }

    /// The number of the clip of one of its records.
    pub fn clip_of(&self, record: usize) -> Option<usize> {
        *self.setup.moves.as_ref()?.numbers.get(record)?
    }

    /// State 25's entry: the alert clip, once.
    pub(super) fn play_alert(&mut self) {
        self.calling = self.calls_out();
        let clip = if self.calling { crate::engine::monster_allies::CALL } else { ALERT };
        if !self.play(self.action(clip), false) {
            self.stand();
        }
    }

    /// State 22's entry: a step to the right, once.
    pub(super) fn step_aside(&mut self) {
        if !self.play_action(STEP_RIGHT, false) {
            self.stand();
        }
    }

    /// State 25 lasts that clip. Without clip data it does not end.
    pub(super) fn alert_played(&self) -> bool {
        self.fight.play.is_some_and(|play| play.ended)
    }

    /// Stand: no clip moves the body.
    pub(super) fn stand(&mut self) {
        self.fight.play = None;
    }

    /// Send it somewhere, or turn it.
    pub fn send(&mut self, duty: Duty) {
        self.duty = Some(duty);
        if let Duty::Walk(_) = duty {
            self.switch(5);
            self.run_pending_entry();
            self.play_action(WALK, true);
        }
    }

    pub fn stop_duty(&mut self) {
        if self.duty.take().is_some() {
            self.stand();
        }
    }

    pub fn duty(&self) -> bool {
        self.duty.is_some()
    }

    /// One tick of what a scene sent it to do, instead of its own mind. Returns
    /// the step of its clip.
    pub fn run_duty(&mut self, position: [i32; 3], prey: &Prey) -> [i32; 2] {
        self.pass_time();
        match self.duty {
            Some(Duty::Walk(place)) => {
                let step = self.advance_clip(prey);
                let rate = self.moves().map_or(0, |moves| moves.variants[self.setup.variant_index].walk_turn);
                self.turn_at(position, place, rate.into());
                if distance(position, place) < ARRIVED {
                    self.duty = None;
                    self.switch(2);
                    self.run_pending_entry();
                }
                step
            }
            Some(Duty::Turn(yaw)) => {
                if self.turn_to(yaw) {
                    self.duty = None;
                }
                [0; 2]
            }
            None => [0; 2],
        }
    }

    /// Where it wants to go now, if it looks for the way there.
    pub fn seeks(&self, position: [i32; 3], prey: &Prey) -> Option<[i32; 3]> {
        if let Some(goal) = self.climbs_to() {
            return Some(goal);
        }
        if self.state() == crate::engine::monster_wander::WANDERING && !self.entry_pending() && !self.duty() {
            return self.wander.goal;
        }
        if self.state() != 1 || self.entry_pending() || self.duty() || self.barred && self.setup.model_flags != SWIMMER {
            return None;
        }
        if self.dumah.is_some() {
            return self.dumah_seeks().then_some(prey.position);
        }
        if self.melchiah.is_some() {
            return self.enemy().map(|_| prey.position);
        }
        if self.kain.is_some() || self.zephon.is_some() || self.rahab.is_some() {
            return None;
        }
        if self.astray {
            return self.way_back();
        }
        let homeward = self.setup.behaviour == 7 && flat_distance(position, self.home()) > i64::from(self.setup.distance_b);
        if homeward {
            return Some(self.home());
        }
        // It goes to the floor under its enemy. One that swims follows him into the water.
        let at = self.enemy().map(|_| self.joins().map_or(prey.position, |ally| ally.at))?;
        if self.setup.model_flags == SWIMMER {
            return Some(at);
        }
        Some([at[0], at[1], self.floor_there.unwrap_or(at[2])])
    }

    pub fn has_path(&self) -> bool {
        self.path.is_some()
    }

    /// Where its path has it go. `None` where nothing is planned.
    pub(super) fn lead(&self) -> Option<Lead> {
        if self.pathless { Some(Lead::None) } else { self.path.as_ref().map(|path| path.lead) }
    }

    /// The same, with what that place lies on.
    pub(super) fn way_to(&self) -> Option<(Lead, Underfoot)> {
        Some((self.lead()?, self.path.as_ref().map_or(Underfoot::Floor, |path| path.underfoot())))
    }

    /// The place of its path that it goes to, and what that lies on, once there is a path.
    pub(super) fn path_stop(&self) -> Option<([i32; 3], Underfoot)> {
        self.path.as_ref().filter(|_| !self.pathless)?.stop()
    }

    /// 1/30 s of its path to `target`.
    pub fn plan(&mut self, planner: &mut Planner, around: &Around, position: [i32; 3], target: [i32; 3]) {
        let path = self.path.get_or_insert_default();
        if self.cling.holds() && !self.cling.is_on_a_wall() {
            // In the air it does not go along it.
            return;
        }
        (path.swims, path.dives, path.climbs) = (self.swim.is_some(), self.setup.model_flags == SWIMMER, self.setup.model_flags == CRAWLER);
        let position = if self.cling.holds() { self.cling.middle_at(position) } else { self.swim.as_ref().map_or(position, |swim| swim.middle_at(position)) };
        path.follow(planner, around, position, target);
    }

    /// It wants one, and its turn comes in the next tick.
    pub fn waits_for_a_path(&mut self) {
        self.path.get_or_insert_default();
    }

    /// It has no use for one any more.
    pub fn drops_path(&mut self, planner: &mut Planner) {
        if self.path.take().is_some() {
            planner.forget();
        }
    }

    /// Whether the clip of its gait goes on: it began on this path and has not begun
    /// again since the last call.
    fn gait_goes_on(&mut self) -> bool {
        let Some((path, play)) = self.path.as_mut().zip(self.fight.play) else { return false };
        let now = (play.serial(), play.time());
        let was = std::mem::replace(&mut path.played, now);
        was.0 == now.0 && was.1 <= now.1
    }

    /// State 1: run at the player, or home when too far from it.
    pub(super) fn chase(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, walls: &CollisionMesh) {
        let leash = i64::from(self.setup.distance_b);
        let leashed = self.setup.behaviour == 7;
        let homeward = leashed && flat_distance(position, self.home()) > leash;
        let back = self.way_back();
        let homeward = homeward || back.is_some();
        let (target, limit) = match enemy {
            _ if back.is_some() => (back.unwrap_or(position), 0),
            _ if homeward => (self.home(), 0),
            None => return self.switch(2),
            Some(_) if self.thirsty => return self.switch(DRINKING),
            Some(enemy) if self.fires_at(&enemy) => return self.switch(FIRING),
            Some(_) if leashed && flat_distance(prey.position, self.home()) > leash => return self.switch(2),
            Some(_) if !self.follows_him() => return self.switch(2),
            Some(_) => self.joins().map_or((prey.position, self.reach() - 200), |ally| (ally.at, 0)),
        };
        self.floor_there = self.may_stand(walls, target, self.drops_to());
        self.barred = self.floor_there.is_none();
        if self.barred {
            // It waits until its enemy stands where it can go too.
            return self.stand();
        }
        let distance = flat_distance(position, target);
        let runs = self.fight.play.filter(|play| [WALK, RUN].iter().any(|&gait| self.action(gait) == Some(play.anim)));
        let speed = runs.and_then(|play| Some(self.moves()?.clip(play.anim)?.ground_speed())).unwrap_or(0);
        if !self.way_goes_on(position, speed, walls) {
            // At an edge it stops, but first looks where it was to go.
            if runs.is_some() || self.facing() == perception::facing_toward(position, target) {
                let fights = enemy.is_some_and(|record| record.distance <= self.reach());
                return self.switch(if fights { 13 } else { 2 });
            }
            return self.turn_toward(position, target);
        }
        if distance < limit {
            return self.switch(13);
        }
        let walk = self.action(WALK).and_then(|anim| Some(self.moves()?.clip(anim)?.travel()));
        // Walk when one more pass of the walk gets it there.
        let near = enemy.is_some_and(|record| record.distance < walk.unwrap_or(0) + limit);
        let gait = if !homeward && near { WALK } else { RUN };
        let anim = self.action(gait);
        let goes_on = self.gait_goes_on();
        let place = match self.lead() {
            None => Some(target),
            Some(Lead::Goes(place)) => Some(place),
            // Once it runs it goes on while the next path is looked for.
            Some(Lead::Looks) => {
                self.turn_toward(position, target);
                if self.fight.play.is_none() {
                    return;
                }
                None
            }
            Some(Lead::None) => {
                if enemy.is_some_and(|record| record.distance < self.reach()) {
                    return self.switch(13);
                }
                return;
            }
        };
        if place.is_some() && !goes_on && self.fight.play.map(|play| play.anim) != anim {
            self.play(anim, true);
        }
        let Some(moves) = self.moves() else { return };
        let variant = &moves.variants[self.setup.variant_index];
        let rate = i64::from(if gait == WALK { variant.walk_turn } else { variant.run_turn });
        let speed = anim.and_then(|anim| moves.clip(anim)).map_or(0, MonsterClip::ground_speed);
        // Twice the rate when its turning circle would miss the target.
        let tight = rate > 0 && (speed << 12) / rate > distance * 3;
        self.turn_at(position, place.unwrap_or(target), if tight { rate * 2 } else { rate });
    }

    /// State 13: attack, dodge, or step into a better place.
    pub(super) fn decide(&mut self, position: [i32; 3], prey: &Prey, record: Sensed, walls: &CollisionMesh) {
        let Some(moves) = self.moves() else { return };
        let variant = &moves.variants[self.setup.variant_index];
        let Some(combat) = &variant.combat else { return };
        if self.scared(record.distance) {
            return self.switch(FLEEING);
        }
        if record.distance >= self.reach() && self.setup.behaviour != 10 {
            let alone = self.flocks() && self.ally.is_none();
            return self.switch(if self.setup.behaviour == 9 { 5 } else if alone { FLEEING } else { 1 });
        }
        if self.fight.play.is_none_or(|play| play.ended) {
            (self.fight.stepping, self.fight.dodging) = (false, false);
        }
        let watched = angle_off(position, prey) < FACING_HALF_CONE;
        if !self.fight.dodging && watched && self.fight.roll < chance(self.fight.doing, &combat.dodge) {
            self.fight.doing = 0;
            let left = match self.freer_side(position, prey, walls) {
                0 => self.fight.random() & 1 == 0,
                side => side < 0,
            };
            if self.play(self.action(DODGE[usize::from(!left)]), false) {
                (self.fight.stepping, self.fight.dodging) = (true, true);
            }
        } else if !self.fight.dodging {
            if self.stands_off() && self.fires_at(&record) {
                return self.switch(FIRING);
            }
            // One that strikes from far does nothing else.
            let listed: &[usize] = if self.stands_off() { &[] } else { &combat.attacks };
            self.fight.attack = self.choose(&moves, listed, position, prey, record);
            let attack = self.fight.attack.map(|index| &moves.attacks[index]);
            match self.evaluate(attack, position, prey, record, Some(walls)) {
                Verdict::Attack => {
                    self.fight.doing = 0;
                    self.switch(6);
                }
                verdict if !self.fight.stepping => {
                    let crowded = i64::from(combat.crowded);
                    let step = self.reposition(verdict, crowded, position, prey, record, walls);
                    if step.is_some_and(|step| self.play(self.action(step), false)) {
                        self.fight.stepping = true;
                    } else {
                        self.stand();
                    }
                }
                _ => {}
            }
        }
        self.turn_toward(position, prey.position);
    }

    /// Choose an attack and see whether it can be made now.
    pub(super) fn weigh(&mut self, position: [i32; 3], prey: &Prey, record: Sensed) -> Verdict {
        let moves = self.moves();
        let Some((moves, combat)) = moves.as_ref().and_then(|moves| Some((moves, moves.variants[self.setup.variant_index].combat.as_ref()?))) else {
            return Verdict::Wait;
        };
        self.fight.attack = self.choose(moves, &combat.attacks, position, prey, record);
        self.evaluate(self.fight.attack.map(|index| &moves.attacks[index]), position, prey, record, None)
    }

    /// How far one pass of the clip of an action goes.
    pub(super) fn travel_of(&self, action: usize) -> i64 {
        self.action(action).and_then(|anim| Some(self.moves()?.clip(anim)?.travel())).unwrap_or(0)
    }

    /// How fast an action moves it, per frame.
    pub(super) fn speed_of(&self, action: usize) -> i64 {
        self.action(action).and_then(|anim| Some(self.moves()?.clip(anim)?.ground_speed())).unwrap_or(0)
    }

    /// The listed attack whose distance is closest, among those aimed at the
    /// player's height.
    fn choose(&self, moves: &MonsterMoves, listed: &[usize], position: [i32; 3], prey: &Prey, record: Sensed) -> Option<usize> {
        let height = i64::from(prey.sight_point[2]) - i64::from(position[2]);
        // To eat it takes the shortest.
        let food = self.hunts_food();
        let far = if food { 0 } else { record.distance };
        let aimed = listed.iter().copied().filter(|&index| {
            food || (height - i64::from(moves.attacks[index].height)).abs() < HEIGHT_MARGIN
        });
        aimed.min_by_key(|&index| {
            let distance = i64::from(moves.attacks[index].distance) * i64::from(self.setup.variant.scale) >> 12;
            (distance - far).abs()
        })
    }

    /// Nobody strikes Raziel while he faces somebody else, finishes one or was just hit.
    pub(super) fn keeps_off(&self, prey: &Prey) -> bool {
        prey.guard.spared || prey.guard.stance && prey.guard.faces.is_some_and(|who| Some(who) != self.me)
    }

    /// Turn as fast as it does when it runs.
    pub(super) fn turns_as_it_runs(&mut self, position: [i32; 3], to: [i32; 3]) {
        let rate = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index)).map_or(0, |variant| variant.run_turn);
        self.turn_at(position, to, rate.into());
    }

    /// Without `walls` it strikes whatever is in between.
    pub(super) fn evaluate(&self, attack: Option<&MonsterAttack>, position: [i32; 3], prey: &Prey, record: Sensed, walls: Option<&CollisionMesh>) -> Verdict {
        let leash = i64::from(self.setup.distance_b) + 0x280;
        if self.setup.behaviour == 7 && flat_distance(prey.position, self.home()) > leash {
            return Verdict::Wait;
        }
        if self.keeps_off(prey) {
            return Verdict::Wait;
        }
        if self.hunts_food() {
            return match attack {
                Some(attack) if self.can_eat(attack.distance.into(), record) => Verdict::Attack,
                Some(_) => Verdict::TooFar,
                None => Verdict::Wait,
            };
        }
        let Some(attack) = attack.filter(|attack| self.fight.roll < chance(self.fight.doing, &attack.chances)) else {
            return Verdict::Wait;
        };
        let off = i64::from(attack.distance) - record.distance;
        let [x, y, _] = record.local;
        if off < -DISTANCE_MARGIN {
            Verdict::TooFar
        } else if off > DISTANCE_MARGIN {
            Verdict::TooClose
        } else if y > 0 || x.abs() > -y || record.senses & SEEN == 0 {
            Verdict::Wait
        } else if self.ally.is_some_and(|ally| ally.attacks) {
            // Those of a kind take turns.
            Verdict::Wait
        } else if walls.is_none_or(|walls| {
            record.distance < i64::from(FEELER_LENGTH) && walls.line_clear(raised(position), raised(prey.position))
        }) {
            Verdict::Attack
        } else {
            Verdict::Wait
        }
    }

    /// The step that improves its place, as an action number.
    fn reposition(&mut self, verdict: Verdict, crowded: i64, position: [i32; 3], prey: &Prey, record: Sensed, walls: &CollisionMesh) -> Option<usize> {
        let facing = self.facing();
        let ahead_of_it = record.local[1];
        let direction = match verdict {
            _ if let Some(side) = self.makes_room(position) => facing + side,
            Verdict::TooClose => facing + 0x800,
            Verdict::TooFar => facing,
            _ if ahead_of_it.abs() < crowded => facing + if ahead_of_it < 0 { 0x800 } else { 0 },
            // It circles only a player who watches it.
            _ if angle_off(position, prey) >= FACING_HALF_CONE => return None,
            _ => match self.freer_side(position, prey, walls) {
                side if side < 0 => facing + 0x400,
                side if side > 0 => facing - 0x400,
                _ => {
                    if self.fight.random() & 3 == 0 {
                        self.fight.side = STEP_LEFT + (self.fight.random() & 1) as usize;
                    }
                    facing + if self.fight.side == STEP_LEFT { 0x400 } else { -0x400 }
                }
            },
        };
        // Turn away from walls, one eighth at a time to either side.
        let open = |angle: i64| walls.line_clear(raised(position), raised(ahead(position, angle, STEP_ROOM)));
        let turns = [0, 1, -1, 2, -2, 3, -3].map(|eighths| direction + eighths * 0x200);
        let direction = turns.into_iter().find(|&angle| open(angle)).unwrap_or(direction);
        let (step, way) = match (direction + 0x200 - facing) & 0xfff {
            0..0x400 => (STEP_AHEAD, 0),
            0x400..0x800 => (STEP_LEFT, 0x400),
            0x800..0xC00 => (STEP_BACK, 0x800),
            _ => (STEP_RIGHT, 0xC00),
        };
        let travel = self.moves()?.clip(self.action(step)?)?.travel() as i32;
        if !stands(walls, ahead(position, facing + way, travel)) {
            return None;
        }
        if matches!(step, STEP_LEFT | STEP_RIGHT) {
            self.fight.side = step;
        }
        Some(step)
    }

    /// Which side to go to: `-1` or `1`, or `0` when both are the same. A
    /// player looking past the monster is circled the other way.
    fn freer_side(&self, position: [i32; 3], prey: &Prey, walls: &CollisionMesh) -> i32 {
        let off = (perception::facing_toward(prey.position, position) - prey.facing) & 0xfff;
        match off {
            0x41..0x800 => return 1,
            0x800..=0xFBF => return -1,
            _ => {}
        }
        let open = |angle: i64| walls.line_clear(raised(position), raised(ahead(position, angle, FEELER_LENGTH)));
        match (open(self.facing() + 0x400), open(self.facing() - 0x400)) {
            (true, false) => -1,
            (false, true) => 1,
            _ => 0,
        }
    }

    /// State 6's entry: the first clip of the chosen attack.
    pub(super) fn start_attack(&mut self) {
        let moves = self.moves();
        let attack = self.fight.attack.zip(moves.as_ref()).map(|(index, moves)| &moves.attacks[index]);
        let first = attack.and_then(|attack| attack.chain.first().copied());
        (self.fight.chain_step, self.fight.hitting, self.fight.landed) = (0, false, false);
        self.fight.began = self.clock();
        if self.starts_to_eat() {
            return;
        }
        if !self.play(first, false) {
            self.stand();
        }
    }

    /// State 6: play the chain, hitting while its window is open.
    pub(super) fn attack(&mut self, position: [i32; 3], prey: &Prey) -> Option<i64> {
        let moves = self.moves();
        let chosen = self.fight.attack.zip(moves.as_ref());
        let (Some((index, moves)), Some(play)) = (chosen, self.fight.play) else {
            self.switch(13);
            return None;
        };
        let attack = &moves.attacks[index];
        let frame = moves.clip(play.anim).map_or(0, |clip| play.time() / clip.tail.max(1));
        let now = (self.fight.chain_step, frame);
        if now >= attack.closes && self.fight.hitting {
            self.fight.hitting = false;
            self.fight.doing |= JUST_MISSED;
        } else if now >= attack.opens && now < attack.closes && !self.fight.landed {
            self.fight.hitting = true;
        }
        let mut damage = None;
        if self.fight.hitting && self.touches(attack, position, prey) {
            (self.fight.hitting, self.fight.landed) = (false, true);
            damage = Some(attack.damage);
            self.tastes();
        }
        if play.ended {
            self.fight.chain_step += 1;
            let next = attack.chain.get(self.fight.chain_step).copied();
            if !self.play(next, false) {
                self.fight.hitting = false;
                self.switch(13);
            }
        }
        // Once its time has passed, one in the stance can step out of its way.
        if !prey.guard.stance || self.clock() < self.fight.began + (attack.follows * 33 * 60 / 1000) as u64 {
            self.turn_toward(position, prey.position);
        }
        damage
    }

    /// The spheres of the weapon in the hand of its attack, if it has any weapon.
    pub fn strikes_with(&mut self, weapon: Option<Vec<([i32; 3], i32)>>) {
        self.fight.weapon = weapon;
    }

    /// Where the spheres are that a blow can hit: as its clip has them, or as it
    /// stands, or at rest without the clips.
    pub fn body(&self, position: [i32; 3]) -> Vec<([i32; 3], i32)> {
        if let Some(own) = self.posed_body(position) {
            return own;
        }
        let Some(moves) = self.setup.moves.as_ref() else { return Vec::new() };
        let body = self.posed(|anim, time| moves.body_at(anim, time)).unwrap_or_else(|| moves.body.clone());
        body.into_iter().map(|(centre, radius)| (self.placed(position, centre), radius)).collect()
    }

    /// The widest of them, the first if two are.
    pub fn widest_sphere(&self, position: [i32; 3]) -> Option<([i32; 3], i32)> {
        self.body(position).into_iter().reduce(|widest, sphere| if sphere.1 > widest.1 { sphere } else { widest })
    }

    /// Where its bone 3 is: the point that a marker or a staff holds.
    pub fn spine(&self, position: [i32; 3]) -> [i32; 3] {
        let bone = self.setup.moves.as_ref().map_or([0; 3], |moves| self.posed(|anim, time| moves.spine_at(anim, time)).unwrap_or(moves.impaled_at));
        self.placed(position, bone)
    }

    /// How high its bone 1 is when it stands `at` a height: the point that the water reaches.
    pub fn hip(&self, at: i32) -> i32 {
        let moves = self.setup.moves.as_ref();
        at + moves.map_or(0, |moves| self.posed(|anim, time| moves.hip_at(anim, time)).map_or(moves.pelvis, |hip| hip[2]))
    }

    /// Where its bone 1 is, when it stands or lies at `position`.
    pub fn waist(&self, position: [i32; 3]) -> [i32; 3] {
        let Some(moves) = self.setup.moves.as_ref() else { return position };
        let hip = self.posed(|anim, time| moves.hip_at(anim, time)).unwrap_or([0, 0, moves.pelvis]);
        self.placed(position, hip)
    }

    /// Its right or left hand, as its clip has it or as it is at rest.
    pub fn grip(&self, hand: usize) -> [[i32; 4]; 3] {
        let moves = self.setup.moves.as_ref();
        let posed = moves.and_then(|moves| self.posed(|anim, time| moves.grip_at(anim, time, hand)));
        posed.unwrap_or_else(|| {
            let [x, y, z] = moves.map_or([0; 3], |moves| moves.hands[hand].1);
            [[0x1000, 0, 0, x], [0, 0x1000, 0, y], [0, 0, 0x1000, z]]
        })
    }

    /// What `at` finds in the clip it plays, or in how it stands.
    fn posed<T>(&self, at: impl Fn(usize, i64) -> Option<T>) -> Option<T> {
        let (anim, time) = self.fight.play.map_or((self.setup.moves.as_ref()?.stands, 0), |play| (Some(play.anim), play.time()));
        at(anim?, time)
    }

    /// The bone its attack strikes with.
    pub fn striking_bone(&self) -> Option<usize> {
        let attack = self.setup.moves.as_ref()?.attacks.get(self.fight.attack?)?;
        Some(usize::from(attack.bone))
    }

    /// Whether the open attack reaches the player: the sphere of its bone, or of the
    /// weapon in that hand, meets one of his body. Without the clips it is the rule
    /// that allowed the attack.
    pub(super) fn touches(&self, attack: &MonsterAttack, position: [i32; 3], prey: &Prey) -> bool {
        let scale = i64::from(self.setup.variant.scale);
        let reach = i64::from(attack.distance) * scale >> 12;
        let moves = self.setup.moves.as_ref();
        let strike = self.fight.attack.zip(moves).and_then(|(attack, moves)| moves.strikes.get(attack)?.get(self.fight.chain_step));
        let play = self.fight.play.zip(moves).and_then(|(play, moves)| Some((play.time(), moves.clip(play.anim)?.key_time)));
        if let Some((strike, _)) = strike.filter(|strike| !strike.keys.is_empty()).zip(play) {
            return self.meets(strike, position, prey);
        }
        let off = (perception::facing_toward(position, prey.position) - self.facing()) & 0xfff;
        let height = i64::from(prey.sight_point[2]) - i64::from(position[2]);
        flat_distance(position, prey.position) <= reach + DISTANCE_MARGIN
            && off.min(0x1000 - off) <= 0x200
            && (height - i64::from(attack.height)).abs() < HEIGHT_MARGIN + DISTANCE_MARGIN
    }

    /// Whether what strikes meets him now, as its clip moves it.
    pub(super) fn meets(&self, strike: &crate::monster_moves::Strike, position: [i32; 3], prey: &Prey) -> bool {
        self.strike_edges(strike, position).into_iter().any(|(at, radius)| crate::engine::zephon::strikes(at, radius, prey))
    }

    /// Where the spheres are now with which it strikes.
    pub(super) fn strike_edges(&self, strike: &crate::monster_moves::Strike, position: [i32; 3]) -> Vec<([i32; 3], i32)> {
        let scale = i64::from(self.setup.variant.scale);
        let play = self.fight.play.zip(self.setup.moves.as_ref()).and_then(|(play, moves)| Some((play.time(), moves.clip(play.anim)?.key_time)));
        let Some((time, key_time)) = play else { return Vec::new() };
        let scaled = |value: i32| (i64::from(value) * scale >> 12) as i32;
        let spheres = self.fight.weapon.as_ref().unwrap_or(&strike.spheres);
        let placed = spheres.iter().filter_map(|&(centre, radius)| {
            let at = crate::player_moves::held_at(&strike.keys, key_time, centre, time)?;
            Some((self.placed(position, at.map(scaled)), scaled(radius)))
        });
        placed.collect()
    }
}

/// Whether a step has ground to end on.
pub(super) fn stands(walls: &CollisionMesh, point: [i32; 3]) -> bool {
    !walls.has_ground()
        || walls
            .ground_height(point[0], point[1], point[2].saturating_add(STEP_UP))
            .is_some_and(|ground| ground >= point[2].saturating_sub(STEP_DOWN))
}

/// What [`MonsterBrain::evaluate`] makes of the chosen attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Attack,
    TooFar,
    TooClose,
    Wait,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::monster::MonsterSetup;
    use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
    use crate::monster_moves::tests::clip;

    /// A monster with reach 1500 and one attack from 400. Every action is a
    /// clip that moves 40 units ahead, or back for the step back.
    pub(crate) fn fighter(behaviour: u8) -> MonsterBrain {
        let bytes = synthetic_monster(0, &[(640, 240, behaviour, behaviour, false)]);
        let attributes = MonsterAttributes::parse(&bytes).expect("monster");
        let mut moves = MonsterMoves::parse(&bytes, None).expect("moves");
        moves.variants[0].enums = vec![0; 0x30];
        moves.variants[0].enums[STEP_BACK] = 1;
        (moves.variants[0].walk_turn, moves.variants[0].run_turn) = (240, 240);
        moves.variants[0].combat.as_mut().expect("combat").reach = 1500;
        moves.attacks[0].chain = vec![0, 0];
        moves.attacks[0].closes = (1, 1);
        let back = MonsterClip { root: vec![[0; 3], [0, 30, 0], [0, 40, 0]], ..clip() };
        moves.clips = vec![Some(clip()), Some(back)];
        let mut brain = MonsterBrain::new(MonsterSetup {
            moves: Some(Arc::new(moves)),
            ..MonsterSetup::new(&attributes, &[]).expect("setup")
        });
        brain.create(crate::engine::monster::Footing::Ground);
        brain
    }

    /// Switch state and run its entry, as the end of a tick does.
    fn enter(brain: &mut MonsterBrain, state: i32) {
        brain.switch(state);
        brain.run_pending_entry();
    }

    #[test]
    fn a_repeated_clip_is_told_apart_by_its_serial() {
        let mut brain = fighter(2);
        assert_eq!(brain.shown(), None, "it stands");
        enter(&mut brain, 25);
        let first = brain.shown().expect("the alert clip");
        enter(&mut brain, 25);
        let second = brain.shown().expect("the alert clip");
        assert_eq!((first.anim, first.looping, first.ticks), (second.anim, false, 0));
        assert_ne!(first.serial, second.serial);
    }

    fn prey(y: i32) -> Prey {
        let sight_point = [0, y, 317];
        // It looks along +y, at the monster.
        Prey { position: [0, y, 0], sight_point, silent: false, moving: false, attacking: false, facing: 0x800, body: None, guard: Default::default() }
    }

    /// Run `ticks` and return the damage dealt.
    fn run(brain: &mut MonsterBrain, position: &mut [i32; 3], prey: &Prey, ticks: usize) -> Vec<i64> {
        let walls = CollisionMesh::default();
        let mut damage = Vec::new();
        for _ in 0..ticks {
            brain.refresh_senses(*position, prey, &walls);
            let act = brain.think(*position, prey, None, &walls);
            position[0] += act.step[0];
            position[1] += act.step[1];
            damage.extend(act.damage);
        }
        damage
    }

    #[test]
    fn the_alert_clip_ends_state_25_and_the_chase_stops_inside_the_reach() {
        let (mut brain, mut position) = (fighter(6), [0; 3]);
        run(&mut brain, &mut position, &prey(-2500), 1);
        assert_eq!(brain.state(), 25);
        run(&mut brain, &mut position, &prey(-2500), 4);
        assert_eq!(brain.state(), 1, "150 units are 3 ticks, then 13 sends it running");
        position = [0; 3];
        run(&mut brain, &mut position, &prey(-2500), 30);
        assert_eq!(position, [0, -390, 0], "40 units every 3 ticks after the first");
        while brain.state() == 1 {
            run(&mut brain, &mut position, &prey(-2500), 1);
        }
        assert_eq!(brain.state(), 13);
        let left = 2500 + i64::from(position[1]);
        assert!((1200..1400).contains(&left), "about the reach minus 200: {left}");
    }

    #[test]
    fn a_scene_sends_a_monster_to_a_place_and_turns_it() {
        let (mut brain, mut position) = (fighter(6), [0; 3]);
        brain.send(Duty::Walk([1000, 0, 0]));
        let mut ticks = 0;
        while brain.duty() && ticks < 2000 {
            let step = brain.run_duty(position, &prey(-2500));
            position = [position[0] + step[0], position[1] + step[1], 0];
            ticks += 1;
        }
        assert!(distance(position, [1000, 0, 0]) < ARRIVED, "{position:?} after {ticks}");
        assert_eq!((brain.state(), brain.shown()), (2, None), "there it stands");
        brain.send(Duty::Turn(2048));
        while brain.duty() {
            assert_eq!(brain.run_duty(position, &prey(-2500)), [0; 2]);
        }
        assert_eq!(brain.facing(), 2048);
        brain.send(Duty::Walk([0; 3]));
        brain.stop_duty();
        assert!(!brain.duty() && brain.shown().is_none());
    }

    #[test]
    fn behaviour_7_does_not_chase_past_its_distance_from_home() {
        let (mut brain, mut position) = (fighter(7), [0; 3]);
        brain.setup.distance_b = 1000;
        brain.switch(1);
        run(&mut brain, &mut position, &prey(-2000), 2);
        assert_eq!((brain.state(), position), (2, [0; 3]), "the player is beyond it");
        brain.switch(1);
        position = [0, -1500, 0];
        enter(&mut brain, 1);
        for _ in 0..200 {
            if brain.state() == 1 {
                run(&mut brain, &mut position, &prey(-2000), 1);
            }
        }
        assert_eq!(brain.state(), 2);
        assert!((-1100..0).contains(&position[1]), "too far from home itself, it went back first");
    }

    #[test]
    fn without_a_path_to_be_had_it_stands_until_he_is_in_reach() {
        let (mut brain, mut position) = (fighter(6), [0; 3]);
        enter(&mut brain, 1);
        brain.pathless = true;
        run(&mut brain, &mut position, &prey(-2500), 60);
        assert_eq!((brain.state(), position), (1, [0; 3]));
        brain.pathless = false;
        run(&mut brain, &mut position, &prey(-2500), 30);
        assert!(position[1] < -300, "{position:?}");
        brain.pathless = true;
        let near = prey(position[1] - 300);
        run(&mut brain, &mut position, &near, 3);
        assert!([6, 13].contains(&brain.state()), "it fights");
    }

    #[test]
    fn a_turned_clip_step_keeps_its_fractions() {
        let mut setup = fighter(6).setup;
        setup.facing = 0x400;
        let (mut brain, mut position) = (MonsterBrain::new(setup), [0; 3]);
        enter(&mut brain, 1);
        // Straight along +x: no drift to the side after many small steps.
        let aside = Prey { position: [4500, 0, 0], sight_point: [4500, 0, 0], ..prey(0) };
        run(&mut brain, &mut position, &aside, 61);
        assert_eq!(position, [800, 0, 0], "20 passes of 40 units");
    }

    #[test]
    fn chances_combine_and_negative_entries_scale_them_down() {
        let table = [-30, 50, 0, 70, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(chance(IN_REACH, &table), 70);
        assert_eq!(chance(IN_REACH | BACK_TURNED, &table), 85);
        assert_eq!(chance(IN_REACH | MOVING, &table), 49);
        assert_eq!(chance(0, &table), 0);
    }

    #[test]
    fn it_notices_attacks_that_start_near_and_end_without_a_hit() {
        let mut fight = Fight::new(0);
        let attacking = Prey { attacking: true, ..prey(-400) };
        fight.watch_attack([0; 3], &attacking, 800, [750, 1000], true);
        assert_eq!(fight.doing, 0, "too far for a standing attack");
        fight.watch_attack([0; 3], &prey(-400), 800, [750, 1000], true);
        assert_eq!(fight.doing, GAVE_UP);
        fight.watch_attack([0; 3], &Prey { moving: true, ..attacking }, 800, [750, 1000], true);
        assert_eq!(fight.doing, ATTACK | RUNNING_ATTACK, "a new one forgets the last");
        fight.was_hit();
        fight.watch_attack([0; 3], &prey(-400), 400, [750, 1000], true);
        assert_eq!(fight.doing, HIT_ME, "this one did hit");
    }

    #[test]
    fn an_attack_hits_once_inside_its_window() {
        let (mut brain, mut position) = (fighter(6), [0; 3]);
        run(&mut brain, &mut position, &prey(-400), 1);
        brain.fight.attack = Some(0);
        enter(&mut brain, 6);
        assert_eq!(run(&mut brain, &mut position, &prey(-400), 1), [], "it opens at 100 units");
        assert_eq!(run(&mut brain, &mut position, &prey(-400), 3), [0x500]);
        assert_eq!(brain.state(), 6, "the second clip still plays");
        assert_eq!(run(&mut brain, &mut position, &prey(-400), 1), []);
    }

    #[test]
    fn with_its_clips_an_attack_hits_with_the_sphere_of_its_bone() {
        use crate::monster_moves::Strike;
        // The claw goes from its side to 400 ahead, as high as his body.
        let key = |x: i32, y: i32| [[4096, 0, 0, x], [0, 4096, 0, y], [0, 0, 4096, 300]];
        let strike = Strike { spheres: vec![([0, 0, 0], 80)], keys: vec![key(-300, 0), key(0, -400)] };
        let him = |x: i32, up: i32| Prey { body: Some([([x, -400, up + 390], 108), ([x, -400, up + 319], 107)]), ..prey(-400) };
        let hits = |prey: Prey, scale: i16, weapon: Option<Vec<([i32; 3], i32)>>| {
            let (mut brain, mut position) = (fighter(6), [0; 3]);
            let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
            moves.strikes = vec![vec![strike.clone(); 2]];
            brain.setup.variant.scale = scale;
            run(&mut brain, &mut position, &prey, 1);
            brain.fight.attack = Some(0);
            enter(&mut brain, 6);
            brain.strikes_with(weapon);
            !run(&mut brain, &mut position, &prey, 5).is_empty()
        };
        assert!(hits(him(0, 0), 0x1000, None));
        assert!(!hits(him(0, 400), 0x1000, None), "he jumped over it");
        assert!(!hits(him(250, 0), 0x1000, None), "he stepped aside, though the old rule let it hit");
        assert!(!hits(him(0, 0), 0x600, None), "a small one does not get there");
        assert!(!hits(him(0, 0), 0x1000, Some(Vec::new())), "its weapon is in the other hand");
        assert!(hits(him(250, 0), 0x1000, Some(vec![([150, 0, 0], 80)])), "a weapon gets farther");
    }

    #[test]
    fn a_body_is_hit_where_its_clip_has_it() {
        let mut brain = fighter(6);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.body = vec![([0, 0, 400], 90)];
        moves.postures = vec![vec![vec![[0, 0, 300]], vec![[0, -200, 100]]]; 2];
        (moves.spines, moves.impaled_at) = (vec![vec![[0, 0, 350], [0, -100, 150]]; 2], [0, 0, 500]);
        let step = moves.clip(0).expect("a clip").key_time;
        assert_eq!(moves.body_at(0, 0), Some(vec![([0, 0, 300], 90)]));
        assert_eq!(moves.body_at(0, step / 2), Some(vec![([0, -100, 200], 90)]), "between two keys");
        assert_eq!(moves.body_at(0, step * 9), Some(vec![([0, -200, 100], 90)]), "it stays at the last one");
        assert_eq!((moves.body_at(9, 0), moves.spine_at(0, step / 2)), (None, Some([0, -50, 250])));
        brain.stand();
        assert_eq!(brain.body([10, 20, 30])[0].0[2], 430, "at rest, when it is not known how it stands");
        Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).stands = Some(0);
        assert_eq!((brain.body([10, 20, 30])[0], brain.spine([10, 20, 30])), (([10, 20, 330], 90), [10, 20, 380]));
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.body = vec![([0; 3], 80), ([1, 0, 0], 95), ([2, 0, 0], 95)];
        moves.postures.clear();
        assert_eq!(brain.widest_sphere([0; 3]), brain.body([0; 3]).get(1).copied(), "the first of two alike");
    }

    #[test]
    fn an_attack_misses_a_player_who_left_and_remembers_it() {
        let (mut brain, mut position) = (fighter(6), [0; 3]);
        run(&mut brain, &mut position, &prey(-400), 1);
        brain.fight.attack = Some(0);
        enter(&mut brain, 6);
        let damage = run(&mut brain, &mut position, &prey(-900), 5);
        assert_eq!(damage, []);
        assert_ne!(brain.fight.doing & JUST_MISSED, 0);
    }

    #[test]
    fn nobody_strikes_him_while_he_faces_another_or_was_just_hit() {
        let attacks = |guard: crate::engine::perception::Guard| {
            let (mut brain, mut position) = (fighter(6), [0; 3]);
            let him = Prey { guard, ..prey(-400) };
            run(&mut brain, &mut position, &him, 1);
            enter(&mut brain, 13);
            (0..120).any(|_| {
                run(&mut brain, &mut position, &him, 1);
                brain.state() == 6
            })
        };
        use crate::engine::perception::Guard;
        let who = crate::engine::frame::afar::Who { unit: 1, id: crate::engine::live::LiveArena::new().spawn(crate::engine::live::LiveObject { class: crate::engine::class::RenderClass::Unclassified, name: "soul".to_string(), position: [0; 3], rotation: [0; 3], visible: true, slot: None, anim_index: 0, form: Default::default(), actor: None }) };
        assert!(attacks(Guard::default()) && attacks(Guard { stance: true, ..Guard::default() }));
        assert!(!attacks(Guard { stance: true, faces: Some(who), ..Guard::default() }), "it is not the one he faces");
        assert!(!attacks(Guard { spared: true, ..Guard::default() }));
    }

    #[test]
    fn one_in_the_stance_can_step_out_of_the_way_of_a_blow() {
        let turned = |stance: bool, follows: i64| {
            let (mut brain, mut position) = (fighter(6), [0; 3]);
            run(&mut brain, &mut position, &prey(-400), 1);
            Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).attacks[0].follows = follows;
            brain.fight.attack = Some(0);
            enter(&mut brain, 6);
            let guard = crate::engine::perception::Guard { stance, ..Default::default() };
            let aside = Prey { position: [400, -400, 0], guard, ..prey(0) };
            (0..3).for_each(|_| drop(brain.think([0; 3], &aside, None, &CollisionMesh::default())));
            brain.facing() != 0
        };
        assert!(turned(false, 0) && turned(true, 30) && !turned(true, 0));
    }

    #[test]
    fn the_roll_decides_whether_it_attacks_and_distance_moves_it() {
        let decided = |roll: i64, y: i32| {
            let (mut brain, mut position) = (fighter(6), [0; 3]);
            run(&mut brain, &mut position, &prey(y), 1);
            enter(&mut brain, 13);
            brain.fight.roll = roll;
            run(&mut brain, &mut position, &prey(y), 1);
            let after = brain.state();
            run(&mut brain, &mut position, &prey(y), 2);
            (after, position[1].signum())
        };
        assert_eq!(decided(69, -400).0, 6, "70 percent inside the reach");
        assert_eq!(decided(70, -400), (13, 1), "no attack: it steps back when crowded");
        assert_eq!(decided(69, -1000), (13, -1), "too far for the attack: it steps in");
    }

    #[test]
    fn a_dodge_uses_up_what_the_player_was_doing() {
        let (mut brain, mut position) = (fighter(6), [0; 3]);
        run(&mut brain, &mut position, &prey(-600), 1);
        enter(&mut brain, 13);
        let walls = CollisionMesh::default();
        brain.fight.roll = 99;
        brain.fight.doing = 1 << 5;
        brain.think(position, &prey(-600), None, &walls);
        assert!(brain.fight.dodging, "100 percent against a running attack");
        assert_eq!((brain.state(), brain.fight.doing), (13, 0));
    }

    #[test]
    fn one_that_stands_off_dodges_before_it_throws_and_never_strikes() {
        use crate::engine::flame_thrower::FIRING;
        let decided = |doing: u16, chance: i8| {
            let (mut brain, mut position) = (crate::engine::thrown::tests::thrower(false), [0; 3]);
            run(&mut brain, &mut position, &prey(-400), 1);
            enter(&mut brain, 13);
            let mut moves = brain.setup.moves.as_deref().expect("moves").clone();
            moves.ranged[0].chance = chance;
            brain.setup.moves = Some(std::sync::Arc::new(moves));
            (brain.setup.behaviour, brain.fight.roll, brain.fight.doing) = (10, 50, doing);
            brain.think(position, &prey(-400), None, &CollisionMesh::default());
            (brain.state(), brain.fight.dodging)
        };
        assert_eq!(decided(0, 100), (FIRING, false));
        assert_eq!(decided(1 << 5, 100), (13, true), "it dodges a running attack");
        assert_eq!(decided(0, 0), (13, false), "it has an attack with this distance, but leaves it");
    }
}

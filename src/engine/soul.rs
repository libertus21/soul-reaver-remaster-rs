//! A soul (`docs/notes/souls.md`): it rises from a dead body, floats about, keeps
//! away from Raziel, fades into the spectral realm, flies to him while he sucks it
//! in, and goes back to a body that can get up again.
//!
//! The velocities are per 1/30 s frame, kept in 1/4096 units so that the
//! half frames of the 60 Hz tick add up.

use crate::engine::collision::CollisionMesh;
use crate::engine::fading::{self, Fading};
use crate::engine::monster_fight::{ahead, Play};
use crate::engine::perception::{facing_toward, sense, Prey};
use crate::engine::player_health::approx_distance;
use crate::engine::player_physics::TIME_MULT_PER_TICK as T;
use crate::engine::realm::Realm;
use crate::monster_data::MonsterSenses;
use crate::player_moves::{Devours, Gait, DEVOUR_FROM};

/// What a dead human's soul gives (`juice`): its health quartered, at most
/// `0x1000`, which every human reaches. `0x1000` is a fifth of a bar.
pub const HUMAN_JUICE: i16 = 0x1000;
/// What a soul that a level has gives.
pub const PLACED_JUICE: i16 = 0x2000;
/// Born this far above the body.
const RISE: i64 = 120;
/// The birth state lasts 1500 ms, then it idles.
const BIRTH_TICKS: u64 = 90;
/// 6500 ms after its birth, or after he last sucked at anything, it goes over to
/// the spectral realm in so many frames of 1/30 s.
const FADE_AFTER: u64 = 390;
const FADES_IN: i32 = 100;
/// Its largest speed on each axis: floating or away from him, about its place, and
/// drawn to him.
const FLOAT: [i64; 3] = [15, 15, 17];
const STROLL: [i64; 3] = [10, 10, 17];
pub(super) const DRAWN: [i64; 3] = [600, 600, 17];
/// It bobs: `±4` a frame, changing every 16 frames.
pub(super) const BOB: i64 = 4;
/// Floating, it slows by at most 3 a frame.
const BRAKE: i64 = 3;
/// It gains at most this much a frame on its way somewhere, and on its way back to
/// its body.
const GAINS: i64 = 2;
const GAINS_BACK: i64 = 16;
/// It rests for 3000 ms and up to as much again, then goes somewhere up to so far
/// from its place, and is there within so much.
const RESTS: u64 = 180;
const ABOUT: i64 = 1000;
const THERE: i64 = 100;
/// It is back in its body within this distance, aside, and aims this far over it.
const BACK: i64 = 250;
const OVER_THE_BODY: i32 = 160;
/// What it notices him with: all round, for one more second.
const SENSES: MonsterSenses = MonsterSenses { sight_cone: [2048, 1024], sight_range: 2400, hearing_cone: [2048, 1024], hearing_range: 1200, near_range: 640 };
const REMEMBERS: u64 = 60;
/// How often it looks around, in ticks (ours: in the original each monster has its turn).
const LOOKS: u64 = 4;
/// It keeps away from him where so much is free.
const FREE: i32 = 500;
/// Farther than this, his suck does not reach it.
pub const REACH: i64 = 7000;
/// Its sphere: walls stop it, and it is his when it touches one of those of his body.
const RADIUS: i64 = 65;
/// Drawn, it looks every so many frames for a wall between them, if it goes away from
/// him by more than this (its way from him times its speed).
pub(super) const WALL_LOOKS: u32 = 11;
const AWAY: i64 = 100;
/// This near his bone 15 it is his when his body is not known (ours).
pub const TOUCH: i64 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Birth,
    /// Until this age.
    Idle(u64),
    /// About its place, to here.
    Strolls([i32; 3]),
    /// Away from him.
    Flees,
    Drawn,
    /// To its body, which is here.
    Returns([i32; 3]),
}

/// What became of a soul in a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Floats,
    /// It reached him.
    Eaten,
    /// It is back in its body.
    Back,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Soul {
    /// Position and velocity in 1/4096 units.
    fine: [i64; 3],
    velocity: [i64; 3],
    phase: Phase,
    /// Its largest speeds as it is.
    most: [i64; 3],
    /// Where a level put it.
    home: Option<[i32; 3]>,
    /// Where he was when it last looked, and until what age it knows of him.
    knows: Option<([i32; 3], u64)>,
    /// For how many frames it has been drawn against something since it last looked for a wall.
    drawn_for: u32,
    /// It ran into something in this frame.
    touches: bool,
    seed: u32,
    /// Ticks since its birth.
    age: u64,
    /// Its age when it was last kept from leaving.
    rests: u64,
    /// What it gives Raziel.
    pub juice: i16,
    /// How transparent it is, while it goes over to that realm.
    fading: Fading,
    /// It has faded into the spectral realm.
    pub spectral: bool,
    /// The body it came out of.
    pub body: Option<crate::engine::live::LiveId>,
}

/// One axis: the speed after a tick and the travel, in 1/4096 units.
pub(super) fn integrate(velocity: &mut i64, accel: i64, most: i64) -> i64 {
    let gained = accel * T;
    let travel = *velocity * T / 4096 + gained * T / 8192;
    *velocity = (*velocity + gained).clamp(-most << 12, most << 12);
    travel
}

/// `SOUL_CalcAccel`: a pull toward the target, stronger against its motion.
pub(super) fn pull(delta: i64, velocity: i64, distance: i64) -> i64 {
    let against = if delta < 1 { velocity >= 1 } else { velocity < 0 };
    delta * if against { 16 } else { 5 } / distance.max(1)
}

impl Soul {
    /// `MON_BirthSoul` and the birth state's entry. `body` is where the bone 1 of the body is.
    pub fn born(body: [i32; 3], juice: i16) -> Self {
        let at = [i64::from(body[0]), i64::from(body[1]), i64::from(body[2]) + RISE];
        let seed = body.iter().fold(1, |seed: u32, &part| seed.wrapping_mul(0x9E37_79B1).wrapping_add(part as u32));
        let (phase, most) = (Phase::Birth, FLOAT);
        Self { fine: at.map(|axis| axis << 12), velocity: [0; 3], phase, most, home: None, knows: None, drawn_for: 0, touches: false, seed, age: 0, rests: 0, fading: Fading::default(), juice, spectral: false, body: None }
    }

    /// One that a level has: it floats where it is, in the spectral realm.
    pub fn placed(at: [i32; 3]) -> Self {
        let mut soul = Self { fine: at.map(|axis| i64::from(axis) << 12), home: Some(at), spectral: true, ..Self::born(at, PLACED_JUICE) };
        soul.rest();
        soul
    }

    fn random(&mut self) -> i64 {
        self.seed = self.seed.wrapping_mul(214_013).wrapping_add(2_531_011);
        i64::from(self.seed >> 16 & 0x7fff)
    }

    fn rest(&mut self) {
        let until = self.age + RESTS + self.random() as u64 % RESTS;
        (self.phase, self.most) = (Phase::Idle(until), FLOAT);
    }

    /// Its body can get up, and lies here: it goes back.
    pub fn goes_back(&mut self, body: [i32; 3]) {
        self.phase = Phase::Returns([body[0], body[1], body[2] + OVER_THE_BODY]);
    }

    /// It looks for him now and then, and remembers him for a while.
    /// Raziel, who is first among `foes`, comes before the others.
    fn looks(&mut self, foes: &[Prey], walls: &CollisionMesh) {
        if self.age % LOOKS != 0 {
            return;
        }
        let gap = |was: [i32; 3], foe: &Prey| (0..3).map(|axis| i64::from(was[axis] - foe.position[axis]).pow(2)).sum::<i64>();
        self.knows = self.knows.filter(|&(_, until)| until >= self.age).map(|(was, until)| {
            let same = foes.iter().min_by_key(|foe| gap(was, foe));
            (same.map_or(was, |foe| foe.position), until)
        });
        let at = self.position();
        let found = foes.iter().find(|prey| sense(&SENSES, at, at, 0, prey, walls).is_some_and(|(.., bits)| bits != 0));
        if let Some(prey) = found {
            self.knows = Some((prey.position, self.age + REMEMBERS));
        }
    }

    /// Where it goes to keep away from him: straight from him, or the nearest of
    /// eight ways that is free.
    fn way_from(&self, him: [i32; 3], walls: &CollisionMesh) -> i64 {
        let at = self.position();
        let away = facing_toward(him, at);
        let ways = [1, -1, 2, -2, 3, -3].map(|eighths| (((away + 0x100) >> 9) + eighths) * 0x200);
        std::iter::once(away).chain(ways).find(|&way| walls.line_clear(at, ahead(at, way, FREE))).unwrap_or(away)
    }

    /// What it gains across this frame, and what it does next.
    fn floats(&mut self, walls: &CollisionMesh) -> [i64; 2] {
        let at = self.position();
        let speed = [0, 1].map(|axis| self.velocity[axis] >> 12);
        let toward = |to: [i64; 2], most: i64| [0, 1].map(|axis| (to[axis] - speed[axis]).clamp(-most, most));
        match (self.phase, self.knows) {
            (Phase::Birth, _) => {
                if self.age >= BIRTH_TICKS {
                    self.rest();
                }
                [0; 2]
            }
            (Phase::Returns(to), _) => toward([0, 1].map(|axis| i64::from(to[axis] - at[axis])), GAINS_BACK),
            (Phase::Flees, Some((him, _))) => {
                let to = ahead([0; 3], self.way_from(him, walls), 2000);
                toward([to[0].into(), to[1].into()], GAINS)
            }
            (Phase::Flees | Phase::Drawn, None) => {
                self.rest();
                [0; 2]
            }
            (_, Some(_)) => {
                (self.phase, self.most) = (Phase::Flees, FLOAT);
                [0; 2]
            }
            (Phase::Idle(until), None) => {
                if self.age > until {
                    let (far, angle) = (self.random() % ABOUT, self.random() & 0xfff);
                    (self.phase, self.most) = (Phase::Strolls(ahead(self.home.unwrap_or(at), angle, far as i32)), STROLL);
                }
                // It comes to rest across.
                speed.map(|speed| -speed.clamp(-BRAKE, BRAKE))
            }
            (Phase::Strolls(to), None) => {
                let gap = [0, 1].map(|axis| i64::from(to[axis] - at[axis]));
                if approx_distance(gap[0], gap[1]) < THERE {
                    self.rest();
                }
                toward(gap, GAINS)
            }
        }
    }

    /// The faces that its sphere runs into push it out, so that it goes along them. Its
    /// speed stays.
    fn pushed_out(&mut self, before: [i32; 3], walls: &CollisionMesh) {
        if let Some(bump) = walls.bumped_player(&[(before, RADIUS as i32)], &[(self.position(), RADIUS as i32)], true) {
            (0..3).for_each(|axis| self.fine[axis] += i64::from(bump.by[axis]) << 12);
            self.touches = true;
        }
    }

    pub fn position(&self) -> [i32; 3] {
        self.fine.map(|axis| (axis >> 12) as i32)
    }

    /// Left alone long enough, it goes over to the spectral realm.
    fn fade(&mut self) {
        if self.spectral || self.age % 2 != 0 {
            return;
        }
        self.fading.frame();
        // On its way back it does not go over to that realm.
        if matches!(self.phase, Phase::Returns(_)) {
            return;
        }
        if self.age <= self.rests + FADE_AFTER {
        } else if self.fading.now() == fading::ALL {
            (self.spectral, self.fading) = (true, Fading::default());
        } else if self.fading.now() == 0 {
            self.fading.to(fading::ALL, FADES_IN);
        }
    }

    /// He sucks: it does not leave yet.
    pub fn stays(&mut self) {
        self.rests = self.age;
    }

    /// As the monsters sense it.
    pub fn as_prey(&self) -> Prey {
        crate::engine::soul_eater::as_prey(self.position(), matches!(self.phase, Phase::Strolls(_) | Phase::Flees))
    }

    /// How transparent it is in the world as it is now, 4096 for all.
    pub fn haze(&self, realm: &Realm) -> i32 {
        fading::one_realm(self.fading.now(), self.spectral, realm)
    }

    /// One tick. `drawn_to` is the bone 15 of Raziel while he sucks, or where a monster is
    /// that does, when it is in the realm of the soul and within [`REACH`], then where the line
    /// that looks for walls begins, and the body that it has to touch; `foes` are those it runs
    /// from, him first.
    pub fn tick(&mut self, drawn_to: Option<([i32; 3], [i32; 3], &[([i32; 3], i32)])>, foes: &[Prey], walls: &CollisionMesh) -> Fate {
        self.age += 1;
        self.fade();
        self.looks(foes, walls);
        let frame = (self.age - 1) / 2;
        let bob = if frame & 31 < 16 { BOB } else { -BOB };
        let mut accel = [0, 0, bob];
        match drawn_to.filter(|_| !matches!(self.phase, Phase::Returns(_))) {
            Some((target, _, flesh)) => {
                (self.phase, self.most) = (Phase::Drawn, DRAWN);
                // Whoever draws it, it knows.
                self.knows = Some((target, self.age + REMEMBERS));
                let delta = [0, 1, 2].map(|axis| i64::from(target[axis]) - (self.fine[axis] >> 12));
                let distance = (delta.iter().map(|part| (part * part) as f64).sum::<f64>()).sqrt() as i64;
                let at = self.position();
                let touches = |&(centre, radius): &([i32; 3], i32)| {
                    let gap: i64 = (0..3).map(|axis| i64::from(centre[axis] - at[axis]).pow(2)).sum();
                    gap < (RADIUS + i64::from(radius)).pow(2)
                };
                if if flesh.is_empty() { distance < TOUCH } else { flesh.iter().any(touches) } {
                    return Fate::Eaten;
                }
                for axis in 0..3 {
                    accel[axis] += pull(delta[axis], self.velocity[axis] >> 12, distance);
                }
            }
            None => {
                [accel[0], accel[1]] = self.floats(walls);
                if let Phase::Returns(to) = self.phase {
                    let at = self.position();
                    accel[2] += (i64::from(to[2] - at[2]) - (self.velocity[2] >> 12)).clamp(-GAINS_BACK, GAINS_BACK);
                    if approx_distance((to[0] - at[0]).into(), (to[1] - at[1]).into()) < BACK {
                        return Fate::Back;
                    }
                }
            }
        }
        let before = self.position();
        for axis in 0..3 {
            self.fine[axis] += integrate(&mut self.velocity[axis], accel[axis], self.most[axis]);
        }
        self.pushed_out(before, walls);
        let over = self.age % 2 == 0;
        // Only frames that it touches something in count, one after the other.
        let held = !over || std::mem::take(&mut self.touches);
        let target = drawn_to.map(|(_, from, _)| from).filter(|_| self.phase == Phase::Drawn && held);
        let at = self.position();
        if let Some(side) = his_side(&mut self.drawn_for, over, target, at, self.velocity, walls) {
            self.fine = side.map(|axis| i64::from(axis) << 12);
        }
        Fate::Floats
    }
}

/// What is drawn and goes away from him behind a wall is put at it, on his side. `count` is
/// of the frames that it has been drawn for, and the velocity in 1/4096 units a frame.
pub(super) fn his_side(count: &mut u32, frame: bool, him: Option<[i32; 3]>, at: [i32; 3], velocity: [i64; 3], walls: &CollisionMesh) -> Option<[i32; 3]> {
    let Some(him) = him else {
        *count = 0;
        return None;
    };
    *count += u32::from(frame);
    if *count < WALL_LOOKS {
        return None;
    }
    *count = 0;
    let away: i64 = (0..3).map(|axis| i64::from(at[axis] - him[axis]) * (velocity[axis] >> 12)).sum();
    let (part, _) = walls.line_face(him, at).filter(|_| away > AWAY)?;
    Some([0, 1, 2].map(|axis| him[axis] + (f64::from(at[axis] - him[axis]) * part) as i32))
}

/// Raziel's soul suck state (`StateHandlerSoulSuck`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Draw { armed: bool },
    Hold,
    Gulp,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Devour {
    pub stage: Stage,
    pub play: Play,
    /// The blend its clip came in with.
    pub blend: u8,
    plays: u64,
    /// For how many ticks he has sucked, standing.
    gone: u64,
}

impl Stage {
    pub fn gait(self, devours: &Devours) -> &Gait {
        match self {
            Stage::Draw { armed: false } => &devours.draw,
            Stage::Draw { armed: true } => &devours.armed,
            Stage::Hold => &devours.hold,
            Stage::Gulp => &devours.gulp,
            Stage::Close => &devours.close,
        }
    }
}

impl Devour {
    /// `armed` is whether he has something in his hand, or the Soul Reaver.
    pub fn start(devours: &Devours, armed: bool, serial: u64) -> Self {
        let stage = Stage::Draw { armed };
        let gait = stage.gait(devours);
        Self { stage, play: Play::new(gait.clips[1], &gait.motion, false, serial), blend: gait.blend, plays: serial, gone: 0 }
    }

    fn switch(&mut self, devours: &Devours, stage: Stage, blend: u8) {
        self.plays += 1;
        self.stage = stage;
        self.blend = blend;
        let gait = stage.gait(devours);
        let motion = crate::monster_moves::MonsterClip { blend: i64::from(blend), ..gait.motion.clone() };
        self.play = Play::new(gait.clips[1], &motion, gait.looping, self.plays);
    }

    /// From the draw's event on, the souls near him fly to him.
    pub fn sucking(&self) -> bool {
        match self.stage {
            Stage::Draw { armed } => self.play.time() >= DEVOUR_FROM[usize::from(armed)],
            Stage::Hold | Stage::Gulp => true,
            Stage::Close => false,
        }
    }

    /// The time of the clip of his legs, if they stand.
    pub fn stood(&self, reach: &crate::player_moves::Reach) -> i64 {
        let length = reach.hips.get(&0).map_or(1, |(keys, time)| (keys.len() as i64 * time).max(1));
        self.gone as i64 * 50 % length
    }

    /// A soul reached him.
    pub fn gulp(&mut self, devours: &Devours) {
        self.switch(devours, Stage::Gulp, devours.gulp.blend);
    }

    /// One tick, with the button `held`. Returns whether the state goes on.
    pub fn tick(&mut self, devours: &Devours, held: bool) -> bool {
        self.gone += 1;
        self.play.advance(&self.stage.gait(devours).motion);
        if !held {
            // Let go while holding, his hands close; otherwise he stands.
            if self.stage != Stage::Hold {
                return self.stage == Stage::Close && !self.play.ended;
            }
            self.switch(devours, Stage::Close, devours.close.blend);
            return true;
        }
        match self.stage {
            Stage::Draw { .. } if self.play.ended => self.switch(devours, Stage::Hold, devours.hold.blend),
            Stage::Gulp if self.play.ended => self.switch(devours, Stage::Hold, 8),
            Stage::Close => return !self.play.ended,
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tick with nobody there.
    fn alone(soul: &mut Soul) {
        soul.tick(None, &[], &CollisionMesh::default());
    }

    fn drawn(soul: &mut Soul, to: [i32; 3]) -> bool {
        soul.tick(Some((to, to, &[])), &[], &CollisionMesh::default()) == Fate::Eaten
    }

    fn him(at: [i32; 3]) -> Prey {
        Prey { position: at, sight_point: at, silent: true, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    #[test]
    fn it_rises_above_the_body_and_bobs() {
        let mut soul = Soul::born([0, 0, 0], HUMAN_JUICE);
        assert_eq!(soul.position(), [0, 0, 120]);
        let mut heights = Vec::new();
        for _ in 0..128 {
            alone(&mut soul);
            heights.push(soul.position()[2]);
        }
        let (low, high) = (*heights.iter().min().unwrap(), *heights.iter().max().unwrap());
        assert!(high > 120 + 100 && low >= 120, "it rises and falls back: {low}..{high}");
        assert_eq!(soul.position()[..2], [0, 0], "it does not drift");
    }

    #[test]
    fn left_alone_it_fades_into_the_spectral_realm() {
        let mut soul = Soul::born([0, 0, 0], HUMAN_JUICE);
        let realm = Realm::default();
        let mut left = |soul: &mut Soul, ticks: u64| (0..ticks).for_each(|_| alone(soul));
        left(&mut soul, 300);
        soul.stays();
        left(&mut soul, FADE_AFTER);
        assert_eq!(soul.haze(&realm), 0, "6.5 s after he let it go");
        left(&mut soul, 104);
        assert!(!soul.spectral && (0x700..0x900).contains(&soul.haze(&realm)));
        left(&mut soul, 110);
        assert!(soul.spectral);
        assert_eq!((soul.haze(&realm), soul.haze(&Realm::settled_spectral())), (fading::ALL, 0));
    }

    #[test]
    fn behind_a_wall_it_comes_to_his_side_when_it_goes_away_from_him() {
        let walls = CollisionMesh::from_room_triangles(&[[500, -900, -900], [500, 900, -900], [500, 0, 900]], &[[0, 2, 1]]);
        let side = |speed: i64, walls: &CollisionMesh| {
            let mut count = 0;
            let found = (0..40).map(|tick| his_side(&mut count, tick % 2 == 0, Some([0; 3]), [1000, 0, 0], [speed << 12, 0, 0], walls));
            found.enumerate().find_map(|(tick, at)| Some((tick, at?)))
        };
        assert!(side(5, &walls).is_some_and(|(tick, [x, y, z])| tick == 20 && (499..=500).contains(&x) && [y, z] == [0; 2]), "{:?}", side(5, &walls));
        assert_eq!((side(-5, &walls), side(5, &CollisionMesh::default())), (None, None));
    }

    #[test]
    fn drawn_to_him_it_flies_to_his_bone_and_is_his() {
        let mut soul = Soul::born([2000, 0, 0], HUMAN_JUICE);
        let mouth = [0, 0, 300];
        let ticks = (1..400).find(|_| drawn(&mut soul, mouth)).expect("it reaches him");
        assert!((20..200).contains(&ticks), "{ticks} ticks");
        // Let go, it slows down and floats.
        let mut soul = Soul::born([2000, 0, 0], HUMAN_JUICE);
        for _ in 0..30 {
            drawn(&mut soul, mouth);
        }
        let fast = soul.velocity[0].abs();
        for _ in 0..4 {
            alone(&mut soul);
        }
        assert!(soul.velocity[0].abs() <= 15 << 12 && fast > 15 << 12);
        assert_eq!(soul.phase, Phase::Flees, "it knows him now");
        (0..70).for_each(|_| alone(&mut soul));
        assert!(matches!(soul.phase, Phase::Idle(_)), "and forgets him");
    }

    #[test]
    fn it_is_his_when_it_touches_his_body() {
        let touches = |x: i32, z: i32| {
            let mut soul = Soul::placed([x, 0, z]);
            let body = [([0, 0, 317], 107), ([0, 0, 407], 108)];
            soul.tick(Some(([0, 0, 417], [0, 0, 417], &body)), &[him([0; 3])], &CollisionMesh::default()) == Fate::Eaten
        };
        assert!(touches(165, 400) && touches(0, 570) && !touches(180, 400) && !touches(0, 590));
    }

    #[test]
    fn it_strolls_about_its_place() {
        let home = [3000, -2000, 500];
        let mut soul = Soul::placed(home);
        let far = |soul: &Soul| f64::from(soul.position()[0] - home[0]).hypot(f64::from(soul.position()[1] - home[1]));
        (0..RESTS).for_each(|_| alone(&mut soul));
        assert_eq!(soul.position()[..2], home[..2], "first it rests");
        let trip: Vec<f64> = (0..6000).map(|_| (alone(&mut soul), far(&soul)).1).collect();
        assert!(trip.iter().any(|&far| far > 300.0) && trip.iter().all(|&far| far < 1200.0));
    }

    #[test]
    fn it_keeps_away_from_him_and_from_walls() {
        let far = |soul: &Soul| soul.position()[0];
        let runs = |from: i32, walls: &CollisionMesh| {
            let mut soul = Soul::placed([0, 0, 0]);
            (0..240).for_each(|_| drop(soul.tick(None, &[him([from, 0, 0])], walls)));
            soul
        };
        let open = CollisionMesh::default();
        assert!(far(&runs(-1000, &open)) > 1200, "15 a frame");
        assert_eq!(far(&runs(-3000, &open)), 0, "it does not see him so far");
        let wall = CollisionMesh::from_room_triangles(&[[400, -9000, -900], [400, 9000, -900], [400, 0, 9000]], &[[0, 1, 2]]);
        let soul = runs(-1000, &wall);
        assert!(far(&soul) < 400 && soul.position()[1].abs() > 500, "along the wall: {:?}", soul.position());
    }

    #[test]
    fn drawn_through_a_wall_it_stays_at_its_side_of_it() {
        let wall = CollisionMesh::from_room_triangles(&[[400, -9000, -900], [400, 9000, -900], [400, 0, 9000]], &[[0, 2, 1]]);
        let mut soul = Soul::placed([-200, 0, 0]);
        let him = [3000, 0, 0];
        (0..120).for_each(|_| assert_eq!(soul.tick(Some((him, him, &[])), &[], &wall), Fate::Floats));
        assert!((325..=345).contains(&soul.position()[0]), "its sphere is at the wall: {:?}", soul.position());
    }

    #[test]
    fn it_runs_from_a_sluagh_but_from_him_first() {
        let runs = |foes: &[Prey]| {
            let mut soul = Soul::placed([0, 0, 0]);
            (0..120).for_each(|_| drop(soul.tick(None, foes, &CollisionMesh::default())));
            soul.position()[0]
        };
        let sluagh = him([1000, 0, 0]);
        assert!(runs(&[him([-9000, 0, 0]), sluagh]) < -400);
        assert!(runs(&[him([-1000, 0, 0]), sluagh]) > 400);
    }

    #[test]
    fn it_flies_back_to_its_body_and_he_does_not_draw_it() {
        let mut soul = Soul::born([2000, 0, 0], HUMAN_JUICE);
        soul.goes_back([0, 0, 0]);
        let walls = CollisionMesh::default();
        let fates: Vec<Fate> = (0..600).map(|_| soul.tick(Some(([4000, 0, 0], [4000, 0, 0], &[])), &[], &walls)).take_while(|&fate| fate == Fate::Floats).collect();
        assert!((150..240).contains(&fates.len()), "some three seconds: {}", fates.len());
        assert!((-20..=280).contains(&soul.position()[0]) && !soul.spectral);
        let mut near = Soul::born([200, 0, 0], HUMAN_JUICE);
        near.goes_back([0, 0, 0]);
        assert_eq!(near.tick(None, &[], &walls), Fate::Back);
    }
}

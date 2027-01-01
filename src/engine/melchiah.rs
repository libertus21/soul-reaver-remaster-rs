//! Melchiah, who walks through the bars of his lair (`docs/notes/melchiah.md`):
//! what the function table of his kind does instead of the common states of
//! [`MonsterBrain`].

use crate::engine::monster::MonsterBrain;
use crate::engine::dissolve::Sieve;
use crate::engine::fading;
use crate::engine::monster_fight::{MonsterAct, RUN, Verdict, WALK};
use crate::engine::monster_wander::WANDERING;
use crate::engine::monster_hurt::{DEAD, DYING, REELING, ticks};
use crate::engine::perception::{self, Prey, SEEN, Sensed};
use crate::engine::planner::Lead;
use crate::engine::player_health::approx_distance;
use crate::engine::realm::{Plane, Realm};

/// The model flags of his kind.
pub const KIND: u32 = 0x10042;
/// The name of his object.
pub const NAME: &str = "skinbos";
/// The texture attribute of a face he can pass through.
pub const TEXTURE_BARS: u16 = 0x1000;
/// The objects he passes through, and is caught under.
pub const GATE: &str = "skgate";

/// State 19: left alone inside the cage, he runs about in it.
pub const PROWLING: i32 = 19;
const HUNTING: i32 = 1;
const STANDING: i32 = 2;
const ATTACKING: i32 = 6;
const FIGHTING: i32 = 13;

/// The last of the steps between solid and ghost.
const GHOST: i32 = 7;
/// After a blow he takes no other for this long, in ms.
const NEXT_BLOW: i16 = 6930;
/// How long he waits before a gate that closed in front of him, in ms.
const WAITS: i16 = 1980;
/// The light of the bars is on him for no longer than this, in ms.
const GLOWS: i16 = 7000;
/// He attacks with less than this between their feet.
const LEVEL: i32 = 0x5A;
/// Beyond an eighth and a bit (120° in the chase, 60° in the cage) he turns
/// with a clip.
const WIDE_TURN: i64 = 0x555;
const CAGE_TURN: i64 = 0x2AA;
/// Aimed well enough to strike.
const AIMED: i64 = 5;
/// How far a clip turns him.
const QUARTER: i64 = 0x400;

/// Places in [`Traits::clips`].
const TURN_RIGHT: usize = 0;
const TURN_LEFT: usize = 1;
const EDGE_RIGHT: usize = 2;
const EDGE_LEFT: usize = 3;
const SHUT_IN: usize = 6;
const STRUGGLES: usize = 7;
const BREAKS_OUT: usize = 8;
const MELTS: usize = 9;
const TURNED_LEFT: usize = 11;
const TURNED_RIGHT: usize = 12;
const CLIPS: usize = 13;
/// The action of a blow from behind.
const HURT_BACK: usize = 1;

/// What his model says about the fight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Traits {
    /// A gate holds him within this of its middle. This much farther, on the
    /// side of the hall or beyond, it closes next to him.
    pub gate: i64,
    pub before: i64,
    pub beyond: i64,
    /// The gates it takes before the masher can kill him.
    pub needed: i32,
    /// How transparent a ghost is, 4096 for all.
    pub fade: i64,
    /// How long he stays a ghost without touching anything, in 1/30 s.
    pub ghost_frames: i64,
    /// How much he flickers after one, two and three gates.
    pub flicker: [i64; 3],
    /// The numbers of the marks of the level: of each gate its middle, the two
    /// ends of its width and a point beyond it; then the middle of the cage, its
    /// edge and a point well outside.
    pub marks: [i16; 11],
    pub clips: [i8; CLIPS],
}

impl Traits {
    /// Read them behind the monster record at `record`.
    pub fn read(data: &[u8], record: usize) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if word(record + 0x10)? != KIND {
            return None;
        }
        let (tune, clips) = (word(record + 4)? as usize, word(record + 8)? as usize);
        let half = |at: usize| Some(i16::from_le_bytes(data.get(tune + at..tune + at + 2)?.try_into().ok()?));
        let mut marks = [0; 11];
        for (at, mark) in marks.iter_mut().enumerate() {
            *mark = if at < 10 { i16::from(*data.get(tune + 0x12 + at)? as i8) } else { half(0x1C)? };
        }
        let list: [u8; CLIPS] = data.get(clips..clips + CLIPS)?.try_into().ok()?;
        Some(Self {
            gate: half(0)?.into(),
            before: half(2)?.into(),
            beyond: half(4)?.into(),
            needed: half(6)?.into(),
            fade: half(8)?.into(),
            ghost_frames: half(0xA)?.into(),
            flicker: [half(0xC)?.into(), half(0xE)?.into(), half(0x10)?.into()],
            marks,
            clips: list.map(|clip| clip as i8),
        })
    }
}

/// What he is in the middle of; nothing else happens meanwhile.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Busy {
    #[default]
    No,
    TurnsLeft,
    TurnsRight,
    /// The turn has ended; its last clip.
    Turned,
    /// A gate closed in front of him.
    Waits(u64),
    /// Under a gate: it falls on him, he struggles, it holds him until it breaks.
    ShutIn,
    Struggles,
    Held,
    BreaksOut,
    Melts,
    Hardens,
    Recoils,
}

/// Where he is when a gate closes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Shut {
    #[default]
    Away,
    Before,
    Beyond,
    Under,
}

/// What he remembers of the fight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Melchiah {
    traits: Traits,
    /// Where the marks are.
    places: [[i32; 3]; 11],
    /// The marks he walks about by.
    nodes: Vec<[i32; 3]>,
    /// Where he was at his last tick.
    at: [i32; 3],
    /// The gates that caught him.
    caught: i32,
    /// From solid, 0, to [`GHOST`].
    ghost: i32,
    solid_at: u64,
    /// What he last turned into a ghost for, and until when its light is on him.
    sieve: Option<Sieve>,
    glows_until: u64,
    busy: Busy,
    /// No blow counts before this.
    open_at: u64,
    walking: bool,
    /// Where he turns to in the cage.
    heading: Option<i64>,
    second_gate: bool,
    /// A gate was let go, and where he was then.
    closing: bool,
    shut: Shut,
    caged: bool,
    touching: bool,
    held: bool,
    freed: bool,
    /// The world is in the spectral realm, where he shows when he is a ghost. Whether no
    /// change of realm goes on, and whether one has begun and he can still be seen.
    spectral: bool,
    settled: bool,
    shifting: bool,
}

/// The distance the original estimates between two points.
fn far(from: [i32; 3], to: [i32; 3]) -> i64 {
    let mut parts = [0, 1, 2].map(|axis| (i64::from(from[axis]) - i64::from(to[axis])).abs());
    parts.sort_unstable();
    (parts[2] * 30 + parts[1] * 12 + parts[0] * 9) / 32
}

impl Melchiah {
    /// `None` when the level lacks the marks.
    pub fn new(traits: &Traits, marks: &[([i32; 3], u16)]) -> Option<Self> {
        let place = |number: i16| marks.iter().find(|(_, mark)| i32::from(*mark) == i32::from(number) | 0x1000).map(|(at, _)| *at);
        let mut places = [[0; 3]; 11];
        for (at, number) in places.iter_mut().zip(traits.marks) {
            *at = place(number)?;
        }
        Some(Self {
            traits: traits.clone(),
            places,
            nodes: marks.iter().filter(|(_, mark)| mark & 0xf000 == 0).map(|(at, _)| *at).collect(),
            at: [0; 3],
            caught: 0,
            ghost: 0,
            solid_at: 0,
            sieve: None,
            glows_until: 0,
            busy: Busy::No,
            open_at: 0,
            walking: false,
            heading: None,
            second_gate: false,
            closing: false,
            shut: Shut::Away,
            caged: false,
            touching: false,
            held: false,
            freed: false,
            spectral: false,
            settled: true,
            shifting: false,
        })
    }

    fn in_cage(&self, at: [i32; 3]) -> bool {
        far(self.places[8], at) < far(self.places[8], self.places[9])
    }

    /// The plane of the gate that is nearer: through its middle, facing the point
    /// beyond it.
    fn gate_near(&self, at: [i32; 3]) -> Option<Sieve> {
        let apart = |first: usize| [0, 1].map(|axis| i64::from(at[axis] - self.places[first][axis]).pow(2)).iter().sum::<i64>();
        let first = if apart(4) < apart(0) { 4 } else { 0 };
        let [middle, beyond] = [self.places[first], self.places[first + 3]];
        Sieve::facing([0, 1, 2].map(|axis| i64::from(beyond[axis]) - i64::from(middle[axis])), middle)
    }

    fn near_cage(&self, at: [i32; 3]) -> bool {
        far(self.places[8], at) < far(self.places[8], self.places[10])
    }

    /// Where the gate that closes now finds him.
    fn caught_at(&self, at: [i32; 3]) -> Shut {
        if self.ghost != 0 {
            return Shut::Away;
        }
        let first = if self.second_gate { 4 } else { 0 };
        let [middle, left, right, outside] = [0, 1, 2, 3].map(|mark| self.places[first + mark].map(i64::from));
        let to = |from: [i64; 3], to: [i64; 3]| [0, 1, 2].map(|axis| to[axis] - from[axis]);
        let dot = |a: [i64; 3], b: [i64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let through = to(middle, outside);
        let square = dot(through, through).max(1);
        let along = dot(to(middle, at.map(i64::from)), through);
        let depth = along / square.isqrt().max(1);
        let aside: [i64; 3] = [0, 1, 2].map(|axis| i64::from(at[axis]) - through[axis] * along / square - left[axis]);
        let width = to(left, right);
        let size = |part: [i64; 3]| far(part.map(|axis| axis as i32), [0; 3]);
        if dot(width, aside) < 0 || size(aside) >= size(width) {
            return Shut::Away;
        }
        let Traits { gate, before, beyond, .. } = self.traits;
        match depth {
            depth if depth.abs() < gate => Shut::Under,
            depth if depth < 0 && depth > -(gate + before) => Shut::Before,
            depth if depth > 0 && depth < gate + beyond => Shut::Beyond,
            _ => Shut::Away,
        }
    }

    /// One 1/30 s of the change to a ghost or back, with a random number. He
    /// flickers more the more gates have caught him. `true` when it is done.
    fn change(&mut self, to: i32, random: i64) -> bool {
        const MOST: i64 = 0x7fff;
        let (likely, unlikely) = match usize::try_from(self.caught - 1) {
            Err(_) => (0x3BBB, 0),
            Ok(times) => {
                let times = times.min(2);
                let part = self.traits.flicker[times] * MOST;
                let of = 30 * (times as i64 + 1);
                ((part + 0x37FF9) / of, part / of)
            }
        };
        let (up, down) = if to == 0 { (unlikely, likely) } else { (likely, unlikely) };
        let random = random % MOST;
        if random < up {
            self.ghost += 1;
        } else if MOST - random < down {
            self.ghost -= 1;
        }
        self.ghost = self.ghost.clamp(0, GHOST);
        self.ghost == to
    }

    /// Blows reach him: in the material realm when he is solid, in the spectral one when
    /// he is a ghost. Under a gate they do not.
    fn is_open(&self) -> bool {
        self.ghost == if self.spectral { GHOST } else { 0 } && !self.pinned()
    }

    /// A gate has him.
    fn pinned(&self) -> bool {
        matches!(self.busy, Busy::ShutIn | Busy::Struggles | Busy::Held | Busy::BreaksOut)
    }
}

impl MonsterBrain {
    /// Give Melchiah the marks of his lair and other monsters those they walk by,
    /// and tell Kain whether his weapon is there.
    pub fn lair(&mut self, marks: &[([i32; 3], u16)], armed: bool) {
        self.becomes_kain(marks, armed);
        self.becomes_zephon();
        self.becomes_rahab(marks);
        self.becomes_dumah(marks);
        self.cling.knows(marks);
        self.wander.route = self.setup.route.iter().filter_map(|&number| marks.iter().find(|(_, mark)| *mark as i16 == number).map(|(at, _)| *at)).collect();
        self.watched = marks.iter().find(|(_, mark)| self.setup.watches != 0 && *mark == u16::from(self.setup.watches)).map(|(at, _)| *at);
        let traits = self.setup.moves.as_ref().and_then(|moves| moves.melchiah.as_ref());
        self.melchiah = traits.and_then(|traits| Melchiah::new(traits, marks)).map(Box::new);
    }

    /// How many gates have wounded him. 0 for others.
    pub fn gashes(&self) -> i32 {
        self.melchiah.as_ref().map_or(0, |boss| boss.caught)
    }

    /// What the scripts of his lair see of him, and what they would after a gate
    /// is let go now: 1 the masher can kill him, 2 a gate caught him, 8 it holds
    /// him and he has struggled. Of Kain that he is beaten or waits, of Dumah that he is
    /// free.
    pub fn tells(&self, position: [i32; 3]) -> Option<[i32; 2]> {
        if let Some(beaten) = self.kain_tells().or_else(|| self.zephon_tells()).or_else(|| self.dumah_tells()) {
            return Some([beaten; 2]);
        }
        let boss = self.melchiah.as_ref()?;
        let ready = boss.caged && boss.caught >= boss.traits.needed && boss.ghost == 0;
        let bits = |shut| i32::from(ready) | if shut == Shut::Under { 2 } else { 0 } | if boss.held { 8 } else { 0 };
        Some([boss.shut, boss.caught_at(position)].map(bits))
    }

    /// `0x1000017`: what those scripts tell him. 0 he dies, 1 and 2 which gate is
    /// open, 3 it is let go, 4 it has broken.
    pub fn told(&mut self, what: i32, position: [i32; 3]) {
        self.kain_told(what);
        self.zephon_told(what);
        self.rahab_told(what);
        self.dumah_told(what);
        let Some(boss) = &mut self.melchiah else { return };
        match what {
            0 => {
                self.tear();
            }
            1 | 2 => boss.second_gate = what == 2,
            3 => (boss.shut, boss.closing) = (boss.caught_at(position), true),
            4 => boss.freed = true,
            _ => {}
        }
    }

    /// Whether he is a ghost, whom bars and gates do not stop. `None` for others.
    pub fn is_ghost(&self) -> Option<bool> {
        self.melchiah.as_ref().map(|boss| boss.ghost > 0 || boss.pinned())
    }

    /// Whether no wall pushes his body: Zephon and his legs are of one place, and
    /// Melchiah is not pushed while a gate has him.
    pub fn is_rooted(&self) -> bool {
        self.is_zephon() || self.is_leg() || self.melchiah.as_ref().is_some_and(|boss| boss.pinned())
    }

    /// The masher has him: he dies whoever holds him.
    pub fn is_crushed(&self) -> bool {
        self.melchiah.is_some() && matches!(self.state(), DYING | DEAD)
    }

    /// How transparent he is in the material realm and in the spectral one, where his
    /// ghost is what shows; 4096 for all. `None` for others.
    pub(super) fn haze_of_melchiah(&self) -> Option<[i32; 2]> {
        let boss = self.melchiah.as_ref()?;
        let haze = (boss.traits.fade * i64::from(boss.ghost) / i64::from(GHOST)) as i32;
        Some([haze, boss.traits.fade as i32 - haze])
    }

    /// Whether a blow does something to it, if only a flash. To Melchiah it does nothing
    /// while what Raziel's realm shows of him is not there.
    pub fn feels_blows(&self) -> bool {
        self.melchiah.as_ref().is_none_or(|boss| boss.is_open())
    }

    /// Whether blows that do nothing else are heard on him.
    pub fn rings(&self) -> bool {
        self.melchiah.is_some() && self.feels_blows()
    }

    /// As a change of realm begins he drops what he does, and stands until he is gone
    /// from sight.
    pub(super) fn melchiah_sees(&mut self, realm: &Realm) {
        let over = matches!(self.state(), DYING | DEAD);
        let Some(boss) = &mut self.melchiah else { return };
        let settled = realm.settled().is_some();
        let begins = boss.settled && !settled && !over;
        (boss.spectral, boss.settled) = (realm.world_plane() == Plane::Spectral, settled);
        boss.shifting = (boss.shifting || begins) && !settled && !fading::unseen(realm);
        if begins {
            self.switch(STANDING);
        }
    }

    /// The bars or the gate whose light is on him.
    pub fn sieve(&self) -> Option<Sieve> {
        let boss = self.melchiah.as_ref()?;
        boss.sieve.filter(|_| self.clock() < boss.glows_until)
    }

    /// He is among the bars, or not: he stays a ghost while he is.
    pub fn among_bars(&mut self, touching: bool) {
        if let Some(boss) = &mut self.melchiah {
            boss.touching = touching;
        }
    }

    /// `0x1000007` and `0x1000008`: solid, he runs into bars or a gate. He turns
    /// into a ghost; but once enough gates have caught him, those of the cage
    /// throw him back. `bars` is their plane, and nothing for a gate.
    pub fn meets_bars(&mut self, at: [i32; 3], bars: Option<Sieve>) {
        let clock = self.clock();
        let Some(boss) = &mut self.melchiah else { return };
        if boss.caged && boss.caught >= boss.traits.needed {
            if boss.busy != Busy::Recoils {
                (boss.busy, boss.walking) = (Busy::Recoils, false);
                boss.open_at = clock + ticks(NEXT_BLOW);
                self.play_action(HURT_BACK, false);
            }
        } else if boss.ghost == 0 && boss.busy == Busy::No {
            (boss.busy, boss.walking) = (Busy::Melts, false);
            (boss.sieve, boss.glows_until) = (bars.or_else(|| boss.gate_near(at)), 0);
            self.play_own(MELTS, false);
        }
    }

    /// A blow makes him flinch, no more: he has no health to lose. One who strikes does
    /// not.
    pub(super) fn flinches(&mut self) -> bool {
        let (clock, state) = (self.clock(), self.state());
        let Some(boss) = &mut self.melchiah else { return false };
        if !boss.is_open() || clock < boss.open_at || state == ATTACKING || matches!(state, DYING | DEAD) {
            return false;
        }
        boss.open_at = clock + ticks(NEXT_BLOW);
        self.switch(REELING);
        true
    }

    fn play_own(&mut self, clip: usize, looping: bool) {
        let clip = self.melchiah.as_ref().and_then(|boss| usize::try_from(boss.traits.clips[clip]).ok());
        if !self.play(clip, looping) {
            self.stand();
        }
    }

    fn clip_over(&self) -> bool {
        self.fight.play.is_none_or(|play| play.ended)
    }

    /// Go on with what he is in the middle of. `false` when it is nothing.
    fn goes_on(&mut self) -> bool {
        let (over, clock) = (self.clip_over(), self.clock());
        let Some(boss) = &mut self.melchiah else { return false };
        let turn = if boss.busy == Busy::TurnsLeft { QUARTER } else { -QUARTER };
        match boss.busy {
            Busy::No => return false,
            Busy::Waits(until) if clock < until => {}
            Busy::Held if !boss.freed => {}
            Busy::Held => {
                (boss.held, boss.freed, boss.busy) = (false, false, Busy::BreaksOut);
                self.play_own(BREAKS_OUT, false);
            }
            Busy::Melts | Busy::Hardens => self.changes(),
            Busy::Waits(_) => boss.busy = Busy::No,
            _ if !over => {}
            Busy::TurnsLeft | Busy::TurnsRight => {
                boss.busy = Busy::Turned;
                self.play_own(if turn > 0 { TURNED_LEFT } else { TURNED_RIGHT }, false);
                self.face(self.facing() + turn);
            }
            Busy::ShutIn => {
                boss.busy = Busy::Struggles;
                self.play_own(STRUGGLES, false);
            }
            Busy::Struggles => (boss.busy, boss.held, boss.freed) = (Busy::Held, true, false),
            Busy::Turned | Busy::BreaksOut | Busy::Recoils => boss.busy = Busy::No,
        }
        true
    }

    fn changes(&mut self) {
        let clock = self.clock();
        if !clock.is_multiple_of(2) {
            return;
        }
        let random = self.fight.random();
        let Some(boss) = &mut self.melchiah else { return };
        let to = if boss.busy == Busy::Melts { GHOST } else { 0 };
        if boss.change(to, random) {
            boss.busy = Busy::No;
            if to == GHOST {
                boss.solid_at = clock + ticks((boss.traits.ghost_frames * 33) as i16);
                boss.glows_until = clock + ticks(GLOWS);
            } else {
                boss.caged = boss.in_cage(boss.at);
                boss.glows_until = 0;
            }
        }
    }

    /// A ghost whose time is over turns solid where nothing touches him, whatever he is
    /// in the middle of.
    fn lingers(&mut self) {
        let clock = self.clock();
        let Some(boss) = &mut self.melchiah else { return };
        if boss.ghost == GHOST && !boss.touching && clock >= boss.solid_at {
            self.hardens();
        }
    }

    fn hardens(&mut self) {
        if let Some(boss) = &mut self.melchiah {
            (boss.busy, boss.walking) = (Busy::Hardens, false);
        }
        self.stand();
    }

    /// The entries that are not the common ones.
    pub(super) fn enter_as_melchiah(&mut self) {
        let state = self.state();
        let Some(boss) = &mut self.melchiah else { return };
        boss.walking = false;
        let changing = matches!(boss.busy, Busy::Melts | Busy::Hardens);
        match state {
            STANDING if !changing => boss.busy = Busy::No,
            PROWLING => self.runs_on(),
            // He strikes only while the realm does not change, and in the spectral one he
            // turns into a ghost for it.
            ATTACKING if !boss.settled => self.switch(FIGHTING),
            ATTACKING => boss.busy = if boss.spectral { Busy::Melts } else { Busy::No },
            _ => {}
        }
    }

    /// Run ahead, to turn when he is thrown back.
    fn runs_on(&mut self) {
        if let Some(boss) = &mut self.melchiah {
            (boss.heading, boss.busy, boss.walking) = (None, Busy::No, true);
        }
        self.play_action(RUN, true);
    }

    /// His tick in the states of his own table. `false` leaves it to the common
    /// ones.
    pub(super) fn melchiah_thinks(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) -> bool {
        let Some(boss) = &mut self.melchiah else { return false };
        boss.at = position;
        let state = self.state();
        match state {
            STANDING if self.goes_on() || self.melchiah.as_ref().is_some_and(|boss| boss.shifting) => {}
            HUNTING => self.hunts(position, prey, enemy),
            ATTACKING if enemy.is_none() => self.switch(STANDING),
            ATTACKING => {
                self.goes_on();
                act.damage = self.attack(position, prey);
                self.among_bars(false);
                if self.state() != ATTACKING && self.melchiah.as_ref().is_some_and(|boss| boss.ghost == GHOST) {
                    self.hardens();
                }
            }
            REELING => self.reels(position),
            FIGHTING => self.faces_him(position, prey, enemy),
            PROWLING => self.prowls(prey),
            WANDERING if self.goes_on() => {}
            WANDERING if self.melchiah.as_ref().is_some_and(|boss| boss.caged && !boss.in_cage(prey.position)) => self.switch(PROWLING),
            WANDERING => {
                self.picks_a_mark();
                self.lingers();
                return false;
            }
            _ => return false,
        }
        if matches!(state, HUNTING | FIGHTING | PROWLING | WANDERING) {
            self.lingers();
        }
        self.run_pending_entry();
        true
    }

    /// He walks about from mark to mark, in no order.
    fn picks_a_mark(&mut self) {
        if self.wander.goal.is_some() || self.entry_pending() {
            return;
        }
        let random = self.fight.random() as usize;
        let Some(boss) = &self.melchiah else { return };
        self.wander.goal = boss.nodes.get((random % boss.nodes.len().max(1)).saturating_sub(1)).copied();
    }

    fn reels(&mut self, position: [i32; 3]) {
        if self.take_entry() {
            self.react(position, false);
            if let Some(boss) = &mut self.melchiah {
                boss.walking = false;
            }
        }
        let over = self.clip_over();
        let Some(boss) = &mut self.melchiah else { return };
        if matches!(boss.busy, Busy::Melts | Busy::Hardens) {
            self.goes_on();
        } else {
            boss.busy = Busy::No;
        }
        if over {
            self.stand();
            self.switch(FIGHTING);
        }
    }

    /// He is in the cage and Raziel is well out of it.
    fn left_alone(&self, prey: &Prey) -> bool {
        self.melchiah.as_ref().is_some_and(|boss| boss.caged && !boss.near_cage(prey.position))
    }

    /// Which side a point is on, beyond `within`: 1 left, −1 right, 0 ahead.
    fn side_of(&self, position: [i32; 3], target: [i32; 3], within: i64) -> i64 {
        side(perception::facing_toward(position, target) - self.facing(), within)
    }

    fn turns_with_a_clip(&mut self, side: i64) {
        let (busy, clip) = if side > 0 { (Busy::TurnsLeft, TURN_LEFT) } else { (Busy::TurnsRight, TURN_RIGHT) };
        if let Some(boss) = &mut self.melchiah {
            (boss.busy, boss.walking) = (busy, false);
        }
        self.play_own(clip, false);
    }

    /// Turn a little, with the clip of that side.
    fn edges(&mut self, side: i64) {
        let clip = if side > 0 { EDGE_LEFT } else { EDGE_RIGHT };
        let Some(boss) = &mut self.melchiah else { return };
        (boss.busy, boss.walking) = (Busy::No, false);
        let anim = usize::try_from(boss.traits.clips[clip]).ok();
        if self.shown().map(|shown| shown.anim) != anim {
            self.play_own(clip, true);
        }
    }

    /// State 1: he turns to the next place of his path where he stands and then goes
    /// straight there. Without a path he stands.
    fn hunts(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        if self.goes_on() {
            return;
        }
        if self.left_alone(prey) {
            return self.switch(PROWLING);
        }
        if self.melchiah.as_mut().is_some_and(|boss| std::mem::take(&mut boss.closing)) {
            return self.is_shut_in();
        }
        let Some(record) = enemy else { return self.switch(STANDING) };
        let part = |axis: usize| i64::from(position[axis]) - i64::from(prey.position[axis]);
        let level = (position[2] - prey.position[2]).abs() < LEVEL;
        if approx_distance(part(0), part(1)) < self.reach() && level && record.senses & SEEN != 0 {
            return self.switch(FIGHTING);
        }
        let goal = match self.lead().unwrap_or(Lead::Goes(prey.position)) {
            Lead::Goes(place) => place,
            Lead::Looks | Lead::None => {
                self.melchiah.iter_mut().for_each(|boss| boss.walking = false);
                return self.stand();
            }
        };
        let wide = self.side_of(position, goal, WIDE_TURN);
        if wide != 0 {
            return self.turns_with_a_clip(wide);
        }
        self.turn_toward(position, goal);
        let walking = self.melchiah.as_ref().is_some_and(|boss| boss.walking);
        match self.side_of(position, goal, 0) {
            0 if walking => {}
            0 => {
                let walk = self.travel_of(WALK) + self.reach();
                self.play_action(if walk <= record.distance { RUN } else { WALK }, true);
                if let Some(boss) = &mut self.melchiah {
                    (boss.busy, boss.walking) = (Busy::No, true);
                }
            }
            side => self.edges(side),
        }
    }

    /// A gate was let go: it may have him.
    fn is_shut_in(&mut self) {
        let clock = self.clock();
        let Some(boss) = &mut self.melchiah else { return };
        match boss.shut {
            Shut::Under => {
                (boss.busy, boss.walking) = (Busy::ShutIn, false);
                boss.caught = (boss.caught + 1).min(boss.traits.needed);
                self.play_own(SHUT_IN, false);
            }
            Shut::Before => {
                (boss.busy, boss.walking) = (Busy::Waits(clock + ticks(WAITS)), false);
                self.stand();
            }
            Shut::Beyond | Shut::Away => {}
        }
    }

    /// State 13: he strikes, comes nearer or steps into aim.
    fn faces_him(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        if self.goes_on() {
            return;
        }
        if self.left_alone(prey) {
            return self.switch(PROWLING);
        }
        let Some(record) = enemy else { return self.switch(STANDING) };
        if record.distance >= self.reach() || record.senses & SEEN == 0 {
            return self.switch(HUNTING);
        }
        let verdict = self.weigh(position, prey, record);
        if matches!(verdict, Verdict::TooFar | Verdict::TooClose) {
            let walk = self.action(WALK);
            if self.shown().map(|shown| shown.anim) != walk {
                self.play_action(WALK, true);
            }
            if let Some(boss) = &mut self.melchiah {
                (boss.busy, boss.walking) = (Busy::No, true);
            }
            return;
        }
        let aside = self.side_of(position, prey.position, AIMED);
        self.turn_toward(position, prey.position);
        if aside != 0 {
            return self.edges(aside);
        }
        if verdict == Verdict::Attack && self.melchiah.as_ref().is_some_and(|boss| boss.ghost == 0) {
            return self.switch(ATTACKING);
        }
        self.stand();
        if let Some(boss) = &mut self.melchiah {
            (boss.busy, boss.walking) = (Busy::No, false);
        }
    }

    /// State 19: he runs until the bars throw him back, and then another way.
    fn prowls(&mut self, prey: &Prey) {
        if self.goes_on() {
            return;
        }
        let near = self.melchiah.as_ref().is_some_and(|boss| boss.near_cage(prey.position));
        let Some(boss) = &self.melchiah else { return };
        if boss.walking {
            if !boss.caged || near {
                self.switch(if boss.caged { FIGHTING } else { STANDING });
            }
            return;
        }
        let tame = boss.caught < boss.traits.needed;
        let heading = match boss.heading {
            Some(heading) => heading,
            None => (self.facing() + (self.fight.random() & 0x3ff)) & 0xfff,
        };
        if let Some(boss) = &mut self.melchiah {
            boss.heading = Some(heading);
        }
        match side(heading - self.facing(), CAGE_TURN) {
            0 => {
                self.turn_to(heading);
            }
            side => self.turns_with_a_clip(side),
        }
        if tame || heading == self.facing() {
            self.runs_on();
        }
    }
}

/// On which side an angle is, beyond `within`: 1 left, −1 right, 0 neither.
fn side(off: i64, within: i64) -> i64 {
    let off = off & 0xfff;
    let off = if off > 0x800 { off - 0x1000 } else { off };
    if off.abs() > within { off.signum() } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_fight::tests::fighter;
    use crate::engine::monster_hurt::Blow;

    /// Gates at `y = -5000` and `y = 5000`, a cage of 1500 around the origin and
    /// a mark 2000 away.
    const MARKS: [([i32; 3], u16); 11] = [
        ([0, -5000, 0], 0x1001),
        ([-600, -5000, 0], 0x1002),
        ([600, -5000, 0], 0x1003),
        ([0, -6000, 0], 0x1004),
        ([0, 5000, 0], 0x1005),
        ([-600, 5000, 0], 0x1006),
        ([600, 5000, 0], 0x1007),
        ([0, 6000, 0], 0x1008),
        ([0, 0, 0], 0x1009),
        ([1500, 0, 0], 0x100A),
        ([2000, 0, 0], 0x100B),
    ];

    fn boss() -> MonsterBrain {
        let mut brain = fighter(0);
        let traits = Traits {
            gate: 500,
            before: 600,
            beyond: 800,
            needed: 2,
            fade: 3072,
            ghost_frames: 60,
            flicker: [6, 12, 18],
            marks: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            clips: [0; CLIPS],
        };
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].combat.as_mut().expect("combat").health = 0;
        moves.melchiah = Some(traits);
        brain.lair(&MARKS, false);
        assert!(brain.melchiah.is_some());
        brain
    }

    fn prey(position: [i32; 3]) -> Prey {
        Prey { position, sight_point: position, silent: false, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    /// Let him think where he stands, and say after how many ticks `until` held.
    fn wait(brain: &mut MonsterBrain, at: [i32; 3], him: [i32; 3], until: impl Fn(&MonsterBrain) -> bool) -> usize {
        for tick in 0..3000 {
            if until(brain) {
                return tick;
            }
            brain.think(at, &prey(him), None, &CollisionMesh::default());
        }
        panic!("never");
    }

    fn of(brain: &MonsterBrain) -> &Melchiah {
        brain.melchiah.as_ref().expect("him")
    }

    const BLOW: Blow = Blow { from: [0, -500, 0], damage: 0x1000, push_distance: 300, push_frames: 4, fire: false };

    #[test]
    fn every_blow_on_him_is_heard() {
        let mut brain = boss();
        assert!(brain.take_blow([0; 3], BLOW) && brain.rings());
        assert!(!brain.take_blow([0; 3], BLOW) && brain.rings(), "though he does not flinch");
    }

    #[test]
    fn a_level_without_the_marks_has_a_common_monster() {
        let mut brain = boss();
        brain.lair(&MARKS[..10], false);
        assert!(brain.melchiah.is_none());
        assert_eq!((brain.tells([0; 3]), brain.is_ghost()), (None, None));
    }

    #[test]
    fn bars_turn_him_into_a_ghost_until_he_is_past_them() {
        let mut brain = boss();
        let far_away = [0, -9000, 0];
        let bars = Sieve::facing([-7, 0, 0], [1300, 0, 0]);
        brain.meets_bars([1400, 0, 0], bars);
        assert_eq!((brain.is_ghost(), brain.sieve()), (Some(false), None), "it takes a while");
        wait(&mut brain, [1400, 0, 0], far_away, |brain| of(brain).ghost == GHOST && of(brain).busy == Busy::No);
        assert_eq!((brain.is_ghost(), brain.faint()), (Some(true), 3072));
        assert_eq!(brain.sieve(), Some(Sieve { normal: [-4096, 0, 0], at: [1300, 0, 0] }));
        assert!(!brain.take_blow([1400, 0, 0], BLOW), "nothing hits a ghost");
        // Among the bars he goes on being one; out of them for 1980 ms, not.
        brain.switch(HUNTING);
        for _ in 0..400 {
            brain.among_bars(true);
            brain.think([1400, 0, 0], &prey(far_away), None, &CollisionMesh::default());
            brain.switch(HUNTING);
        }
        assert_eq!(of(&brain).ghost, GHOST);
        assert!(brain.sieve().is_some(), "7 seconds have not gone by");
        brain.among_bars(false);
        for _ in 0..300 {
            brain.think([1000, 0, 0], &prey(far_away), None, &CollisionMesh::default());
            if brain.state() != PROWLING {
                brain.switch(HUNTING);
            }
        }
        assert_eq!((brain.is_ghost(), brain.sieve()), (Some(false), None));
        assert!(of(&brain).caged, "he is solid again inside the cage");
        assert_eq!(brain.state(), PROWLING, "and left alone there");
    }

    #[test]
    fn a_gate_lights_him_at_its_middle() {
        let brain = boss();
        let near = |at| of(&brain).gate_near(at).expect("a gate");
        assert_eq!(near([200, -4500, 0]).at, of(&brain).places[0]);
        let second = near([200, 4500, 0]);
        assert_eq!(second.at, of(&brain).places[4]);
        assert_eq!(second.normal.map(|side| i64::from(side).pow(2)).iter().sum::<i64>(), 4096 * 4096);
    }

    #[test]
    fn a_gate_that_is_let_go_catches_only_who_is_under_it() {
        let brain = boss();
        let shut = |at| of(&brain).caught_at(at);
        assert_eq!(shut([0, -5000, 0]), Shut::Under);
        assert_eq!(shut([300, -5499, 0]), Shut::Under);
        assert_eq!(shut([0, -4100, 0]), Shut::Before);
        assert_eq!(shut([0, -6200, 0]), Shut::Beyond);
        assert_eq!(shut([0, -3800, 0]), Shut::Away);
        assert_eq!(shut([-700, -5000, 0]), Shut::Away, "beside it");
        assert_eq!(shut([0, 5000, 0]), Shut::Away, "the other gate");
        assert_eq!(brain.tells([0, -5000, 0]), Some([0, 2]));
    }

    #[test]
    fn a_gate_holds_him_until_it_breaks_and_counts() {
        let mut brain = boss();
        let (at, him) = ([0, 5100, 0], [0, 9000, 0]);
        brain.told(2, at);
        brain.told(3, at);
        assert_eq!(brain.tells(at).expect("him")[0], 2);
        brain.switch(HUNTING);
        wait(&mut brain, at, him, |brain| of(brain).busy == Busy::Held);
        assert_eq!((brain.tells(at).expect("him")[0], of(&brain).caught), (2 | 8, 1));
        assert!(brain.is_rooted(), "no wall pushes him out of it");
        assert!(!brain.take_blow(at, BLOW));
        for _ in 0..500 {
            brain.think(at, &prey(him), None, &CollisionMesh::default());
        }
        assert_eq!(of(&brain).busy, Busy::Held, "nothing else frees him");
        brain.told(4, at);
        wait(&mut brain, at, him, |brain| of(brain).busy == Busy::No);
        assert_eq!(brain.tells(at).expect("him")[0] & 8, 0);
        assert!(!brain.is_rooted());
    }

    #[test]
    fn after_two_gates_the_cage_keeps_him_and_the_masher_kills_him() {
        let mut brain = boss();
        let him = [0, -9000, 0];
        let boss = brain.melchiah.as_mut().expect("him");
        (boss.caught, boss.caged) = (2, true);
        assert_eq!(brain.tells([0; 3]).expect("him")[0], 1);
        brain.switch(PROWLING);
        brain.run_pending_entry();
        let before = brain.facing();
        brain.meets_bars([0; 3], None);
        assert_eq!((of(&brain).busy, brain.is_ghost()), (Busy::Recoils, Some(false)));
        wait(&mut brain, [0; 3], him, |brain| of(brain).walking);
        assert_ne!(brain.facing(), before, "he runs on another way");
        brain.told(0, [0; 3]);
        assert!(brain.is_crushed());
        wait(&mut brain, [0; 3], him, MonsterBrain::breaks);
        assert_eq!(brain.soul(), None, "he leaves no soul to eat");
    }

    #[test]
    fn in_the_spectral_realm_it_is_his_ghost_that_is_there() {
        let mut brain = boss();
        brain.sees_realm(&Realm::settled_spectral(), true);
        assert!(brain.is_in(true) && brain.is_in(false));
        assert_eq!(brain.haze(&Realm::settled_spectral()), 3072, "his body hardly shows");
        assert!(!brain.take_blow([0; 3], BLOW) && !brain.feels_blows(), "nor is it there to be hit");
        // He turns into a ghost to strike.
        brain.switch(ATTACKING);
        brain.run_pending_entry();
        assert_eq!(of(&brain).busy, Busy::Melts);
        wait(&mut brain, [0; 3], [0, -500, 0], |brain| of(brain).ghost == GHOST);
        assert_eq!(brain.haze(&Realm::settled_spectral()), 0);
        assert!(brain.feels_blows() && brain.rings());
        brain.switch(FIGHTING);
        assert!(brain.take_blow([0; 3], BLOW));
        assert_eq!(brain.sieve(), None, "no bars, no light");
    }

    #[test]
    fn he_waits_while_the_realm_changes() {
        let mut brain = boss();
        let mut realm = Realm::default();
        brain.switch(HUNTING);
        brain.sees_realm(&realm, true);
        realm.request_shift();
        let mut stood = 0;
        while realm.settled().is_none() {
            realm.step(crate::engine::realm::TICK_TIME_MULT);
            brain.sees_realm(&realm, true);
            brain.think([0; 3], &prey([0, -500, 0]), None, &CollisionMesh::default());
            stood += usize::from(of(&brain).shifting);
            assert!(!of(&brain).shifting || brain.state() == STANDING);
            assert_ne!(brain.state(), ATTACKING);
        }
        assert!(stood > 5 && !of(&brain).shifting && of(&brain).spectral);
    }

    #[test]
    fn unaware_he_walks_from_mark_to_mark() {
        let mut brain = boss();
        brain.melchiah.as_mut().expect("him").nodes = vec![[3000, 0, 0], [0, 3000, 0]];
        let walls = CollisionMesh::default();
        let mut goals = std::collections::BTreeSet::new();
        for _ in 0..40 {
            brain.switch(WANDERING);
            brain.run_pending_entry();
            brain.think([0; 3], &prey([0, -90_000, 0]), None, &walls);
            goals.extend(brain.wander.goal);
        }
        assert_eq!(goals.len(), 1, "the last mark is never drawn of two");
        brain.melchiah.as_mut().expect("him").caged = true;
        brain.think([0; 3], &prey([0, -90_000, 0]), None, &walls);
        assert_eq!(brain.state(), PROWLING, "in the cage he runs");
    }

    #[test]
    fn he_stands_while_his_way_is_looked_for() {
        let mut brain = boss();
        brain.refresh_senses([0; 3], &prey([0, -3000, 0]), &CollisionMesh::default());
        brain.switch(HUNTING);
        brain.run_pending_entry();
        assert_eq!(brain.seeks([0; 3], &prey([0, -3000, 0])), Some([0, -3000, 0]));
        brain.waits_for_a_path();
        brain.think([0; 3], &prey([0, -3000, 0]), None, &CollisionMesh::default());
        assert!(!of(&brain).walking && brain.state() == HUNTING);
    }

    #[test]
    fn a_blow_makes_him_flinch_once_in_seven_seconds() {
        let mut brain = boss();
        assert!(brain.take_blow([0; 3], BLOW));
        assert_eq!(brain.state(), REELING);
        assert!(!brain.take_blow([0; 3], BLOW));
        wait(&mut brain, [0; 3], [0, -500, 0], |brain| brain.state() != REELING);
        for _ in 0..416 {
            brain.think([0; 3], &prey([0, -500, 0]), None, &CollisionMesh::default());
        }
        brain.switch(STANDING);
        assert!(brain.take_blow([0; 3], BLOW));
    }
}

//! Kain at the Pillars, with the Soul Reaver in his hand, and in the Chronoplast
//! without it (`docs/notes/kain.md`):
//! what the function table of his kind does instead of the common states of
//! [`MonsterBrain`].

use crate::engine::fading::ALL;
use crate::engine::glows::Shape;
use crate::engine::live::LiveId;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::MonsterAct;
use crate::engine::perception::{self, Prey};
use crate::engine::player_health::approx_distance;
use crate::engine::realm::Realm;
use crate::engine::rumble::{FRAME as SHAKES, Shock};

/// The model flags of his kind.
pub const KIND: u32 = 0x10002;
/// The weapon that makes this his first fight.
pub const WEAPON: &str = "matsrevr";

/// The bones his weapon hangs from: at first, and once he has drawn it.
const SHEATH: usize = 14;
const DRAWN: usize = 0x24;

const VANISHING: i32 = 1;
const STANDING: i32 = 2;
const FIRING: i32 = 6;
const STRUCK: i32 = 8;
const CHARGING: i32 = 13;

/// Two ticks make a frame of 1/30 s.
const FRAME: u64 = 2;
/// How long the light takes to reach a victim it cannot miss, in frames.
const STRIKES: i16 = 5;
/// Faster than this in a frame, he does not get away from the light.
const RUNS: i64 = 10;
/// The light burns him within this of a point of his body.
const BURNS: i64 = 300;

/// The clip of his model that Raziel plays while the light burns him.
pub const BURNED_CLIP: usize = 20;

/// How long a blow that does not count stops him, in frames.
const SHRUGS: i16 = 40;

/// What the pad feels as he is struck and as the light leaves him.
const JOLT: Shock = Shock::light(1, 2 * SHAKES);

/// Places in [`Traits::clips`]: the last two are the first clips of the blows that
/// count, in his first fight and in the last one.
const SHRUG: usize = 0;
const IDLE: usize = 1;
const COMES: usize = 2;
const GOES: usize = 3;
const HURT: usize = 4;
const HURT_LAST: usize = 7;
const CLIPS: usize = 10;

/// His attacks: the three lights from near, the one from afar, the same two in his
/// last fight, and the one that a scene asks for.
const NEAR: usize = 0;
const FAR: usize = 1;
const LAST: usize = 2;
const ASKED: usize = 4;
/// Those from afar.
pub const FROM_AFAR: [usize; 2] = [FAR, LAST + FAR];
const CHARGES: usize = 6;

/// What his model says about the fight. Times are in frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Traits {
    /// The blows that end it.
    pub blows: usize,
    /// He fades away, is gone and fades in.
    pub fades_out: i16,
    pub gone: i16,
    pub fades_in: i16,
    /// How long he fires, and how long the light from afar flies.
    pub fires: i16,
    pub flies: i16,
    /// Nearer than this he uses three lights.
    pub near: i64,
    /// With his victim farther than this from the middle, he goes there.
    pub far: i64,
    /// How long the light from afar is.
    pub length: i64,
    /// How long he charges after each blow, here and in his last fight.
    pub charges: [i16; CHARGES],
    pub clips: [i8; CLIPS],
    /// The bone of the hand with the weapon, and where it is as he fires afar in
    /// each fight, in each of the clips of the attack.
    pub drawn: usize,
    pub hands: [Vec<Hand>; 2],
}

/// Where a bone is in each key of a clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hand {
    /// The animation record of the clip, and the time of a key.
    pub anim: usize,
    pub key_time: i64,
    pub at: Vec<[i32; 3]>,
}

impl Traits {
    /// Read them behind the monster record at `record`.
    pub fn read(data: &[u8], record: usize) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if word(record + 0x10)? != KIND {
            return None;
        }
        let (tune, clips) = (word(record + 4)? as usize, word(record + 8)? as usize);
        let half = |at: usize| Some(i16::from_le_bytes(data.get(tune + 2 * at..tune + 2 * at + 2)?.try_into().ok()?));
        let mut charges = [0; CHARGES];
        for (at, charge) in charges.iter_mut().enumerate() {
            *charge = half(9 + at)?;
        }
        let list: [u8; CLIPS] = data.get(clips..clips + CLIPS)?.try_into().ok()?;
        Some(Self {
            blows: usize::try_from(half(0)?).ok()?,
            fades_out: half(1)?,
            gone: half(2)?,
            fades_in: half(3)?,
            fires: half(4)?,
            flies: half(5)?,
            near: half(6)?.into(),
            far: half(7)?.into(),
            length: half(8)?.into(),
            charges,
            clips: list.map(|clip| clip as i8),
            drawn: usize::from(*data.get(record + DRAWN)?),
            hands: [Vec::new(), Vec::new()],
        })
    }
}

/// How far he is with leaving one place for another.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Leap {
    #[default]
    Leaves,
    FadesOut,
    Gone,
    /// Gone until a scene calls him back.
    Waits,
    FadesIn,
    There,
}

/// How far he is with the light he throws.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Shot {
    #[default]
    Aims,
    Flies,
    Lands,
    Holds,
}

/// Where a light ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    At([i32; 3]),
    /// At a bone of what he fires at, any but the first, by a number of chance.
    Bone(u32),
}

/// The light from his weapon now: its bone, where it ends and which of the
/// effects of his model it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rays {
    pub bone: usize,
    pub ends: Vec<End>,
    pub effect: u8,
    /// How much of the way to the bones it still has to go, of how much.
    pub to_go: (i64, i64),
    /// The object whose bones they are, if not Raziel.
    pub target: Option<LiveId>,
}

impl Rays {
    /// The ends, when the light leaves `hand` and `bones` are those it goes to.
    pub fn tips(&self, hand: [i32; 3], bones: &[[i32; 3]]) -> Vec<[i32; 3]> {
        let (left, whole) = self.to_go;
        let tip = |end: &End| match *end {
            End::At(at) => Some(at),
            End::Bone(number) => {
                let others = (bones.len().max(1) - 1) as u32;
                let bone = if others == 0 { 0 } else { number % others + 1 };
                Some(between(*bones.get(bone as usize)?, hand, left, whole))
            }
        };
        self.ends.iter().filter_map(tip).collect()
    }
}

/// What he sounds like as long as he does it: number, pitch, volume and reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drone {
    pub sound: u16,
    pub pitch: i32,
    pub volume: i32,
    pub reach: u16,
    /// It changes, and begins again if it has run out.
    pub grows: bool,
}

/// The light around his hand with `left` of 4096 of the time to go.
pub fn halo(at: [i32; 3], left: i64) -> Shape {
    let left = left as f32 / 4096.0;
    Shape::Halo { at: at.map(|side| side as f32), radii: [128.0 * left, 64.0 + 960.0 * left], colour: [0x1F, 0x1F, 0xBF] }
}

/// What he does that is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Goes,
    Comes,
    Shrugs,
}

/// What he remembers of the fight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kain {
    traits: Traits,
    /// He has his weapon: his first fight.
    armed: bool,
    /// The marks of the level of the fight, while his victim is in it, and those of
    /// his own level.
    marks: Vec<([i32; 3], u16)>,
    home: Vec<([i32; 3], u16)>,
    /// The blows that counted.
    hurt: usize,
    beaten: bool,
    /// The Soul Reaver gave the last blow, and that blow counts.
    reaver: bool,
    counts: bool,
    /// The scripts have not yet answered a blow that counted.
    waits: bool,
    /// Which four marks he goes to.
    round: u16,
    /// He leaves until a scene calls him, is doing so, and has been called.
    goes: bool,
    out: bool,
    called: bool,
    /// What a scene has him fire at.
    target: Option<(LiveId, [i32; 3])>,
    /// What he does that is heard.
    heard: Option<Heard>,
    leap: Leap,
    /// The time of what he is doing is over.
    until: u64,
    shot: Shot,
    /// His victim cannot miss the light: three from near, or on the run.
    near: bool,
    running: bool,
    /// Where the light from afar goes.
    aim: [i32; 3],
    rays: Option<Rays>,
    /// The bones the near lights end at, and which changes next and when.
    bones: [Option<u32>; 3],
    next: usize,
    changes: u64,
    /// What the pad feels of him.
    jolt: Option<Shock>,
    /// The realms do not change.
    settled: bool,
    /// Where his victim was in the last two ticks.
    was: [[i32; 3]; 2],
    /// What a scene asked: to fire until it says so, and to go for good.
    asked: bool,
    stops: bool,
    leaves: bool,
    drawn: bool,
    left: bool,
}

/// The distance the original estimates between two points.
fn far(from: [i32; 3], to: [i32; 3]) -> i64 {
    let mut parts = [0, 1, 2].map(|axis| (i64::from(from[axis]) - i64::from(to[axis])).abs());
    parts.sort_unstable();
    (parts[2] * 30 + parts[1] * 12 + parts[0] * 9) / 32
}

fn flat(from: [i32; 3], to: [i32; 3]) -> i64 {
    approx_distance(i64::from(from[0]) - i64::from(to[0]), i64::from(from[1]) - i64::from(to[1]))
}

fn frames(count: i16) -> u64 {
    u64::try_from(count).unwrap_or(0) * FRAME
}

/// The point `part` of `whole` along the way between two others.
fn between(from: [i32; 3], to: [i32; 3], part: i64, whole: i64) -> [i32; 3] {
    [0, 1, 2].map(|axis| from[axis] + ((i64::from(to[axis]) - i64::from(from[axis])) * part / whole.max(1)) as i32)
}

/// The point of a line that is nearest to `point`.
fn nearest(from: [i32; 3], to: [i32; 3], point: [i32; 3]) -> [i32; 3] {
    let way = [0, 1, 2].map(|axis| i64::from(to[axis]) - i64::from(from[axis]));
    let off = [0, 1, 2].map(|axis| i64::from(point[axis]) - i64::from(from[axis]));
    let dot = |a: [i64; 3], b: [i64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let whole = dot(way, way).max(1);
    let part = dot(way, off).clamp(0, whole) * 0x1000 / whole;
    between(from, to, part, 0x1000)
}

impl Kain {
    pub fn new(traits: &Traits, armed: bool, marks: &[([i32; 3], u16)]) -> Self {
        Self {
            traits: traits.clone(),
            armed,
            marks: Vec::new(),
            home: marks.to_vec(),
            hurt: 0,
            beaten: false,
            reaver: false,
            counts: false,
            waits: false,
            round: 0,
            goes: false,
            out: false,
            called: false,
            target: None,
            heard: None,
            leap: Leap::There,
            until: 0,
            shot: Shot::Aims,
            near: false,
            running: false,
            aim: [0; 3],
            rays: None,
            bones: [None; 3],
            next: 0,
            changes: 0,
            jolt: None,
            settled: true,
            was: [[0; 3]; 2],
            asked: false,
            stops: false,
            leaves: false,
            drawn: false,
            left: false,
        }
    }

    /// How long he charges now.
    fn charges(&self) -> i16 {
        let last = if self.armed { 0 } else { self.traits.blows };
        self.traits.charges.get(self.hurt + last).copied().unwrap_or(0)
    }

    /// The place he goes to: the first mark when his victim is far from it, or
    /// else the one of the first four that is farthest from his victim. In his last
    /// fight, the farthest of the four of this round.
    fn place_far_from(&self, prey: [i32; 3]) -> Option<[i32; 3]> {
        let of = |number: u16| self.marks.iter().find(|(_, mark)| *mark == number).map(|(at, _)| *at);
        if let Some(middle) = of(1).filter(|middle| self.armed && flat(*middle, prey) >= self.traits.far) {
            return Some(middle);
        }
        let four = 4 * self.round + 1..=4 * self.round + 4;
        let four = self.marks.iter().filter(|(_, mark)| four.contains(mark)).map(|(at, _)| *at);
        four.fold(None, |best: Option<[i32; 3]>, at| if best.is_none_or(|best| flat(at, prey) > flat(best, prey)) { Some(at) } else { best })
    }

    /// Where his hand is at `time` of the clip `anim`, or as the clips of the light end.
    fn hand(&self, position: [i32; 3], facing: i64, (anim, time): (usize, i64)) -> [i32; 3] {
        let hands = &self.traits.hands[usize::from(!self.armed)];
        let now = hands.iter().find(|hand| hand.anim == anim).and_then(|hand| hand.at.get(usize::try_from(time / hand.key_time.max(1)).ok()?));
        let at = now.or_else(|| hands.last()?.at.last()).copied().unwrap_or_default();
        perception::body_point(position, at, facing)
    }

    /// The bone his weapon hangs from.
    pub fn grip(&self) -> usize {
        if self.drawn { self.traits.drawn } else { SHEATH }
    }

    /// How far the light in the air still has to go, of how much.
    fn to_go(&self, clock: u64) -> (i64, i64) {
        let whole = frames(if self.near { STRIKES } else { self.traits.flies }) as i64;
        let ends = self.until as i64 - frames(self.traits.fires) as i64;
        ((ends - clock as i64 + whole).clamp(0, whole), whole)
    }

    /// The light of this tick, by a number of chance. `true` when it reaches his victim.
    fn shines(&mut self, clock: u64, hand: [i32; 3], bone: usize, prey: &Prey, chance: u32) -> bool {
        let (left, whole) = self.to_go(clock);
        let effect = u8::from(!self.near) + if self.armed { 0 } else { 2 };
        let target = self.target.map(|(target, _)| target);
        let to_go = (left, whole);
        if self.near && clock >= self.changes {
            self.bones[self.next] = Some(chance);
            (self.next, self.changes) = ((self.next + 1) % self.bones.len(), clock + frames(STRIKES));
        }
        if self.near || self.running {
            let ends = if self.near { self.bones.iter().flatten().map(|bone| End::Bone(*bone)).collect() } else { vec![End::Bone(0)] };
            self.rays = Some(Rays { bone, ends, effect, to_go, target });
            return left < 1;
        }
        let way = [0, 1, 2].map(|axis| i64::from(self.aim[axis]) - i64::from(hand[axis]));
        let long = way.iter().map(|side| side * side).sum::<i64>().isqrt().max(1);
        let reach = self.traits.length * (whole - left) / whole;
        let tip = [0, 1, 2].map(|axis| hand[axis] + (way[axis] * reach / long) as i32);
        let hits = far(nearest(hand, tip, prey.position), prey.sight_point) < BURNS;
        if hits {
            self.running = true;
            self.until = clock + frames(self.traits.fires) - frames(self.traits.flies);
        }
        self.rays = Some(Rays { bone, ends: vec![End::At(if hits { prey.sight_point } else { tip })], effect, to_go, target });
        hits
    }
}

impl MonsterBrain {
    /// Kain, whose last fight, without his weapon, has other rules. `marks` are those
    /// of his level.
    pub(super) fn becomes_kain(&mut self, marks: &[([i32; 3], u16)], armed: bool) {
        let traits = self.setup.moves.as_ref().and_then(|moves| moves.kain.as_ref());
        self.kain = traits.map(|traits| Box::new(Kain::new(traits, armed, marks)));
        if self.kain.is_some() {
            self.stand();
            self.switch(STANDING);
        }
    }

    /// Kain as he is, for what shows him.
    pub fn kain(&self) -> Option<&Kain> {
        self.kain.as_deref()
    }

    /// The marks of the level where the fight is, while his victim is there.
    pub fn sees_marks(&mut self, marks: impl FnOnce() -> Vec<([i32; 3], u16)>) {
        if let Some(boss) = self.kain.as_mut().filter(|boss| boss.armed) {
            boss.marks = marks();
        }
    }

    /// Whether his victim is in his own level, where his last fight is.
    pub fn is_home(&mut self, home: bool) {
        if let Some(boss) = self.kain.as_mut().filter(|boss| !boss.armed && boss.marks.is_empty() == home) {
            boss.marks = if home { boss.home.clone() } else { Vec::new() };
        }
    }

    /// The Soul Reaver touches him: only that counts in his last fight.
    pub fn feels_the_reaver(&mut self) {
        if let Some(boss) = &mut self.kain {
            boss.reaver = true;
        }
    }

    /// As a change of realm begins he drops what he does.
    pub fn kain_sees(&mut self, realm: &Realm) {
        let Some(boss) = &mut self.kain else { return };
        let settled = realm.settled().is_some();
        if std::mem::replace(&mut boss.settled, settled) && !settled {
            boss.rays = None;
            self.switch(STANDING);
        }
    }

    /// A scene takes him: he stops charging or going from place to place.
    pub(super) fn kain_held(&mut self) {
        if self.kain.is_some() && matches!(self.state(), VANISHING | CHARGING) {
            self.switch(STANDING);
        }
    }

    /// What the pad feels of him since the last call.
    pub fn takes_jolt(&mut self) -> Option<Shock> {
        self.kain.as_mut()?.jolt.take()
    }

    /// The sound that lasts as long as it does something: he charges or fires, another drowns.
    pub fn drone(&self) -> Option<Drone> {
        let Some(boss) = self.kain.as_ref() else { return self.chokes() };
        match self.state() {
            _ if self.entry_pending() => None,
            CHARGING => {
                let left = self.charge()?.1 as i32;
                Some(Drone { sound: 0x18E, pitch: 100 - 300 * left / 0x1000, volume: 100 - 70 * left / 0x1000, reach: 32000, grows: true })
            }
            FIRING if boss.shot != Shot::Aims => Some(Drone { sound: 0x18D, pitch: 0, volume: 100, reach: 0x7FFA, grows: false }),
            _ => None,
        }
    }

    /// What is heard of him since the last call.
    pub fn takes_heard(&mut self) -> Option<Heard> {
        self.kain.as_mut()?.heard.take()
    }

    /// What scripts see of him: 1 once he is beaten, and in his last fight 2 while a
    /// blow that counted waits for them.
    pub(super) fn kain_tells(&self) -> Option<i32> {
        self.kain.as_ref().map(|boss| i32::from(boss.beaten) | if boss.waits { 2 } else { 0 })
    }

    /// A scene has him fire at this place until it says so.
    pub fn told_to_fire_at(&mut self, target: LiveId, at: [i32; 3]) {
        if let Some(boss) = &mut self.kain {
            (boss.asked, boss.target) = (true, Some((target, at)));
            self.switch(FIRING);
        }
    }

    /// `0x1000017`: what scripts tell him. 0 he goes for good, 1 the fight goes on at
    /// the next four marks, 2 he draws his weapon, 3 he fires at Raziel until 4, 5 he
    /// comes back, 6 he leaves until then, 7 it begins again.
    pub(super) fn kain_told(&mut self, what: i32) {
        let Some(boss) = &mut self.kain else { return };
        match what {
            0 => {
                boss.leaves = true;
                self.switch(STANDING);
            }
            1 => {
                boss.round += u16::from(boss.waits);
                boss.waits = false;
            }
            2 => boss.drawn = true,
            3 => {
                (boss.asked, boss.target) = (true, None);
                self.switch(FIRING);
            }
            // He obeys it once the light is out.
            4 => boss.stops = true,
            5 => boss.called = true,
            6 => {
                boss.goes = true;
                self.switch(STANDING);
            }
            7 => (boss.round, boss.hurt, boss.beaten) = (0, 0, false),
            _ => {}
        }
    }

    /// He does what a scene asked, though it holds him, and it stops neither a blow nor
    /// the light.
    pub fn obeys(&self) -> bool {
        self.kain.as_ref().is_some_and(|boss| boss.asked || boss.leaves || boss.goes || boss.out) || self.kain.is_some() && matches!(self.state(), STRUCK | FIRING)
    }

    /// He cannot be seen: he is between two places.
    pub fn vanished(&self) -> bool {
        self.kain.as_ref().is_some_and(|boss| boss.left || matches!(boss.leap, Leap::Gone | Leap::Waits))
    }

    /// He has gone for good.
    pub fn has_left(&self) -> bool {
        self.kain.as_ref().is_some_and(|boss| boss.left)
    }

    /// The light of his weapon.
    pub fn rays(&self) -> Option<&Rays> {
        self.kain.as_ref()?.rays.as_ref()
    }

    /// The light that closes around his hand as he charges: the bone, and how
    /// much of the time is left, 4096 for all.
    pub fn charge(&self) -> Option<(usize, i64)> {
        let boss = self.kain.as_ref().filter(|_| self.state() == CHARGING && !self.entry_pending())?;
        let bone = usize::from(self.setup.moves.as_ref()?.attacks.get(if boss.armed { NEAR } else { LAST })?.bone);
        let whole = frames(boss.charges()).max(1);
        Some((bone, (boss.until.saturating_sub(self.clock()) * 0x1000 / whole) as i64))
    }

    /// A blow. `None` when it is not him. It only counts while he charges or
    /// fires, and in his last fight if it is of the Soul Reaver: he flinches, and the
    /// third one beats him.
    pub(super) fn kain_struck(&mut self) -> Option<bool> {
        let open = matches!(self.state(), CHARGING | FIRING);
        let boss = self.kain.as_mut()?;
        boss.counts = open && (boss.armed || boss.reaver);
        boss.reaver = false;
        let counts = boss.counts;
        if open {
            self.switch(STRUCK);
        }
        Some(counts)
    }

    /// His tick. `false` for others.
    pub(super) fn kain_thinks(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) -> bool {
        if self.kain.is_none() {
            return false;
        }
        if self.take_entry() {
            self.kain_enters(position, prey);
        }
        act.step = [0; 2];
        match self.state() {
            VANISHING => self.leaps(position, prey, act),
            STANDING => self.stands_by(position, prey, act),
            CHARGING => self.charges_up(position, prey),
            FIRING => self.fires(position, prey, act),
            STRUCK => self.recovers(),
            // Whatever else took him ends here.
            _ => self.switch(STANDING),
        }
        if let Some(boss) = &mut self.kain {
            boss.was = [prey.position, boss.was[0]];
        }
        true
    }

    fn kain_plays(&mut self, clip: usize, looping: bool) {
        let clip = self.kain.as_ref().and_then(|boss| usize::try_from(*boss.traits.clips.get(clip)?).ok());
        if !self.play(clip, looping) {
            self.stand();
        }
    }

    fn kain_attack(&self) -> usize {
        self.kain.as_ref().map_or(FAR, |boss| if boss.asked { ASKED } else { (if boss.near { NEAR } else { FAR }) + if boss.armed { 0 } else { LAST } })
    }

    fn kain_enters(&mut self, position: [i32; 3], prey: &Prey) {
        let (clock, state) = (self.clock(), self.state());
        let Some(boss) = &mut self.kain else { return };
        if state != FIRING {
            boss.rays = None;
        }
        // A scene that stops him between two places leaves him as he is.
        if state != STANDING || boss.leaves || boss.goes {
            self.fading.set(0);
        }
        match state {
            VANISHING => {
                boss.leap = Leap::Leaves;
                self.kain_plays(IDLE, true);
            }
            STANDING => {
                let goes = std::mem::take(&mut boss.goes);
                boss.out |= goes;
                if goes || boss.leaves {
                    // He goes as he stands.
                    boss.leap = Leap::Leaves;
                } else {
                    self.kain_plays(IDLE, true);
                }
            }
            CHARGING => boss.until = clock + frames(boss.charges()),
            FIRING => {
                (boss.leap, boss.shot) = (Leap::There, Shot::Aims);
                boss.near = boss.asked || flat(position, prey.position) < boss.traits.near;
                boss.running = !boss.near && flat(prey.position, boss.was[1]) > RUNS;
                let attack = self.setup.moves.as_ref().and_then(|moves| moves.attacks.get(self.kain_attack()).cloned());
                let (first, winds) = attack.map_or((None, 0), |attack| (attack.chain.first().copied(), attack.opens.1));
                if let Some(boss) = &mut self.kain {
                    boss.until = clock + winds.max(0) as u64 * FRAME;
                }
                if !self.play(first, false) {
                    self.stand();
                }
            }
            STRUCK if !boss.counts => {
                boss.jolt = Some(JOLT);
                (boss.until, boss.heard) = (clock + frames(SHRUGS), Some(Heard::Shrugs));
                self.kain_plays(SHRUG, true);
            }
            STRUCK => {
                let first = if boss.armed { HURT } else { HURT_LAST };
                let clip = first + boss.hurt.min(boss.traits.blows);
                boss.hurt += 1;
                boss.jolt = Some(JOLT);
                if !boss.armed {
                    boss.beaten = boss.hurt >= boss.traits.blows;
                    boss.waits = !boss.beaten;
                }
                self.kain_plays(clip, false);
            }
            _ => {}
        }
    }

    /// State 1: he fades away and comes back far from his victim.
    fn leaps(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let (clock, stands) = (self.clock(), self.state() == STANDING);
        let Some(boss) = &mut self.kain else { return };
        match boss.leap {
            Leap::Leaves => {
                (boss.leap, boss.until, boss.heard) = (Leap::FadesOut, clock + frames(boss.traits.fades_out + 1), Some(Heard::Goes));
                self.fading.to(ALL, boss.traits.fades_out.into());
                if !boss.armed {
                    self.kain_plays(GOES, false);
                }
            }
            Leap::Waits if !boss.called => {}
            _ if clock < boss.until => {}
            Leap::FadesOut if boss.leaves => (boss.left, boss.leap) = (true, Leap::Gone),
            Leap::FadesOut if boss.out => boss.leap = Leap::Waits,
            Leap::FadesOut => (boss.leap, boss.until) = (Leap::Gone, clock + frames(boss.traits.gone)),
            Leap::Gone | Leap::Waits => {
                // Called back, he is where the scene has put him.
                let goal = (boss.leap == Leap::Gone).then(|| boss.place_far_from(prey.position).unwrap_or(position));
                (boss.leap, boss.until, boss.heard) = (Leap::FadesIn, clock + frames(boss.traits.fades_in + 1), Some(Heard::Comes));
                let armed = boss.armed;
                self.fading.to(0, boss.traits.fades_in.into());
                if let Some(goal) = goal {
                    act.place = Some(goal);
                    self.face(perception::facing_toward(goal, prey.position));
                }
                if !armed {
                    self.kain_plays(COMES, true);
                }
            }
            Leap::FadesIn => boss.leap = Leap::There,
            Leap::There if stands => (boss.out, boss.called) = (false, false),
            Leap::There => {
                let here = !boss.marks.is_empty();
                self.switch(if here { CHARGING } else { STANDING });
            }
        }
    }

    /// State 2: nothing, unless his victim is in the level, he is not beaten and no
    /// scene has him.
    fn stands_by(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let Some(boss) = &self.kain else { return };
        if boss.leaves || boss.out {
            self.leaps(position, prey, act);
        } else if !boss.beaten && !boss.waits && !boss.marks.is_empty() {
            self.switch(VANISHING);
        }
    }

    /// State 13: he charges, and then turns to his victim.
    fn charges_up(&mut self, position: [i32; 3], prey: &Prey) {
        if self.kain.as_ref().is_some_and(|boss| self.clock() < boss.until) {
            return;
        }
        self.turn_toward(position, prey.position);
        if self.facing() == perception::facing_toward(position, prey.position) & 0xfff {
            self.switch(FIRING);
        }
    }

    /// State 6: the light leaves his weapon after the first clip has begun. It
    /// holds his victim until it ends, and then he vanishes.
    fn fires(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let target = self.kain.as_ref().and_then(|boss| boss.target).map_or(prey.position, |(_, at)| at);
        self.face(perception::facing_toward(position, target));
        let (clock, facing, number) = (self.clock(), self.facing(), self.kain_attack());
        let Some(moves) = self.setup.moves.clone() else { return };
        let Some(attack) = moves.attacks.get(number) else { return self.switch(VANISHING) };
        let bone = usize::from(attack.bone);
        let chance = if self.kain.as_ref().is_some_and(|boss| boss.near && boss.shot != Shot::Aims && clock >= boss.changes) { self.fight.random() as u32 } else { 0 };
        let clip = self.fight.play.map_or((0, 0), |play| (play.anim(), play.time()));
        let Some(boss) = &mut self.kain else { return };
        let hand = boss.hand(position, facing, clip);
        let mut over = false;
        match boss.shot {
            Shot::Aims if clock < boss.until => {}
            Shot::Aims => {
                boss.aim = prey.sight_point;
                (boss.shot, boss.until) = (Shot::Flies, clock + frames(boss.traits.fires));
                (boss.bones, boss.next, boss.changes, boss.jolt) = ([None; 3], 0, clock, Some(JOLT));
            }
            Shot::Flies => {
                let hits = boss.shines(clock, hand, bone, prey, chance);
                if boss.asked {
                    // Only the scene ends it.
                    if std::mem::take(&mut boss.stops) {
                        (boss.asked, boss.target, boss.rays) = (false, None, None);
                        return self.switch(STANDING);
                    }
                } else if hits {
                    boss.shot = Shot::Lands;
                    let holds = boss.until.saturating_sub(clock);
                    act.holds = Some(holds);
                    boss.jolt = Some(Shock::heavy(if boss.near { 0x80 } else { 0xC4 }, (holds / FRAME) as i32 * SHAKES));
                } else {
                    over = clock >= boss.until;
                }
            }
            Shot::Lands | Shot::Holds => {
                if boss.shot == Shot::Lands {
                    // Twice what the same number is for others.
                    act.burns_him = Some(2 * attack.damage);
                    boss.shot = Shot::Holds;
                }
                boss.shines(clock, hand, bone, prey, chance);
                over = clock >= boss.until;
            }
        }
        if self.fight.play.is_some_and(|play| play.ended && !play.looping) {
            self.play(attack.chain.get(1).copied(), true);
        }
        if over {
            self.switch(VANISHING);
        }
    }

    /// State 8: the clip of the blow, and then he vanishes or is beaten.
    fn recovers(&mut self) {
        let clock = self.clock();
        let Some(boss) = &mut self.kain else { return };
        if if boss.counts { self.fight.play.is_some_and(|play| !play.ended) } else { clock < boss.until } {
            return;
        }
        // In his last fight each blow that counts makes him wait for a scene.
        boss.goes |= boss.counts && !boss.armed;
        boss.beaten |= boss.hurt >= boss.traits.blows;
        let stands = boss.beaten || boss.goes;
        self.switch(if stands { STANDING } else { VANISHING });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster::{Footing, MonsterSetup};
    use crate::engine::monster_hurt::Blow;
    use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
    use crate::monster_moves::{MonsterMoves, tests::clip};
    use std::sync::Arc;

    const MARKS: [([i32; 3], u16); 5] = [([0, 0, 0], 1), ([-4000, 0, 0], 2), ([4000, 0, 0], 3), ([0, -6000, 0], 4), ([0, 9000, 0], 6)];

    /// Three rounds of four.
    const MARKS_LAST: [([i32; 3], u16); 6] = [([0, -900, 0], 1), ([0, 1000, 0], 4), ([0, -900, 100], 5), ([0, 2000, 100], 8), ([0, 3000, 200], 9), ([0, 0, 200], 12)];

    fn traits() -> Traits {
        let clips = [0; CLIPS];
        Traits { blows: 3, fades_out: 2, gone: 3, fades_in: 2, fires: 60, flies: 30, near: 1280, far: 6400, length: 12000, charges: [12, 9, 6, 4, 12, 18], clips, drawn: 26, hands: [(); 2].map(|()| vec![Hand { anim: 0, key_time: 100, at: vec![[0, 0, 400]] }]) }
    }

    fn kain() -> MonsterBrain {
        fighter(true)
    }

    fn fighter(armed: bool) -> MonsterBrain {
        let bytes = synthetic_monster(0, &[(640, 240, 2, 2, false)]);
        let attributes = MonsterAttributes::parse(&bytes).expect("monster");
        let mut moves = MonsterMoves::parse(&bytes, None).expect("moves");
        let mut attack = moves.attacks[0].clone();
        (attack.chain, attack.opens, attack.damage) = (vec![0, 0], (0, 10), 0x3100);
        moves.attacks = vec![attack; 5];
        moves.clips = vec![Some(clip())];
        moves.kain = Some(traits());
        let setup = MonsterSetup { moves: Some(Arc::new(moves)), ..MonsterSetup::new(&attributes, &[]).expect("setup") };
        let mut brain = MonsterBrain::new(setup);
        brain.create(Footing::Nothing);
        brain.lair(if armed { &[] } else { &MARKS_LAST }, armed);
        brain
    }

    fn prey(at: [i32; 3]) -> Prey {
        Prey { position: at, sight_point: [at[0], at[1], at[2] + 317], silent: false, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    /// What happens until `done` says so, and in how many ticks.
    fn until(brain: &mut MonsterBrain, at: &mut [i32; 3], prey: &Prey, done: impl Fn(&MonsterBrain) -> bool) -> (Vec<i64>, u64, u64) {
        let (mut damage, mut holds) = (Vec::new(), 0);
        for tick in 1..2000 {
            brain.fades_on(&crate::engine::realm::Realm::default(), tick % 2 == 0);
            let act = brain.think(*at, prey, None, &CollisionMesh::default());
            *at = act.place.unwrap_or(*at);
            damage.extend(act.burns_him);
            holds = holds.max(act.holds.unwrap_or(0));
            if done(brain) {
                return (damage, holds, tick);
            }
        }
        panic!("it never comes: state {}", brain.state());
    }

    fn state(state: i32) -> impl Fn(&MonsterBrain) -> bool {
        move |brain| brain.state() == state && !brain.entry_pending()
    }

    fn blow() -> Blow {
        Blow { from: [0; 3], damage: 0x1000, push_distance: 0, push_frames: 0, fire: false }
    }

    #[test]
    fn he_waits_for_his_victim_and_goes_to_the_farthest_mark() {
        let (mut brain, mut at) = (kain(), [5, 5, 5]);
        let victim = prey([0, -1000, 0]);
        for _ in 0..50 {
            brain.think(at, &victim, None, &CollisionMesh::default());
        }
        assert_eq!((brain.state(), brain.vanished()), (STANDING, false), "nobody is in the level");
        brain.sees_marks(|| MARKS.to_vec());
        until(&mut brain, &mut at, &victim, |brain| brain.faint() == ALL / 2);
        until(&mut brain, &mut at, &victim, MonsterBrain::vanished);
        assert_eq!(brain.faint(), ALL);
        until(&mut brain, &mut at, &victim, |brain| !brain.vanished());
        assert_eq!((at, brain.facing()), ([0, -6000, 0], 0x800), "he looks at him from there");
        until(&mut brain, &mut at, &victim, state(CHARGING));
        assert_eq!(brain.faint(), 0);
        assert_eq!(brain.charge(), Some((usize::from(brain.setup.moves.as_ref().unwrap().attacks[0].bone), 0x1000)));
        // From the way in, the middle is far enough.
        let mut far = Kain::new(&traits(), true, &[]);
        far.marks = MARKS.to_vec();
        assert_eq!(far.place_far_from([0, -7000, 0]), Some([0; 3]));
    }

    #[test]
    fn the_light_goes_where_he_stood_unless_he_ran() {
        let shoot = |before: [i32; 3], after: [i32; 3]| {
            let (mut brain, mut at) = (kain(), [0; 3]);
            brain.sees_marks(|| MARKS.to_vec());
            let start = prey([0, -4000, 0]);
            brain.kain.as_mut().unwrap().was = [before; 2];
            brain.switch(FIRING);
            until(&mut brain, &mut at, &start, |brain| brain.rays().is_some());
            until(&mut brain, &mut at, &prey(after), state(VANISHING))
        };
        let (damage, holds, _) = shoot([0, -4000, 0], [0, -4000, 0]);
        assert_eq!(damage, [0x6200], "twice the number of the attack, once");
        assert!((60..=62).contains(&holds), "he is held while it burns: {holds}");
        assert_eq!(shoot([0, -4000, 0], [1500, -4000, 0]).0, [], "he stepped aside");
        assert_eq!(shoot([0, -3900, 0], [1500, -4000, 0]).0, [0x6200], "he was running");
    }

    #[test]
    fn from_near_three_lights_find_him() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        brain.sees_marks(|| MARKS.to_vec());
        brain.switch(FIRING);
        let victim = prey([0, -900, 0]);
        until(&mut brain, &mut at, &victim, |brain| brain.rays().is_some());
        assert_eq!(brain.rays().map(|rays| (rays.ends.len(), rays.effect)), Some((1, 0)));
        for (ticks, lights) in [(8, 1), (4, 2), (10, 3), (40, 3)] {
            (0..ticks).for_each(|_| drop(brain.think(at, &victim, None, &CollisionMesh::default())));
            assert_eq!(brain.rays().map(|rays| rays.ends.len()), Some(lights), "one more every five frames");
        }
        brain.switch(FIRING);
        assert_eq!(until(&mut brain, &mut at, &victim, state(VANISHING)).0, [0x6200]);
    }

    #[test]
    fn only_blows_while_he_charges_or_fires_count_and_three_beat_him() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        let victim = prey([0, -1000, 0]);
        brain.sees_marks(|| MARKS.to_vec());
        assert!(!brain.take_blow(at, blow()));
        for left in [2, 1, 0] {
            until(&mut brain, &mut at, &victim, state(CHARGING));
            assert_eq!(brain.tells(at), Some([0; 2]));
            assert!(brain.take_blow(at, blow()));
            brain.think(at, &victim, None, &CollisionMesh::default());
            assert!(!brain.take_blow(at, blow()), "{left} to go");
        }
        until(&mut brain, &mut at, &victim, state(STANDING));
        assert_eq!(brain.tells(at), Some([1; 2]));
        for _ in 0..200 {
            brain.think(at, &victim, None, &CollisionMesh::default());
        }
        assert_eq!(brain.state(), STANDING, "he is beaten");
    }

    #[test]
    fn the_sound_grows_as_he_charges_and_the_light_ends_at_bones() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        let victim = prey([0, -1000, 0]);
        brain.sees_marks(|| MARKS.to_vec());
        until(&mut brain, &mut at, &victim, state(CHARGING));
        let first = brain.drone().expect("a sound");
        assert_eq!((first.sound, first.pitch, first.volume), (0x18E, -200, 30));
        until(&mut brain, &mut at, &victim, |brain| brain.charge().is_some_and(|(_, left)| left < 200));
        assert!(brain.drone().is_some_and(|drone| drone.pitch > 80 && drone.volume > 95));
        until(&mut brain, &mut at, &victim, |brain| brain.rays().is_some());
        assert_eq!(brain.drone().map(|drone| drone.sound), Some(0x18D));
        let rays = Rays { bone: 0, ends: vec![End::Bone(0), End::Bone(3), End::At([7; 3])], effect: 0, to_go: (5, 10), target: None };
        assert_eq!(rays.tips([0; 3], &[[0; 3], [100, 0, 0], [0, 200, 0]]), [[50, 0, 0], [0, 100, 0], [7; 3]]);
        assert_eq!(rays.tips([0; 3], &[[40, 0, 0]])[0], [20, 0, 0], "a thing of one bone");
    }

    #[test]
    fn a_change_of_realm_makes_him_drop_what_he_does_and_a_scene_too() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        let victim = prey([0, -1000, 0]);
        brain.sees_marks(|| MARKS.to_vec());
        until(&mut brain, &mut at, &victim, |brain| brain.rays().is_some());
        let mut realm = Realm::default();
        brain.kain_sees(&realm);
        assert_eq!(brain.state(), FIRING);
        brain.kain_held();
        assert_eq!(brain.state(), FIRING, "a scene does not stop the light");
        realm.request_shift();
        brain.kain_sees(&realm);
        assert!(brain.state() == STANDING && brain.rays().is_none());
        until(&mut brain, &mut at, &victim, state(CHARGING));
        brain.kain_held();
        assert_eq!(brain.state(), STANDING);
    }

    #[test]
    fn a_scene_makes_him_fire_without_harm_and_leave() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        let victim = prey([0, -4000, 0]);
        brain.told(3, at);
        assert!(brain.obeys());
        for _ in 0..400 {
            assert_eq!(brain.think(at, &victim, None, &CollisionMesh::default()).burns_him, None);
        }
        assert_eq!((brain.state(), brain.rays().map(|rays| rays.ends.len())), (FIRING, Some(3)));
        brain.told(4, at);
        for _ in 0..2 {
            brain.think(at, &victim, None, &CollisionMesh::default());
        }
        assert!(!brain.obeys() && brain.rays().is_none() && brain.drone().is_none());
        brain.told(0, at);
        until(&mut brain, &mut at, &victim, MonsterBrain::gone);
        assert!(brain.vanished());
    }

    #[test]
    fn without_his_sword_only_the_soul_reaver_counts() {
        let (mut brain, mut at) = (fighter(false), [0; 3]);
        let victim = prey([0, -1000, 0]);
        for _ in 0..50 {
            brain.think(at, &victim, None, &CollisionMesh::default());
        }
        assert_eq!(brain.state(), STANDING, "nobody is in his level");
        brain.is_home(true);
        until(&mut brain, &mut at, &victim, state(CHARGING));
        assert_eq!(at, [0, 1000, 0], "the farthest of the first four");
        assert!(!brain.take_blow(at, blow()));
        let (_, _, ticks) = until(&mut brain, &mut at, &victim, state(VANISHING));
        assert!((80..=84).contains(&ticks), "{ticks}");
        assert_eq!(brain.tells(at), Some([0; 2]));
        until(&mut brain, &mut at, &victim, state(CHARGING));
        brain.feels_the_reaver();
        assert!(brain.take_blow(at, blow()));
    }

    #[test]
    fn after_each_blow_he_waits_for_a_scene_and_goes_on_at_the_next_marks() {
        let (mut brain, mut at) = (fighter(false), [0; 3]);
        let victim = prey([0, -1000, 0]);
        brain.is_home(true);
        let mut charges = Vec::new();
        for (round, farthest) in [[0, 1000, 0], [0, 2000, 100], [0, 3000, 200]].into_iter().enumerate() {
            until(&mut brain, &mut at, &victim, state(CHARGING));
            assert_eq!(at, farthest);
            let ends = |brain: &MonsterBrain| brain.state() == FIRING;
            charges.push(until(&mut brain, &mut at, &victim, ends).2);
            brain.feels_the_reaver();
            assert!(brain.take_blow(at, blow()));
            until(&mut brain, &mut at, &victim, MonsterBrain::vanished);
            assert_eq!(brain.tells(at), Some([if round == 2 { 1 } else { 2 }; 2]));
            for _ in 0..200 {
                brain.think(at, &victim, None, &CollisionMesh::default());
            }
            assert!(brain.vanished() && brain.obeys(), "he waits");
            at = [7, 7, 7];
            brain.told(5, at);
            until(&mut brain, &mut at, &victim, |brain| !brain.obeys());
            assert_eq!((at, brain.state(), brain.vanished()), ([7, 7, 7], STANDING, false));
            let dial = LiveId { index: 9, generation: 0 };
            brain.told_to_fire_at(dial, [500, 0, 0]);
            until(&mut brain, &mut at, &victim, |brain| brain.rays().is_some_and(|rays| rays.ends.len() == 3 && rays.target == Some(dial)));
            assert_eq!((brain.rays().map(|rays| rays.effect), brain.facing()), (Some(2), perception::facing_toward(at, [500, 0, 0]) & 0xfff));
            brain.told(4, at);
            until(&mut brain, &mut at, &victim, state(STANDING));
            brain.told(6, at);
            until(&mut brain, &mut at, &victim, MonsterBrain::vanished);
            brain.told(5, at);
            until(&mut brain, &mut at, &victim, |brain| !brain.obeys());
            brain.told(1, at);
        }
        assert!(charges[0] < charges[1] && charges[1] < charges[2], "{charges:?}");
        for _ in 0..200 {
            brain.think(at, &victim, None, &CollisionMesh::default());
        }
        assert_eq!(brain.state(), STANDING, "he is beaten");
        brain.told(7, at);
        assert_eq!(brain.tells(at), Some([0; 2]));
        until(&mut brain, &mut at, &victim, state(CHARGING));
        assert_eq!(at, [0, 1000, 0], "it begins again");
    }
}

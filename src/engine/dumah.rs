//! Dumah on his throne (`docs/notes/dumah.md`): what the function table of his
//! kind does instead of the common states of [`MonsterBrain`].

use crate::engine::fading;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::{MonsterAct, Verdict, RUN, WALK};
use crate::engine::monster_hurt::{Blow, DEAD, DYING, REELING};
use crate::engine::perception::{self, Prey, Sensed, SEEN};
use crate::engine::planner::Lead;
use crate::engine::player_health::approx_distance;
use crate::engine::realm::{Plane, Realm};
use crate::engine::zephon::{far, milliseconds, span, wrapped, TURN};

/// The model flags of his kind.
pub const KIND: u32 = 0x10202;

const RUNNING: i32 = 1;
const STANDING: i32 = 2;
const RETURNING: i32 = 5;
const ATTACKING: i32 = 6;
const FIGHTING: i32 = 13;

/// The action of a body at rest.
const RESTS: usize = 10;
/// He keeps his side to the one that he runs around.
const SIDE: i64 = 0x400;
/// Whoever is this near to the middle of his circle is squeezed.
const SQUEEZED: i64 = 0x140;
/// A blow counts once in this time, in ms.
const BLOWS_MS: i64 = 0x1356;
/// He is at a mark when he is this near to it, and slows down before that.
const AT_MARK: i64 = 0x33;
const BY_MARK: i64 = 0x65;
/// Marks with one of these bits are not of his way home.
const OTHER_MARK: u16 = 0xF000;

/// The places in [`Traits::clips`].
const SQUEEZES: usize = 0;
const CALLS: usize = 1;
const DRINKS: usize = 2;
const ROARS: usize = 3;
const BOUND: usize = 4;
const LIFTS_HEAD: usize = 5;
const BREAKS_FREE: [usize; 2] = [6, 7];
const STAMPS: usize = 8;

/// What his model says about the fight. Times are in counts of 33 ms, or in
/// frames of 1/30 s where it says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Traits {
    /// On his way home he goes after one that is this near.
    pub notices: i64,
    /// He stamps when his victim is between these, and not again for a while.
    pub stamps: [i64; 2],
    pub stamps_again: i64,
    /// How long he stands before it, the frame of the clip it lands at, and how
    /// many frames it holds his victim.
    pub waits: i64,
    pub lands: i64,
    pub stamp_holds: i64,
    /// How many frames a blow that lands does.
    pub blow_holds: i64,
    /// How long something can stop him on his circle, and how fast he turns on it.
    pub patience: i64,
    pub circle_turn: i64,
    /// What it takes, in the units of an attack.
    pub squeeze: i64,
    /// The bones of the light behind him on his circle, and the one he looks from.
    pub light: [usize; 2],
    pub looks_from: usize,
    /// He drains one that is this near, and how much in a frame.
    pub drains_within: i64,
    pub drains: i64,
    /// The mark where his ghost stands while his body is bound.
    pub ghost_mark: u16,
    pub clips: [i8; 9],
}

impl Traits {
    /// Read them behind the monster record at `record`.
    pub fn read(data: &[u8], record: usize) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if word(record + 0x10)? != KIND {
            return None;
        }
        let (tune, list) = (word(record + 4)? as usize, word(record + 8)? as usize);
        let own = |index: usize| Some(i64::from(i16::from_le_bytes(data.get(tune + 2 * index..tune + 2 * index + 2)?.try_into().ok()?)));
        let names: [u8; 9] = data.get(list..list + 9)?.try_into().ok()?;
        Some(Self {
            notices: own(0)?,
            stamps: [own(1)?, own(2)?],
            stamps_again: own(9)?,
            waits: own(16)?,
            lands: own(7)?,
            stamp_holds: own(8)?,
            blow_holds: own(10)?,
            patience: own(3)?,
            circle_turn: own(4)?,
            squeeze: own(14)? << 8,
            light: [usize::try_from(own(11)?).ok()?, usize::try_from(own(12)?).ok()?],
            looks_from: usize::from(*data.get(record + 0x19)?),
            drains_within: own(5)?,
            drains: own(15)? << 8,
            ghost_mark: own(13)? as u16,
            clips: names.map(|clip| clip as i8),
        })
    }
}

/// How far he is with binding his victim.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Binds {
    #[default]
    Not,
    /// His blow landed.
    Begins,
    /// He turns his side to it, and runs around it.
    Turns,
    Runs,
    /// He has gone once round.
    Squeezes,
    /// He drains it: he calls, turns and drinks.
    Calls,
    Raises,
    Drinks,
}

/// How far he is with a stamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stamp {
    Roars,
    Waits(u64),
    Lands,
}

/// What he remembers of the fight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dumah {
    traits: Traits,
    marks: Vec<([i32; 3], u16)>,
    /// Where he looks on his throne.
    faces: i64,
    /// Nothing binds him any more; and in the spectral realm nothing does.
    freed: bool,
    haunts: bool,
    /// Raziel is in the spectral realm, and whether the change is over.
    spectral: bool,
    settled: bool,
    /// He is in the same unit.
    beside: bool,
    /// The place of his ghost or of his body that he has to go to.
    moves: bool,
    /// The realm has begun to change.
    drops: bool,
    lifts: bool,
    /// The clip of his that ends his captivity.
    breaking: Option<usize>,
    /// The number of the mark that he walks to.
    goal: Option<u16>,
    walking: bool,
    stamp: Option<Stamp>,
    stamps_at: u64,
    binds: Binds,
    /// What he runs around, how far he has come, where on the circle he is and
    /// until when something may stop him.
    middle: [i32; 3],
    swept: i64,
    angle: i64,
    until: u64,
    /// The next blow that counts.
    open_at: u64,
    seen: (u64, i64),
    /// Where his last step should have taken him.
    expected: [i32; 2],
}

impl Dumah {
    fn new(traits: Traits, marks: &[([i32; 3], u16)], faces: i64) -> Self {
        Self {
            traits,
            marks: marks.to_vec(),
            faces,
            freed: false,
            haunts: false,
            spectral: false,
            settled: true,
            beside: true,
            moves: false,
            drops: false,
            lifts: false,
            breaking: None,
            goal: None,
            walking: false,
            stamp: None,
            stamps_at: 0,
            binds: Binds::Not,
            middle: [0; 3],
            swept: 0,
            angle: 0,
            until: 0,
            open_at: 0,
            seen: (0, 0),
            expected: [0; 2],
        }
    }

    /// Nothing binds him now.
    fn loose(&self) -> bool {
        self.freed || self.spectral && self.settled
    }

    /// Whether he goes after his victim.
    fn hunts(&self) -> bool {
        self.loose() && (self.freed || self.haunts)
    }

    fn mark(&self, number: u16) -> Option<[i32; 3]> {
        self.marks.iter().find(|(_, mark)| *mark == number).map(|(at, _)| *at)
    }

    /// The mark of his way home that is nearest.
    fn nearest(&self, from: [i32; 3]) -> Option<u16> {
        let ways = self.marks.iter().filter(|(_, mark)| mark & OTHER_MARK == 0);
        ways.min_by_key(|(at, _)| flat(from, *at)).map(|(_, mark)| *mark)
    }

    /// Another unit has other marks.
    pub(super) fn travels(&mut self, shift: [i32; 3], position: [i32; 3], marks: &[([i32; 3], u16)]) {
        self.middle = [0, 1, 2].map(|axis| self.middle[axis] + shift[axis]);
        self.expected = [0, 1].map(|axis| self.expected[axis] + shift[axis]);
        self.marks = marks.to_vec();
        self.goal = self.nearest(position);
    }

    /// Bound to his throne, his ghost stays in its unit. Free he goes anywhere.
    fn may_go(&self) -> bool {
        self.beside || self.freed
    }

    fn lets_go(&mut self) {
        (self.binds, self.stamp, self.walking) = (Binds::Not, None, false);
    }
}

fn flat(from: [i32; 3], to: [i32; 3]) -> i64 {
    approx_distance(i64::from(to[0]) - i64::from(from[0]), i64::from(to[1]) - i64::from(from[1]))
}

impl MonsterBrain {
    pub(super) fn becomes_dumah(&mut self, marks: &[([i32; 3], u16)]) {
        let traits = self.setup.moves.as_ref().and_then(|moves| moves.dumah.clone());
        self.dumah = traits.map(|traits| Box::new(Dumah::new(traits, marks, self.facing())));
        if let Some(boss) = &mut self.dumah {
            boss.freed = self.setup.freed;
            self.switch(STANDING);
        }
    }

    pub fn is_dumah(&self) -> bool {
        self.dumah.is_some()
    }

    /// Nothing binds him any more. A saved game keeps it.
    pub fn is_free(&self) -> bool {
        self.dumah.as_ref().is_some_and(|boss| boss.freed)
    }

    /// One of Raziel's brothers, or Kain.
    pub fn is_a_lord(&self) -> bool {
        self.dumah.is_some() || self.melchiah.is_some() || self.kain.is_some() || self.zephon.is_some() || self.rahab.is_some()
    }

    /// It goes through doorways. The bosses stay in their rooms (ours).
    pub fn goes_anywhere(&self) -> bool {
        self.is_free() || !self.is_a_lord()
    }

    /// Whether Raziel meets it in this realm. Dumah, Melchiah and Zephon are in both.
    pub fn is_in(&self, spectral: bool) -> bool {
        self.dumah.is_some() || self.melchiah.is_some() || self.zephon.is_some() || self.setup.spectral == spectral
    }

    /// Which realm Raziel is in, and whether he is in the same unit. When the realm
    /// begins to change he drops what he does, and he goes to his other place once
    /// nobody sees him.
    pub fn sees_realm(&mut self, realm: &Realm, beside: bool) {
        if let Some(boss) = &mut self.dumah {
            let spectral = realm.player_plane() == Plane::Spectral;
            if boss.spectral != spectral && fading::unseen(realm) {
                (boss.spectral, boss.moves) = (spectral, true);
            }
            let settled = realm.settled().is_some();
            boss.drops |= boss.settled && !settled;
            (boss.settled, boss.beside) = (settled, beside);
        }
        self.melchiah_sees(realm);
        self.rahab_sees(realm);
    }

    /// What scripts see of him: 1 once he is free.
    pub(super) fn dumah_tells(&self) -> Option<i32> {
        self.dumah.as_ref().map(|boss| i32::from(boss.freed))
    }

    /// `0x1000017`: 0 he burns, 1 he lifts his head, 2 he breaks free, 4 he is
    /// free, 5 his ghost goes after Raziel. 3 sends him to an object that no unit
    /// has.
    pub(super) fn dumah_told(&mut self, what: i32) {
        let Some(boss) = &mut self.dumah else { return };
        match what {
            0 => {
                boss.lets_go();
                if !matches!(self.state(), DYING | DEAD) {
                    self.burn_to_death();
                }
            }
            1 => boss.lifts = true,
            2 => (boss.lifts, boss.breaking) = (false, Some(0)),
            4 => boss.freed = true,
            5 => boss.haunts = true,
            _ => {}
        }
    }

    /// A scene takes him: he begins anew after it.
    pub(super) fn dumah_held(&mut self) {
        let Some(boss) = &mut self.dumah else { return };
        boss.lets_go();
        if matches!(self.state(), RUNNING | RETURNING | FIGHTING | ATTACKING) {
            self.switch(STANDING);
        }
    }

    /// The Soul Reaver takes all the health that he has, which is back before the next
    /// blow counts: he lets go and begins again what he did, but does not reel.
    /// `None` for others.
    pub(super) fn dumah_shorn(&mut self) -> Option<bool> {
        let (clock, over) = (self.clock(), matches!(self.state(), DYING | DEAD));
        let boss = self.dumah.as_mut()?;
        if over || clock <= boss.open_at {
            return Some(false);
        }
        boss.open_at = clock + milliseconds(BLOWS_MS);
        boss.lets_go();
        self.switch(self.state());
        Some(true)
    }

    /// Raziel can go at him with the Soul Reaver as at a weak vampire once nothing binds
    /// him. `None` for others.
    pub(super) fn dumah_open(&self) -> Option<bool> {
        self.dumah.as_ref().map(|boss| boss.loose() && !matches!(self.state(), DYING | DEAD))
    }

    /// Weapons do not hurt him. A blow makes him reel, but not again for a while.
    pub(super) fn dumah_struck(&mut self, position: [i32; 3], blow: Blow) -> Option<bool> {
        let (clock, over) = (self.clock(), matches!(self.state(), DYING | DEAD));
        let boss = self.dumah.as_mut()?;
        if over || clock <= boss.open_at {
            return Some(false);
        }
        boss.open_at = clock + milliseconds(BLOWS_MS);
        boss.lets_go();
        self.flinch(position, blow);
        Some(true)
    }

    /// His tick. `false` for others, and once he is dying.
    pub(super) fn dumah_thinks(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) -> bool {
        if self.dumah.is_none() || matches!(self.state(), DYING | DEAD) {
            return false;
        }
        let (home, faces) = (self.home(), self.dumah.as_ref().map_or(0, |boss| boss.faces));
        if let Some(boss) = self.dumah.as_mut().filter(|boss| boss.moves) {
            (boss.moves, boss.goal) = (false, None);
            boss.lets_go();
            if !boss.freed {
                // His ghost stands by the throne that his body is bound to.
                let ghost = boss.spectral.then(|| boss.mark(boss.traits.ghost_mark | 0x1000)).flatten();
                act.place = Some(ghost.unwrap_or(home));
                self.face(faces);
                self.fight.play = None;
            }
            self.switch(STANDING);
        }
        if let Some(boss) = self.dumah.as_mut().filter(|boss| boss.drops) {
            boss.drops = false;
            boss.lets_go();
            self.switch(STANDING);
        }
        if self.take_entry() {
            self.dumah_enters(position);
        }
        match self.state() {
            STANDING => self.sits(),
            RETURNING => self.returns(position, prey, enemy),
            RUNNING => self.runs(position, prey, enemy, act),
            ATTACKING => self.hits(position, prey, act),
            FIGHTING => self.fights(position, prey, enemy, act),
            REELING => {
                if self.clip_ended() {
                    self.switch(FIGHTING);
                }
            }
            _ => self.switch(STANDING),
        }
        if act.place.is_some() {
            act.step = [0; 2];
        }
        if let Some(boss) = &mut self.dumah {
            boss.seen = self.fight.play.map_or((0, 0), |play| (play.serial(), play.time()));
            boss.expected = [0, 1].map(|axis| position[axis] + act.step[axis]);
        }
        true
    }

    fn dumah_enters(&mut self, position: [i32; 3]) {
        let state = self.state();
        let Some(boss) = &mut self.dumah else { return };
        boss.walking = false;
        match state {
            RETURNING => boss.goal = boss.nearest(position),
            RUNNING => boss.lets_go(),
            _ => {}
        }
        let (hunts, loose) = (boss.hunts(), boss.loose());
        let idle = hunts || boss.freed || boss.spectral || boss.lifts;
        match state {
            STANDING if idle => self.rests_now(),
            STANDING => self.dumah_plays(BOUND, false),
            RUNNING if !hunts => self.switch(STANDING),
            RETURNING | RUNNING => self.rests_now(),
            ATTACKING => self.start_attack(),
            REELING if !loose => self.switch(STANDING),
            REELING => self.react(position, false),
            _ => {}
        }
    }

    fn rests_now(&mut self) {
        let clip = self.action(RESTS);
        if self.fight.play.map(|play| (play.anim, play.looping)) != clip.map(|clip| (clip, true)) && !self.play(clip, true) {
            self.stand();
        }
    }

    fn dumah_plays(&mut self, which: usize, looping: bool) {
        let clip = self.dumah.as_ref().and_then(|boss| usize::try_from(boss.traits.clips[which]).ok());
        if !self.play(clip, looping) {
            self.stand();
        }
    }

    fn clip_ended(&self) -> bool {
        self.fight.play.is_none_or(|play| play.ended)
    }

    fn sits(&mut self) {
        let over = self.clip_ended();
        let Some(boss) = &mut self.dumah else { return };
        if !boss.settled {
            return;
        }
        if boss.hunts() {
            return self.switch(RETURNING);
        }
        if std::mem::take(&mut boss.lifts) {
            return self.dumah_plays(LIFTS_HEAD, false);
        }
        let Some(step) = boss.breaking.filter(|step| *step == 0 || over) else { return };
        match BREAKS_FREE.get(step) {
            Some(&clip) => {
                boss.breaking = Some(step + 1);
                self.dumah_plays(clip, false);
            }
            None => (boss.breaking, boss.freed) = (None, true),
        }
    }

    /// He follows the marks down to the first one, and there looks where he did.
    fn returns(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        let run_turn = self.turn_rates()[1];
        let Some(boss) = &mut self.dumah else { return };
        if enemy.is_some() && boss.may_go() && far(position, prey.position) < boss.traits.notices {
            return self.switch(RUNNING);
        }
        let mut goal = boss.goal.and_then(|goal| Some((goal, boss.mark(goal)?)));
        if let Some((number, at)) = goal
            && flat(position, at) < AT_MARK
        {
            let next = number.checked_sub(1).filter(|next| *next > 0);
            goal = next.and_then(|next| Some((next, boss.mark(next)?)));
            boss.goal = next.or(boss.goal);
        }
        let Some((_, at)) = goal else {
            let faces = boss.faces;
            boss.walking = false;
            self.turn_by(faces, run_turn);
            return self.rests_now();
        };
        let near = flat(position, at) < BY_MARK;
        let aligned = self.turns_at(position, at, run_turn);
        if near && !aligned { self.rests_now() } else { self.goes(WALK) }
    }

    /// How fast he turns as he walks and as he runs.
    fn turn_rates(&self) -> [i64; 2] {
        let variant = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index));
        variant.map_or([0; 2], |variant| [variant.walk_turn, variant.run_turn].map(i64::from))
    }

    /// Turn toward a point. `true` when he looks at it.
    fn turns_at(&mut self, position: [i32; 3], target: [i32; 3], rate: i64) -> bool {
        self.turn_by(perception::facing_toward(position, target), rate)
    }

    fn turn_by(&mut self, goal: i64, rate: i64) -> bool {
        let left = wrapped(goal - self.facing());
        self.face(self.facing() + left.clamp(-rate / 2, rate / 2));
        left.abs() <= rate / 2
    }

    /// The clip of a gait, if it is not the one he plays.
    fn goes(&mut self, gait: usize) {
        let clip = self.action(gait);
        if self.fight.play.map(|play| play.anim) != clip {
            self.play(clip, true);
        }
    }

    /// The light behind him while he runs around his victim, and the middle once he
    /// has gone around it.
    pub fn circle(&self) -> Option<([usize; 2], Option<[i32; 3]>)> {
        let boss = self.dumah.as_ref()?;
        match boss.binds {
            Binds::Runs => Some((boss.traits.light, None)),
            Binds::Squeezes => Some((boss.traits.light, Some(boss.middle))),
            _ => None,
        }
    }

    /// The bone to which the life goes that he drinks now.
    pub(super) fn dumah_drinks_with(&self) -> Option<usize> {
        self.dumah.as_ref().filter(|boss| boss.binds == Binds::Drinks).map(|boss| boss.traits.looks_from)
    }

    /// Whether he goes after his victim now, neither roaring nor stamping.
    pub(super) fn dumah_seeks(&self) -> bool {
        self.dumah.as_ref().is_some_and(|boss| boss.may_go() && boss.stamp.is_none())
    }

    fn runs(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        if self.stamps(act) {
            return;
        }
        let Some(enemy) = enemy else { return self.switch(STANDING) };
        let (reach, clock, distance) = (self.reach(), self.clock(), enemy.distance);
        if distance < reach {
            return self.switch(FIGHTING);
        }
        let passed = self.fight.play.map(|play| (play.serial(), play.time()));
        let Some(boss) = &mut self.dumah else { return };
        let [least, most] = boss.traits.stamps;
        if least < distance && distance < most && clock >= boss.stamps_at {
            (boss.walking, boss.stamp) = (false, Some(Stamp::Roars));
            return self.dumah_plays(ROARS, false);
        }
        if !boss.may_go() {
            boss.walking = false;
            self.rests_now();
            return self.switch(RETURNING);
        }
        let place = match self.lead().unwrap_or(Lead::Goes(prey.position)) {
            Lead::Goes(place) => place,
            Lead::Looks | Lead::None => {
                self.dumah.iter_mut().for_each(|boss| boss.walking = false);
                self.rests_now();
                return self.turn_toward(position, prey.position);
            }
        };
        let Some(boss) = &self.dumah else { return };
        // Until the clip of a gait begins again he keeps to it.
        let goes_on = boss.walking && passed.is_some_and(|(serial, time)| serial == boss.seen.0 && time >= boss.seen.1);
        let gait = if flat(position, prey.position) < reach + self.travel_of(WALK) { WALK } else { RUN };
        let rate = self.turn_rates()[usize::from(gait == RUN)];
        let speed = self.speed_of(gait);
        // His turning circle would miss it.
        let tight = rate > 0 && (speed << 12) / rate > distance * 3;
        if self.turns_at(position, place, if tight { rate * 3 } else { rate }) && !goes_on {
            if let Some(boss) = &mut self.dumah {
                boss.walking = true;
            }
            self.goes(gait);
        }
    }

    /// He roars, waits, and stamps: the ground shakes and his victim cannot move.
    fn stamps(&mut self, act: &mut MonsterAct) -> bool {
        let (clock, over) = (self.clock(), self.clip_ended());
        let Some(boss) = &mut self.dumah else { return false };
        let (seen, traits) = (boss.seen, boss.traits.clone());
        match boss.stamp {
            None => return false,
            Some(Stamp::Roars) if over => boss.stamp = Some(Stamp::Waits(clock + span(boss.traits.waits))),
            Some(Stamp::Waits(until)) if clock >= until => {
                boss.stamp = Some(Stamp::Lands);
                self.dumah_plays(STAMPS, false);
            }
            Some(Stamp::Lands) => {
                if over {
                    boss.stamp = None;
                } else if self.passes(seen, traits.lands) {
                    (act.holds, act.shakes) = (Some(traits.stamp_holds as u64 * 2), true);
                    if let Some(boss) = &mut self.dumah {
                        boss.stamps_at = clock + span(traits.stamps_again);
                    }
                }
            }
            _ => {}
        }
        true
    }

    /// A blow that lands holds his victim, and he runs around it.
    fn hits(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        act.damage = self.attack(position, prey);
        if act.damage.is_some()
            && let Some(boss) = &mut self.dumah
        {
            act.holds = Some(boss.traits.blow_holds as u64 * 2);
            (boss.middle, boss.binds) = (prey.position, Binds::Begins);
        }
    }

    fn fights(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        if self.dumah.as_ref().is_some_and(|boss| boss.binds != Binds::Not) {
            return self.binds(position, prey, enemy, act);
        }
        let Some(record) = enemy else { return self.switch(STANDING) };
        if record.distance >= self.reach() {
            return self.switch(RUNNING);
        }
        let moves = self.setup.moves.clone();
        let own = moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index)?.combat.as_ref()?.attacks.first().copied());
        self.fight.attack = own;
        let attack = own.zip(moves.as_ref()).and_then(|(own, moves)| moves.attacks.get(own));
        match self.evaluate(attack, position, prey, record, None) {
            Verdict::Attack => self.switch(ATTACKING),
            Verdict::TooFar | Verdict::TooClose => self.goes(WALK),
            Verdict::Wait => self.rests_now(),
        }
        self.turn_toward(position, prey.position);
    }

    fn binds(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        let (clock, over) = (self.clock(), self.clip_ended());
        let toward = |boss: &Dumah| perception::facing_toward(position, boss.middle);
        let around = |boss: &Dumah| perception::facing_toward(boss.middle, position);
        let run_turn = self.turn_rates()[1];
        let Some(boss) = &mut self.dumah else { return };
        let (goal, angle, rate) = (toward(boss) + SIDE, around(boss), boss.traits.circle_turn);
        match boss.binds {
            Binds::Begins => {
                (boss.angle, boss.swept, boss.walking, boss.binds) = (angle, 0, false, Binds::Turns);
                boss.until = clock + span(boss.traits.patience);
                self.rests_now();
            }
            Binds::Turns => {
                if self.turn_by(goal, rate) {
                    if let Some(boss) = &mut self.dumah {
                        boss.binds = Binds::Runs;
                    }
                    self.goes(RUN);
                }
            }
            Binds::Runs => {
                let gained = wrapped(angle - boss.angle);
                (boss.angle, boss.swept) = (angle, boss.swept + gained);
                let stopped = boss.expected != [position[0], position[1]] || gained >= 0;
                if boss.swept <= -TURN {
                    boss.binds = Binds::Squeezes;
                    if flat(boss.middle, prey.position) < SQUEEZED {
                        act.damage = Some(boss.traits.squeeze);
                    }
                    self.face(goal - SIDE);
                    return self.dumah_plays(SQUEEZES, false);
                }
                if !stopped {
                    boss.until += 1;
                } else if clock >= boss.until {
                    boss.binds = Binds::Calls;
                    return self.dumah_plays(CALLS, false);
                }
                self.turn_by(goal, rate);
            }
            Binds::Squeezes if over => {
                boss.binds = Binds::Calls;
                self.dumah_plays(CALLS, false);
            }
            Binds::Calls => {
                if over {
                    boss.binds = Binds::Raises;
                }
                if enemy.is_some() {
                    self.turns_at(position, prey.position, run_turn);
                }
            }
            Binds::Raises => {
                boss.binds = Binds::Drinks;
                self.dumah_plays(DRINKS, true);
            }
            Binds::Drinks => {
                let sees = enemy.is_some_and(|record| record.senses & SEEN != 0);
                if !sees || far(position, prey.position) > boss.traits.drains_within {
                    boss.binds = Binds::Not;
                    return;
                }
                act.drains = Some(boss.traits.drains);
                self.face(perception::facing_toward(position, prey.position));
            }
            Binds::Squeezes | Binds::Not => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::monster_hurt::STUNNED;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster::{Footing, MonsterSetup};
    use crate::monster_data::{tests::synthetic_monster, MonsterAttributes};
    use crate::engine::realm::TICK_TIME_MULT;
    use crate::monster_moves::{tests::clip, MonsterClip, MonsterMoves};
    use std::sync::Arc;

    const HOME: [i32; 3] = [0; 3];
    /// Two marks on his way home, and the one of his ghost.
    const MARKS: [([i32; 3], u16); 3] = [([0, 0, 0], 1), ([0, -3000, 0], 2), ([-500, 0, 0], 0x1009)];

    fn traits() -> Traits {
        Traits { notices: 3100, stamps: [2500, 3900], stamps_again: 240, waits: 30, lands: 2, stamp_holds: 90, blow_holds: 90, patience: 20, circle_turn: 96, squeeze: 0x2000, light: [1, 3], looks_from: 36, drains_within: 6400, drains: 0x2EE00, ghost_mark: 9, clips: [7, 8, 9, 10, 4, 1, 2, 3, 11] }
    }

    /// Him off his throne.
    pub(crate) fn free_dumah() -> MonsterBrain {
        let mut brain = dumah();
        brain.dumah.as_mut().expect("he is").binds = Binds::Not;
        brain.dumah.as_mut().expect("he is").freed = true;
        brain
    }

    fn dumah() -> MonsterBrain {
        let bytes = synthetic_monster(0, &[(640, 240, 2, 2, false)]);
        let attributes = MonsterAttributes::parse(&bytes).expect("monster");
        let mut moves = MonsterMoves::parse(&bytes, None).expect("moves");
        let still = MonsterClip { root: vec![[0; 3]; 3], ..clip() };
        moves.variants[0].enums = vec![0; 0x30];
        (moves.variants[0].enums[WALK], moves.variants[0].enums[RUN]) = (5, 5);
        (moves.variants[0].walk_turn, moves.variants[0].run_turn) = (64, 64);
        moves.variants[0].combat.as_mut().expect("combat").reach = 1000;
        (moves.attacks[0].chain, moves.attacks[0].distance, moves.attacks[0].height, moves.attacks[0].chances) = (vec![6], 275, 200, [100; 12]);
        (moves.attacks[0].opens, moves.attacks[0].closes) = ((0, 0), (0, 9));
        moves.clips = vec![Some(still); 12];
        moves.clips[5] = Some(clip());
        moves.dumah = Some(traits());
        let mut brain = MonsterBrain::new(MonsterSetup { moves: Some(Arc::new(moves)), ..MonsterSetup::new(&attributes, &[]).expect("setup") });
        brain.create(Footing::Ground);
        brain.lair(&MARKS, true);
        brain
    }

    /// One tick with Raziel `at` a place. He stands still.
    fn tick(brain: &mut MonsterBrain, position: &mut [i32; 3], at: [i32; 3]) -> MonsterAct {
        let prey = Prey { position: at, sight_point: [at[0], at[1], at[2] + 317], silent: false, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() };
        let (distance, local) = perception::relative(*position, brain.facing(), at);
        brain.remember(Sensed { distance, local, senses: SEEN, fresh: false, expires: u64::MAX });
        if let Some(known) = brain.sensed_mut() {
            (known.distance, known.local) = (distance, local);
        }
        brain.fight.doing = crate::engine::monster_fight::IN_REACH;
        let act = brain.think(*position, &prey, None, &CollisionMesh::default());
        *position = act.place.unwrap_or([position[0] + act.step[0], position[1] + act.step[1], position[2]]);
        act
    }

    #[test]
    fn he_stays_bound_until_he_is_told() {
        let (mut brain, mut at) = (dumah(), HOME);
        for _ in 0..200 {
            assert_eq!(tick(&mut brain, &mut at, [0, -900, 0]), MonsterAct::default());
        }
        assert_eq!((brain.state(), brain.shown().map(|shown| shown.anim), brain.tells(at)), (STANDING, Some(4), Some([0; 2])));
        brain.told(2, HOME);
        for _ in 0..200 {
            tick(&mut brain, &mut at, [0, -900, 0]);
        }
        assert!(brain.is_free() && brain.state() != STANDING);
        assert_eq!(brain.tells(at), Some([1; 2]));
        assert!(brain.note().freed);
    }

    #[test]
    fn his_ghost_leaves_the_throne_and_only_hunts_there() {
        let (mut brain, mut at) = (dumah(), HOME);
        let mut realm = Realm::default();
        realm.request_shift();
        brain.sees_realm(&realm, true);
        tick(&mut brain, &mut at, [0, -900, 0]);
        assert_eq!(at, HOME, "one still sees him");
        (0..40).for_each(|_| drop(realm.step(TICK_TIME_MULT)));
        assert_eq!(brain.haze(&realm), fading::ALL);
        brain.sees_realm(&realm, true);
        tick(&mut brain, &mut at, [0, -900, 0]);
        assert_eq!(at, [-500, 0, 0]);
        let realm = Realm::settled_spectral();
        assert_eq!(brain.haze(&realm), 0);
        brain.sees_realm(&realm, true);
        for _ in 0..60 {
            tick(&mut brain, &mut at, [-500, -900, 0]);
        }
        assert_eq!(brain.state(), STANDING);
        brain.told(5, HOME);
        for _ in 0..60 {
            tick(&mut brain, &mut at, [-500, -900, 0]);
        }
        assert_ne!(brain.state(), STANDING);
        brain.sees_realm(&Realm::default(), true);
        tick(&mut brain, &mut at, [-500, -900, 0]);
        assert_eq!((at, brain.state()), (HOME, STANDING), "his body is still bound");
    }

    /// Him, free, and what he does in so many ticks.
    fn fight(at: [i32; 3], ticks: usize) -> (MonsterBrain, [i32; 3], Vec<(usize, MonsterAct)>) {
        let (mut brain, mut position) = (dumah(), HOME);
        brain.told(4, HOME);
        let acts = (0..ticks).map(|count| (count, tick(&mut brain, &mut position, at)));
        let acts: Vec<_> = acts.collect();
        (brain, position, acts)
    }

    #[test]
    fn he_stamps_when_one_is_far() {
        let (.., acts) = fight([0, -2900, 0], 400);
        let shakes: Vec<_> = acts.iter().filter(|(_, act)| act.shakes).collect();
        assert_eq!(shakes.len(), 1, "not again for a while");
        assert!(shakes[0].0 > 59, "he waits for a second");
        assert_eq!(shakes[0].1.holds, Some(180));
    }

    #[test]
    fn he_binds_the_one_he_hits_and_drains_it() {
        let victim = [0, -1500, 0];
        let (brain, position, acts) = fight(victim, 900);
        let blows: Vec<_> = acts.iter().filter_map(|(count, act)| Some((*count, act.damage?, act.holds))).collect();
        let [(first, _, Some(180)), (then, 0x2000, None), ..] = blows[..] else { panic!("{blows:?}") };
        assert!(then > first + 60);
        let drinks = acts.iter().position(|(_, act)| act.drains.is_some()).expect("he drinks");
        assert!(drinks > then);
        assert_eq!((brain.drinks_with(), brain.circle()), (Some(36), None));
        assert!(acts[drinks..].iter().all(|(_, act)| act.drains == Some(0x2EE00)), "as long as he sees it");
        assert_eq!(brain.facing(), perception::facing_toward(position, victim) & 0xfff);
    }

    #[test]
    fn a_blow_makes_him_reel_but_not_again_at_once() {
        let (mut brain, mut at, _) = fight([0, -1500, 0], 20);
        let blow = Blow { from: [0, -1500, 0], damage: 0x9000, push_distance: 100, push_frames: 4, fire: false };
        assert!(brain.take_blow(at, blow));
        assert_eq!(brain.state(), REELING);
        for _ in 0..60 {
            tick(&mut brain, &mut at, [0, -1500, 0]);
        }
        assert!(!brain.take_blow(at, blow));
        assert_eq!(brain.note().lost, 0);
        brain.told(0, at);
        assert_eq!(brain.state(), DYING);
    }

    #[test]
    fn the_soul_reaver_frees_his_victim_but_does_not_make_him_reel() {
        let (mut brain, mut at, _) = fight([0, -1500, 0], 300);
        assert!(brain.dumah.as_ref().is_some_and(|boss| boss.binds != Binds::Not));
        brain.setup.model_flags |= 2;
        assert!(brain.open_to_the_reaver() && brain.invites_a_try());
        brain.quail();
        assert!(brain.state() != STUNNED && brain.tear());
        assert!(brain.dumah.as_ref().is_some_and(|boss| boss.binds == Binds::Not));
        tick(&mut brain, &mut at, [0, -1500, 0]);
        assert_ne!(brain.state(), REELING);
        assert!(!brain.tear(), "not again at once");
        let mut bound = dumah();
        bound.setup.model_flags |= 2;
        assert!(!bound.open_to_the_reaver() && !bound.invites_a_try());
    }

    #[test]
    fn a_change_of_realm_and_a_scene_stop_him() {
        let (mut brain, mut at, _) = fight([0, -1500, 0], 300);
        let mut realm = Realm::default();
        realm.request_shift();
        brain.sees_realm(&realm, true);
        for _ in 0..60 {
            tick(&mut brain, &mut at, [0, -1500, 0]);
            assert_eq!(brain.state(), STANDING, "also free, until it is over");
        }
        brain.sees_realm(&Realm::settled_spectral(), true);
        for _ in 0..20 {
            tick(&mut brain, &mut at, [0, -1500, 0]);
        }
        assert_ne!(brain.state(), STANDING);
        brain.held_by_scene();
        assert_eq!(brain.state(), STANDING);
    }

    #[test]
    fn his_ghost_reels_before_it_hunts_and_his_bound_body_does_not() {
        let blow = Blow { from: [0, -900, 0], damage: 0x1000, push_distance: 0, push_frames: 1, fire: false };
        let (mut brain, mut at) = (dumah(), HOME);
        tick(&mut brain, &mut at, [0, -900, 0]);
        assert!(brain.take_blow(at, blow));
        tick(&mut brain, &mut at, [0, -900, 0]);
        assert_eq!(brain.state(), STANDING);
        let (mut brain, mut at) = (dumah(), HOME);
        brain.sees_realm(&Realm::settled_spectral(), true);
        tick(&mut brain, &mut at, [0, -900, 0]);
        assert!(brain.take_blow(at, blow));
        tick(&mut brain, &mut at, [0, -900, 0]);
        assert_eq!(brain.state(), REELING);
    }

    #[test]
    fn he_goes_home_along_the_marks() {
        let (mut brain, mut at) = (dumah(), [0, -3500, 0]);
        brain.told(4, HOME);
        let far = [0, -20_000, 0];
        brain.sees_realm(&Realm::default(), false);
        for _ in 0..3000 {
            tick(&mut brain, &mut at, far);
        }
        assert_eq!(brain.state(), RETURNING);
        assert!(flat(at, HOME) < BY_MARK, "{at:?}");
        assert_eq!(brain.facing(), 0);
    }
}

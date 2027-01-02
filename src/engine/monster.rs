//! A placed monster's AI settings at creation: the model variant's defaults
//! combined with the placed record's parameter list, in the original
//! initialiser's order (`docs/notes/monster-params.md` §2 and §7).

use crate::engine::collision::CollisionMesh;
use crate::engine::fading::{Fading, Peek};
use crate::engine::kain::Kain;
use crate::engine::dumah::Dumah;
use crate::engine::rahab::Rahab;
use crate::engine::zephon::Zephon;
use crate::engine::melchiah::Melchiah;
use crate::engine::flame_thrower::{Jet, FIRING};
use crate::engine::monster_ambush::{HIDING, NONE, SPRINGING};
use crate::engine::monster_burrow::Burrow;
use crate::engine::monster_lurk::{Lurk, LURKING};
use crate::engine::monster_cling::Cling;
use crate::engine::monster_vault::Vault;
use crate::engine::monster_fight::{Fight, MonsterAct};
use crate::engine::monster_ghost::{Ghost, Pull, FLEEING};
use crate::engine::monster_swim::Swim;
use crate::engine::monster_wander::{Wander, WANDERING};
use crate::engine::drinking::{self, DRINKING};
use crate::engine::monster_ground::Soil;
use crate::engine::monster_hurt::{DODGING, FALLING, Hurt, SWIMMING};
use crate::engine::planner::Path;
use crate::engine::frame::afar::Who;
use crate::engine::monster_rivals::Rival;
use crate::engine::perception::{self, PLAYER_TYPE, Prey, Sensed};
use crate::engine::player_physics::{TIME_MULT_PER_TICK, approach};
use crate::engine::monster_allies::Ally;
use crate::level::InstanceParam;
use crate::monster_data::{MonsterAttributes, MonsterVariant};
use crate::monster_moves::MonsterMoves;

/// The default horizontal vision cone: `0x800` (180 degrees).
pub const DEFAULT_CONE_HORIZONTAL: i16 = 0x800;
/// The default vertical vision cone: `0x400` (90 degrees).
pub const DEFAULT_CONE_VERTICAL: i16 = 0x400;
/// The state number before the first state is entered.
pub const NO_STATE: i32 = -1;

/// The settings the AI states read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterSetup {
    /// The variant actually used (the selector clamped to the variant count).
    pub variant_index: usize,
    pub variant: MonsterVariant,
    /// Current behaviour (`B+0x26E`) and the remembered initial one (`+0x26F`).
    pub behaviour: u8,
    pub initial_behaviour: u8,
    /// Triggered behaviour (`B+0x270`).
    pub triggered_behaviour: u8,
    /// Command 4 or the variant default (`B+0x248`).
    pub distance_a: i16,
    /// Command 5 or the variant default (`B+0x250`).
    pub distance_b: i16,
    /// Command 22 or the variant default (`B+0x252`).
    pub sense_radius: i16,
    /// Commands 23 and 24, in 4096-per-turn angle units.
    pub cone: [i16; 2],
    /// Command 14: the zones the monster may chase in; empty = anywhere.
    pub zones: Vec<i16>,
    /// The marks of the level it walks by, over and over, with behaviour 3.
    pub route: Vec<i16>,
    /// Command 9: drops a soul on death; the value feeds the soul's timer.
    pub soul: Option<i16>,
    /// Command 15: the body's soul is an object placed on its own.
    pub placed_soul: bool,
    /// The id of that object, `0` for none, and the variant that the body becomes
    /// when it is a wraith that gets into it.
    pub soul_id: u32,
    pub possessed: Option<(usize, MonsterVariant)>,
    /// Command 12: the mark that it watches from its hiding place, `0` for none.
    pub watches: u8,
    /// Command 20: its behaviour once it has sprung.
    pub after_spring: Option<u8>,
    /// Command 25: how it comes out, `0` with an attack.
    pub comes_out: u8,
    /// Command 17: it calls nobody.
    pub quiet: bool,
    /// Command 16: how a monster placed dead died; `0` is run through.
    pub death: u8,
    /// The health it has lost before, in 1/4096 units.
    pub lost: i64,
    /// Dumah: nothing binds him any more, by a saved game.
    pub freed: bool,
    /// The realm flag: the variant's spectral byte, toggled by command 3.
    pub spectral: bool,
    /// Model flag `0x10000`.
    pub boss: bool,
    /// The whole model flags word: the kind key of the function-table
    /// registry (`docs/notes/monster-params.md` §8).
    pub model_flags: u32,
    /// The look-from bone's rest position in the model.
    pub eye: [i32; 3],
    pub eye_bone: usize,
    /// The bones of its neck and of its head, `0` for none.
    pub neck: [usize; 2],
    /// The authored facing (the placed record's rotation about z).
    pub facing: i64,
    /// The model's attacks and clips.
    pub moves: Option<std::sync::Arc<MonsterMoves>>,
}

/// `arg × 4096 / 360` truncated toward zero, as the initialiser converts
/// degrees.
fn degrees_to_angle(degrees: i32) -> i16 {
    (degrees.wrapping_mul(0x1000) / 360) as i16
}

impl MonsterSetup {
    /// Build the settings. `None` when the model lists no variant.
    pub fn new(attributes: &MonsterAttributes, params: &[InstanceParam]) -> Option<Self> {
        let first = |param: &InstanceParam| param.args.first().copied().unwrap_or(0);
        // Pass 1: the command walk. Some commands store at once (the variant
        // selector, the cone, the lists, the soul); the others are held until
        // the variant defaults have been written.
        let mut selector = attributes.default_variant;
        let mut cone = [DEFAULT_CONE_HORIZONTAL, DEFAULT_CONE_VERTICAL];
        let mut zones = Vec::new();
        let mut soul = None;
        let mut route = Vec::new();
        let (mut soul_id, mut death) = (0, 0);
        let (mut watches, mut after_spring, mut comes_out) = (0, None, 0);
        let (mut toggle_realm, mut quiet) = (false, false);
        let (mut initial, mut triggered) = (None, None);
        let (mut distance_a, mut distance_b, mut sense) = (0, 0, 0);
        for param in params {
            match param.command {
                1 => initial = Some(first(param) as u8),
                2 => triggered = Some(first(param) as u8),
                3 => toggle_realm = true,
                4 => distance_a = first(param),
                5 => distance_b = first(param),
                6 => selector = first(param) as u8,
                9 => soul = Some(if param.args.is_empty() { 0 } else { first(param) as i16 }),
                10 => route = param.args.iter().map(|&arg| arg as i16).take_while(|&mark| mark != 0).collect(),
                12 => watches = first(param) as u8,
                20 => after_spring = Some(first(param) as u8).filter(|&behaviour| behaviour != 0xff),
                25 => comes_out = first(param) as u8,
                15 => soul_id = first(param) as u32,
                16 => death = first(param) as u8,
                17 => quiet = true,
                14 => zones = param.args.iter().map(|&arg| arg as i16).collect(),
                22 => sense = first(param),
                23 => cone[0] = degrees_to_angle(first(param)),
                24 => cone[1] = degrees_to_angle(first(param)),
                _ => {}
            }
        }
        // Pass 2: the variant defaults. The selector is clamped to the last
        // variant.
        let count = attributes.variants.len();
        if count == 0 {
            return None;
        }
        let variant_index = usize::from(selector).min(count - 1);
        let variant = attributes.variants[variant_index];
        let mut setup = Self {
            variant_index,
            variant,
            behaviour: variant.initial_behaviour,
            initial_behaviour: variant.initial_behaviour,
            triggered_behaviour: variant.triggered_behaviour,
            distance_a: variant.distance_a,
            distance_b: variant.distance_b,
            sense_radius: variant.sense_radius,
            cone,
            zones,
            route,
            soul,
            placed_soul: soul_id != 0,
            soul_id,
            possessed: attributes.variants.get(drinking::POSSESSED).map(|&variant| (drinking::POSSESSED, variant)),
            lost: 0,
            freed: false,
            death,
            watches,
            after_spring,
            comes_out,
            quiet,
            spectral: variant.spectral,
            boss: attributes.flags & 0x10000 != 0,
            model_flags: attributes.flags,
            eye: attributes.eye.get(variant_index).copied().unwrap_or_default(),
            eye_bone: attributes.eye_bone.into(),
            neck: attributes.neck.map(usize::from),
            facing: 0,
            moves: attributes.moves.get(variant_index).cloned().flatten(),
        };
        // Pass 3: the held commands. Distances and the radius apply only
        // when non-zero.
        if let Some(value) = initial {
            setup.behaviour = value;
            setup.initial_behaviour = value;
        }
        if let Some(value) = triggered {
            setup.triggered_behaviour = value;
        }
        if toggle_realm {
            setup.spectral = !setup.spectral;
        }
        if distance_b != 0 {
            setup.distance_b = distance_b as i16;
        }
        if distance_a != 0 {
            setup.distance_a = distance_a as i16;
        }
        if sense != 0 {
            setup.sense_radius = sense as i16;
        }
        // Triggered behaviour 8 forces behaviour 4 unless it is 4 or 16.
        if setup.triggered_behaviour == 8 && !matches!(setup.initial_behaviour, 4 | 16) {
            setup.behaviour = 4;
            setup.initial_behaviour = 4;
        }
        Some(setup)
    }

    /// Whether it has no cone of its own to spring in.
    pub fn watches_all_round(&self) -> bool {
        self.cone == [DEFAULT_CONE_HORIZONTAL, DEFAULT_CONE_VERTICAL]
    }

    /// One report line.
    pub fn line(&self) -> String {
        let zones = self.zones.iter().map(i16::to_string).collect::<Vec<_>>().join(",");
        format!(
            "setup variant={} behaviour={} triggered={} sense={} cone={},{} distance_a={} distance_b={} zones={} soul={} spectral={} boss={}",
            self.variant_index,
            self.behaviour,
            self.triggered_behaviour,
            self.sense_radius,
            self.cone[0],
            self.cone[1],
            self.distance_a,
            self.distance_b,
            if zones.is_empty() { "-".to_string() } else { zones },
            self.soul.map_or_else(|| "-".to_string(), |value| value.to_string()),
            u8::from(self.spectral),
            u8::from(self.boss)
        )
    }
}

/// How far below a monster the creation probe looks for ground before the
/// "on ground" flag is set (the probe's minimum depth while the flag is clear).
pub const GROUND_PROBE_DEPTH: i32 = 400;

/// The first state for a fresh monster, as the default creation routine picks
/// it from the behaviour: 4 → 20, 16 → 26, 13 → 23, otherwise 2 on ground and
/// 4 in the air.
pub fn initial_state(behaviour: u8, on_ground: bool) -> i32 {
    match behaviour {
        4 => 20,
        16 => 26,
        13 => 23,
        _ if on_ground => 2,
        _ => 4,
    }
}

/// Hunters and villagers.
pub const HUMANS: u32 = 0xC000;
/// The swimmers' and the wall crawlers' kinds.
pub const SWIMMER: u32 = 0x82;
pub const CRAWLER: u32 = 0x102;
/// A crawler with a floor this near under it does not look for a wall.
pub const CRAWLER_FLOOR: i32 = 320;

/// Where a fresh monster is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Footing {
    Ground,
    Air,
    /// Under the surface of the water.
    Water,
    /// In the air with no floor under it.
    Nothing,
    /// A crawler that holds on to a wall.
    Wall,
}

/// Engine ticks per second.
pub(super) const TICKS_PER_SECOND: u64 = 60;

/// The kinds whose own creation routine switches to state 2 after the
/// default one, unconditionally for a fresh monster: the soul (`4`) and four
/// boss kinds. The wall crawler (`0x102`) does it only when an attach probe
/// succeeds, which is not modelled.
pub const KINDS_STARTING_IN_STATE_2: [u32; 5] = [0x4, 0x10202, 0x10082, 0x410002, 0x10102];

/// One live monster's AI state: its settings, the state number and the
/// state-switch bookkeeping (`docs/notes/monster-params.md` §3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterBrain {
    pub setup: MonsterSetup,
    state: i32,
    previous: i32,
    entry_pending: bool,
    /// The id of the unit that its enemy is in.
    foe_unit: Option<i16>,
    /// The last place that it had in a unit where it may be, and whether it is in
    /// another one.
    allowed_at: Option<[i32; 3]>,
    pub(super) astray: bool,
    /// It does nothing where it was placed: a crawler on its wall, or a
    /// monster with nothing to fall on.
    pub(super) stays: bool,
    /// It comes out of its hiding place, and the mark that it watches there.
    pub(super) comes_out: bool,
    pub(super) watched: Option<[i32; 3]>,
    pub burrow: Burrow,
    pub lurk: Lurk,
    pub cling: Cling,
    pub vault: Vault,
    pub(super) swim: Option<Swim>,
    /// The direction it faces, 4096 units per turn; `0` looks along `-y`.
    facing: i64,
    /// What it remembers of the player.
    sensed: Option<Sensed>,
    /// The other monsters that it knows of, which of them is its enemy now, if not
    /// Raziel, and who strikes it.
    pub(super) rivals: Vec<Rival>,
    pub(super) rival: Option<Who>,
    pub(super) blamed: Option<Who>,
    /// Ticks this monster has lived through: its plane's clock.
    clock: u64,
    /// State 24 ends when the clock passes this.
    alert_until: u64,
    /// Where it was placed: behaviour 7 stays near it.
    home: [i32; 3],
    /// What a scene sent it to do.
    pub(super) duty: Option<Duty>,
    /// Its way to the one it chases. Without one it goes straight there.
    pub(super) path: Option<Box<Path>>,
    /// It wants a path, and as many as there can be are taken.
    pub(super) pathless: bool,
    pub(super) fight: Fight,
    pub(super) jet: Jet,
    pub(super) throw: crate::engine::thrown::Throw,
    /// Raziel hurt it: he is its enemy until it forgets him.
    pub(super) wronged: bool,
    /// It has just called its kind, and it has been called.
    pub(super) calling: bool,
    pub(super) called: bool,
    /// The nearest of its kind, for one that looks for company.
    pub(super) ally: Option<Ally>,
    pub(super) hurt: Hurt,
    /// Its blow has landed on him and it has not drunk yet, and when it stops.
    pub(super) thirsty: bool,
    pub(super) drinks_until: u64,
    pub(super) ghost: Ghost,
    pub(super) conduct: crate::engine::monster_manners::Conduct,
    pub(super) sip: crate::engine::monster_sip::Sip,
    /// Who it is for the others.
    pub(super) me: Option<crate::engine::frame::afar::Who>,
    /// It swoops on its enemy, also after a blow came between.
    pub(super) swooping: bool,
    pub(super) wander: Wander,
    pub(super) soil: Soil,
    /// Its enemy is where it may not go.
    pub(super) barred: bool,
    /// And how high the floor is there.
    pub(super) floor_there: Option<i32>,
    /// How transparent it is by itself.
    pub(super) fading: Fading,
    pub(super) peek: Peek,
    pub(super) melchiah: Option<Box<Melchiah>>,
    pub(super) kain: Option<Box<Kain>>,
    pub(super) zephon: Option<Box<Zephon>>,
    pub(super) rahab: Option<Box<Rahab>>,
    pub(super) dumah: Option<Box<Dumah>>,
    pub(super) head: crate::engine::monster_head::Head,
}

/// What a scene makes a monster do with its own legs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duty {
    Walk([i32; 3]),
    Turn(i64),
}

impl MonsterBrain {
    /// A fresh monster: no state until [`MonsterBrain::create`].
    pub fn new(setup: MonsterSetup) -> Self {
        let facing = setup.facing & 0xfff;
        Self {
            hurt: Hurt::of(setup.lost),
            thirsty: false,
            drinks_until: 0,
            setup,
            state: NO_STATE,
            previous: NO_STATE,
            entry_pending: false,
            foe_unit: None,
            allowed_at: None,
            astray: false,
            stays: false,
            soil: Soil::default(),
            barred: false,
            floor_there: None,
            comes_out: false,
            watched: None,
            burrow: Burrow::default(),
            lurk: Lurk::default(),
            cling: Cling::default(),
            vault: Vault::default(),
            swim: None,
            facing,
            sensed: None,
            rivals: Vec::new(),
            rival: None,
            blamed: None,
            clock: 0,
            alert_until: 0,
            home: [0; 3],
            duty: None,
            path: None,
            pathless: false,
            fight: Fight::new(0),
            jet: Jet::default(),
            throw: Default::default(),
            wronged: false,
            calling: false,
            called: false,
            ally: None,
            ghost: Ghost::default(),
            sip: Default::default(),
            conduct: Default::default(),
            me: None,
            swooping: false,
            wander: Wander::default(),
            fading: Fading::default(),
            peek: Peek::default(),
            melchiah: None,
            kain: None,
            zephon: None,
            rahab: None,
            dumah: None,
            head: Default::default(),
        }
    }

    /// Set where it was placed and what its random numbers start from.
    pub fn place(mut self, home: [i32; 3], seed: u32) -> Self {
        (self.home, self.fight) = (home, Fight::new(seed));
        self
    }

    pub fn home(&self) -> [i32; 3] {
        self.home
    }

    /// It is in another unit now, at `position` there, whose zero is `shift` away.
    pub fn travels(&mut self, shift: [i32; 3], position: [i32; 3], marks: &[([i32; 3], u16)]) {
        let moved = |at: [i32; 3]| [0, 1, 2].map(|axis| at[axis] + shift[axis]);
        (self.home, self.stays) = (moved(self.home), false);
        self.allowed_at = self.allowed_at.map(moved);
        if let Some(Duty::Walk(at)) = &mut self.duty {
            *at = moved(*at);
        }
        if let Some(path) = &mut self.path {
            path.travels(shift);
        }
        self.wander.travels(shift);
        self.cling.travels(shift, marks);
        self.vault.travels(shift);
        // It is a mark of the unit it was in.
        self.watched = None;
        if let Some(boss) = &mut self.dumah {
            boss.travels(shift, position, marks);
        }
    }

    pub(super) fn pass_time(&mut self) {
        self.clock += 1;
        self.haunt();
    }

    pub(super) fn clock(&self) -> u64 {
        self.clock
    }

    /// The creation step: the initial state is switched to by where it is, and
    /// its entry runs at once.
    pub fn create(&mut self, footing: Footing) {
        let mut state = initial_state(self.setup.behaviour, footing == Footing::Ground);
        if state == FALLING && footing == Footing::Water && self.setup.model_flags == SWIMMER {
            state = SWIMMING;
        }
        if state == HIDING && footing == Footing::Air {
            state = FALLING;
        }
        self.switch(state);
        if footing == Footing::Wall && self.setup.initial_behaviour != 16 {
            self.switch(2);
            self.holds_on();
        }
        self.stays |= state == FALLING && footing == Footing::Nothing;
        // A kind's own routine runs the default one first, then may switch
        // again before the pending entry runs.
        if KINDS_STARTING_IN_STATE_2.contains(&self.setup.model_flags) {
            self.switch(2);
        }
        self.run_pending_entry();
        if self.setup.initial_behaviour == crate::engine::weapons::PLACED_DEAD {
            self.lie();
        }
    }

    pub fn state(&self) -> i32 {
        self.state
    }

    pub fn previous(&self) -> i32 {
        self.previous
    }

    pub fn entry_pending(&self) -> bool {
        self.entry_pending
    }

    pub(super) fn take_entry(&mut self) -> bool {
        std::mem::take(&mut self.entry_pending)
    }

    /// The deferred switch: the previous state is remembered only when no
    /// entry is already pending; the new state's entry runs after the current
    /// process returns.
    pub fn switch(&mut self, state: i32) {
        if !self.entry_pending {
            self.previous = self.state;
        }
        self.thirsty &= self.state != DRINKING;
        self.state = state;
        self.stays = false;
        self.burrow.switches(state);
        self.lurk.switches(state);
        self.cling.switches();
        (self.barred, self.floor_there) = (false, None);
        self.entry_pending = true;
    }

    pub(super) fn enters_nothing(&mut self) {
        self.entry_pending = false;
    }

    /// Run the pending entry of a modelled state.
    pub fn run_pending_entry(&mut self) {
        if !std::mem::take(&mut self.entry_pending) {
            return;
        }
        self.enter_as_melchiah();
        match self.state {
            crate::engine::melchiah::PROWLING if self.melchiah.is_some() => {}
            6 => self.start_attack(),
            HIDING => self.start_hiding(),
            SPRINGING => self.start_spring(),
            LURKING => self.starts_to_lurk(),
            FIRING => self.enter_firing(),
            DRINKING if self.mortal() => self.starts_to_give(),
            DRINKING => self.starts_to_drink(),
            25 => self.play_alert(),
            DODGING => self.step_aside(),
            FLEEING => {
                self.stands_up();
                self.start_running();
            }
            WANDERING if self.duty.is_none() => self.start_wandering(),
            2 if !self.stays && !self.cling.holds() => {
                self.forgets_manners();
                self.rest();
            }
            3 | 7..=17 | 29 => {}
            FALLING if self.falls() => self.enter_hurt(self.home),
            23 => {
                self.fall_dead();
                if self.is_human() && !self.corpse() {
                    self.leaves_maggot();
                }
            }
            _ => self.stand(),
        }
        if self.state == 24 {
            let alert = u64::try_from(self.setup.variant.alert_ms).unwrap_or(0);
            self.alert_until = self.clock + alert * TICKS_PER_SECOND / 1000;
        }
    }

    pub fn facing(&self) -> i64 {
        self.facing
    }

    /// What the monster remembers of the player, enemy or not.
    pub fn sensed(&self) -> Option<&Sensed> {
        self.sensed.as_ref()
    }

    pub(super) fn sensed_mut(&mut self) -> Option<&mut Sensed> {
        self.sensed.as_mut()
    }

    /// Who it is for the others.
    pub fn is_called(&mut self, me: crate::engine::frame::afar::Who) {
        self.me = Some(me);
    }

    pub(super) fn is_enemy(&self) -> bool {
        self.wronged || self.setup.variant.enemies & PLAYER_TYPE != 0
    }

    /// Humans take Raziel for an enemy from now on (`docs/notes/monster-perception.md` §3).
    pub fn turns_on_him(&mut self) {
        if self.setup.model_flags & HUMANS != 0 && self.setup.variant.enemies & PLAYER_TYPE == 0 {
            self.setup.variant.enemies |= PLAYER_TYPE;
            self.sensed.iter_mut().for_each(|record| record.fresh = true);
        }
    }

    /// When it would forget the player if it noticed him now.
    pub(super) fn memory_until(&self) -> u64 {
        let memory = u64::try_from(self.setup.variant.memory_seconds).unwrap_or(0);
        self.clock + memory * TICKS_PER_SECOND
    }

    pub(super) fn remember(&mut self, record: Sensed) {
        let expires = record.expires;
        self.sensed.get_or_insert(record).expires = expires;
    }

    pub(super) fn face(&mut self, facing: i64) {
        self.facing = facing & 0xfff;
    }

    /// The sense pass on this monster's turn: forget an expired record, then
    /// measure the player again.
    pub fn refresh_senses(&mut self, position: [i32; 3], prey: &Prey, walls: &CollisionMesh) {
        if let Some(record) = self.sensed.as_mut() {
            if record.senses == 0 && self.clock > record.expires {
                (self.sensed, self.wronged) = (None, false);
            } else {
                record.senses = 0;
            }
        }
        let eye = perception::body_point(position, self.setup.eye, self.facing);
        let senses = &self.setup.variant.senses;
        let Some((distance, local, bits)) =
            perception::sense(senses, position, eye, self.facing + self.looks_aside(), prey, walls)
        else {
            return;
        };
        if self.rival.is_none() {
            self.watches(position, prey, distance, bits & perception::SEEN != 0);
        }
        self.takes_notice(distance, local, bits);
    }

    /// What its senses tell it of him.
    pub(super) fn takes_notice(&mut self, distance: i64, local: [i64; 3], bits: u8) {
        let expires = self.memory_until();
        match self.sensed.as_mut() {
            Some(record) => {
                // A known enemy keeps being tracked; only a sense that fires
                // renews the memory.
                (record.distance, record.local) = (distance, local);
                record.senses |= bits;
                if bits != 0 {
                    record.expires = expires;
                }
            }
            None if bits != 0 => {
                self.sensed = Some(Sensed { distance, local, senses: bits, fresh: true, expires });
            }
            None => {}
        }
    }

    /// What its enemy is doing.
    pub(super) fn watches(&mut self, position: [i32; 3], prey: &Prey, distance: i64, seen: bool) {
        let (reach, threat) = (self.reach(), self.threat());
        self.fight.watch(position, prey, distance, reach);
        self.fight.watch_attack(position, prey, distance, threat, seen);
    }

    /// Command 14: whether it may go into the unit with this id.
    fn may_be_in(&self, unit: Option<i16>) -> bool {
        self.setup.zones.is_empty() || unit.is_none_or(|unit| self.setup.zones.contains(&unit))
    }

    pub(super) fn follows_him(&self) -> bool {
        self.may_be_in(self.foe_unit)
    }

    /// Where it goes back to from a unit that it may not be in.
    pub(super) fn way_back(&self) -> Option<[i32; 3]> {
        self.allowed_at.filter(|_| self.astray)
    }

    /// Its enemy is in the unit with this id.
    pub fn hears_where(&mut self, unit: Option<i16>) {
        self.foe_unit = unit;
    }

    /// One tick of the modelled part of the monster process
    /// (`docs/notes/monster-perception.md` §4): report a newly noticed enemy,
    /// run the state, then the entry of a state it switched to.
    /// `zone` is the id of the unit that the monster is in.
    /// Returns the step its clip takes and the damage it deals.
    pub fn think(&mut self, position: [i32; 3], prey: &Prey, zone: Option<i16>, walls: &CollisionMesh) -> MonsterAct {
        self.clock += 1;
        // The first one is where it was placed. In the water it does not look where it is.
        self.allowed_at.get_or_insert(position);
        self.haunt();
        if self.stays {
            return MonsterAct::default();
        }
        let target = prey.position;
        if self.petrified() {
            self.stay_stone();
            return MonsterAct::default();
        }
        let mut act = MonsterAct { step: self.advance_clip(prey), ..MonsterAct::default() };
        if self.kain_thinks(position, prey, &mut act) {
            return act;
        }
        if let Some(pull) = self.drawn(position, walls) {
            match pull {
                Pull::Step([x, y, z]) => (act.step, act.rises) = ([x, y], z),
                Pull::Place(place) => (act.step, act.put) = ([0; 2], Some(place)),
            }
            return act;
        }
        let known = self.enemy();
        if self.cling.holds() {
            act.step = [0; 2];
            self.clings(position, prey, known, walls, &mut act);
            return act;
        }
        if self.climbs(position, prey, known, walls) {
            if self.cling.holds() {
                act.step = [0; 2];
            }
            return act;
        }
        if self.vaults(position, known, &mut act) || self.swim_thinks(position, prey, known, walls, &mut act) || self.zephon_thinks(position, prey, known, &mut act) || self.rahab_thinks(position, prey, known, &mut act) || self.dumah_thinks(position, prey, known, &mut act) || self.melchiah_thinks(position, prey, known, &mut act) {
            return act;
        }
        if matches!(self.state, 3 | 7..=12 | 14..=17 | 23 | 29) || self.falls() {
            if std::mem::take(&mut self.entry_pending) {
                self.enter_hurt(position);
                self.hurts_in_water();
            }
            let push = if self.drifts(position, walls, &mut act) { [0; 2] } else { self.pushed() };
            act.step = [0, 1].map(|axis| act.step[axis] + push[axis]);
            // Held or flying, his hand and the throw move it, not its clip.
            if matches!(self.state, 3 | 7 | 10 | 11 | 12 | 29) || self.falls() {
                act.step = [0; 2];
            }
            self.tick_hurt();
            self.heal();
            // The entries of these same states wait for the next tick.
            if !matches!(self.state, 3 | 7..=12 | 14..=17 | 29) && !self.falls() {
                self.run_pending_entry();
            }
            return act;
        }
        self.heal();
        let enemy = self.enemy();
        self.thirsty &= enemy.is_some();
        let called = std::mem::take(&mut self.called);
        // Each new enemy is told apart, also one that is not the one it goes for.
        let of_him = self.is_enemy() && self.sensed.is_some_and(|record| record.fresh);
        let others = self.rivals.iter().filter(|rival| rival.enemy).map(|rival| rival.record);
        let new = enemy.into_iter().chain(self.sensed.filter(|_| of_him)).chain(others).find(|record| record.fresh);
        let notice = new.map(|record| {
            match self.setup.variant.notice_range {
                Some(range) if !called && i64::from(range) > record.distance => 24,
                _ => 25,
            }
        });
        self.sensed.iter_mut().chain(self.rivals.iter_mut().map(|rival| &mut rival.record)).for_each(|record| record.fresh = false);
        let allowed = self.may_be_in(zone);
        self.astray = !allowed;
        if allowed {
            self.allowed_at = Some(position);
        }
        let calm = matches!(self.state, 2 | WANDERING);
        let honours = self.state == 2 && self.honours(position, enemy);
        match self.state {
            2 if honours => {}
            2 => {
                if !allowed {
                    self.switch(1);
                } else if let Some(record) = enemy {
                    let reach = i64::from(self.setup.distance_b);
                    if self.scared(record.distance) {
                        self.switch(FLEEING);
                    } else if (self.setup.behaviour != 7 || record.distance <= reach) && self.may_be_in(self.foe_unit) {
                        self.switch(13);
                    } else {
                        self.turn_toward(position, target);
                    }
                } else {
                    self.rests_on();
                }
            }
            24 | 25 => {
                let over = if self.state == 24 { self.clock > self.alert_until } else { self.alert_played() };
                if over {
                    self.switch(if self.setup.behaviour == 8 { 20 } else { 13 });
                }
                if enemy.is_some() {
                    self.turn_toward(position, target);
                }
            }
            // Its step ends, or it knows none.
            DODGING if !self.entry_pending && (self.shown().is_none() || self.alert_played()) => self.switch(13),
            13 if self.thirsty && enemy.is_some() => self.switch(DRINKING),
            DRINKING if self.mortal() => act.gives = self.gives(position),
            DRINKING => {
                self.drink(position, prey, enemy, &mut act);
                self.levels(position, prey, &mut act);
            }
            1 => {
                if !self.swoops(position, prey, enemy, &mut act) && !self.tunnels(position, prey, enemy, &mut act.place) {
                    self.chase(position, prey, enemy, walls);
                }
            }
            FLEEING => self.flee(position, prey, enemy, allowed, walls),
            WANDERING => self.wanders(position, prey, enemy, walls),
            LURKING => self.lurks(position, prey, enemy),
            HIDING if self.digs() => self.hides_under(position, prey, enemy),
            HIDING => self.hides(position, prey, enemy),
            6 | SPRINGING | 13 if enemy.is_none() => self.switch(2),
            6 if self.ghost.eats => act.eats = self.eats(),
            6 | SPRINGING => {
                let own = self.own_step();
                act.step = [0, 1].map(|axis| act.step[axis] + own[axis]);
                act.damage = self.attack(position, prey);
            }
            FIRING if self.throws_flames() => act.scorches = self.fire(position, prey, enemy),
            FIRING => act.shot = self.throws(position, prey, enemy.is_some()),
            13 if !allowed => self.switch(1),
            13 => {
                if let Some(record) = enemy {
                    act.draws = record.distance < self.reach() && self.draws();
                    self.decide(position, prey, record, walls);
                    self.levels(position, prey, &mut act);
                }
            }
            _ => {}
        }
        if let Some(state) = notice.filter(|_| calm) {
            self.switch(state);
        }
        // Whatever it does, to notice Raziel calls up what it was placed for. Another monster does not.
        if of_him && self.setup.triggered_behaviour != NONE {
            self.setup.behaviour = self.setup.triggered_behaviour;
        }
        self.run_pending_entry();
        act
    }

    /// Turn toward a point at the variant's rate.
    pub(super) fn turn_toward(&mut self, position: [i32; 3], target: [i32; 3]) {
        self.turn_at(position, target, i64::from(self.setup.variant.turn_rate));
    }

    /// Turn to an angle at the variant's rate. `true` when it looks there.
    pub(super) fn turn_to(&mut self, yaw: i64) -> bool {
        let step = (i64::from(self.setup.variant.turn_rate) * TIME_MULT_PER_TICK) >> 12;
        self.facing = approach(self.facing, yaw & 0xfff, step);
        self.facing == yaw & 0xfff
    }

    /// Turn toward a point at a rate per 1/30 s.
    pub(super) fn turn_at(&mut self, position: [i32; 3], target: [i32; 3], rate: i64) {
        let step = (rate * TIME_MULT_PER_TICK) >> 12;
        self.facing = approach(self.facing, perception::facing_toward(position, target), step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster_data::tests::synthetic_monster;

    fn attributes(variants: &[(i16, i16, u8, u8, bool)]) -> MonsterAttributes {
        MonsterAttributes::parse(&synthetic_monster(0, variants)).expect("monster")
    }

    fn param(command: u16, args: &[i32]) -> InstanceParam {
        InstanceParam { command, args: args.to_vec() }
    }

    #[test]
    fn no_list_takes_the_variant_defaults() {
        let setup = MonsterSetup::new(&attributes(&[(640, 240, 2, 6, true)]), &[]).unwrap();
        assert_eq!((setup.behaviour, setup.triggered_behaviour), (2, 6));
        assert_eq!((setup.sense_radius, setup.distance_a, setup.distance_b), (640, 1000, 500));
        assert_eq!(setup.cone, [0x800, 0x400]);
        assert!(setup.spectral && setup.boss);
        assert_eq!(setup.soul, None);
    }

    #[test]
    fn the_list_overrides_after_the_defaults() {
        let model = attributes(&[(640, 240, 2, 11, false), (900, 128, 1, 11, false)]);
        let list = [
            param(6, &[5]),
            param(1, &[4]),
            param(2, &[8]),
            param(22, &[6000]),
            param(23, &[90]),
            param(14, &[-4796, -4795]),
            param(9, &[70]),
            param(3, &[]),
            param(5, &[0]),
        ];
        let setup = MonsterSetup::new(&model, &list).unwrap();
        assert_eq!(setup.variant_index, 1, "selector 5 clamps to the last variant");
        let mut grown = model.clone();
        grown.eye = vec![[0, 0, 500], [0, 0, 700]];
        assert_eq!(MonsterSetup::new(&grown, &list).unwrap().eye, [0, 0, 700], "the bones of its variant");
        assert_eq!((setup.behaviour, setup.triggered_behaviour), (4, 8));
        assert_eq!(setup.sense_radius, 6000);
        assert_eq!(setup.cone, [1024, 0x400], "90 degrees");
        assert_eq!(setup.zones, vec![-4796, -4795]);
        assert_eq!(setup.soul, Some(70));
        assert!(setup.spectral, "command 3 toggles the realm flag");
        assert_eq!(setup.distance_b, 500, "a zero distance keeps the default");
    }

    #[test]
    fn the_initial_state_follows_the_behaviour_and_the_ground() {
        assert_eq!(initial_state(4, true), 20);
        assert_eq!(initial_state(16, false), 26);
        assert_eq!(initial_state(13, true), 23);
        assert_eq!(initial_state(2, true), 2);
        assert_eq!(initial_state(2, false), 4);
        assert_eq!(initial_state(0, true), 2);
    }

    #[test]
    fn switching_remembers_the_previous_state_once_per_entry() {
        let setup = MonsterSetup::new(&attributes(&[(640, 240, 2, 6, false)]), &[]).unwrap();
        let mut brain = MonsterBrain::new(setup.clone());
        assert_eq!(brain.state(), NO_STATE);
        brain.create(Footing::Ground);
        assert_eq!((brain.state(), brain.previous(), brain.entry_pending()), (2, NO_STATE, false));
        brain.switch(13);
        brain.switch(19);
        assert_eq!((brain.state(), brain.previous()), (19, 2), "the second switch keeps the first previous");
        brain.run_pending_entry();
        brain.switch(2);
        assert_eq!(brain.previous(), 19);

        let mut soul = MonsterBrain::new(MonsterSetup { model_flags: 0x4, ..setup });
        soul.create(Footing::Air);
        assert_eq!((soul.state(), soul.previous()), (2, NO_STATE), "the soul kind starts in 2 even in the air");
    }

    #[test]
    fn where_it_is_placed_decides_whether_it_falls() {
        let placed = |model_flags, footing| {
            let setup = MonsterSetup::new(&attributes(&[(640, 240, 2, 6, false)]), &[]).unwrap();
            let mut brain = MonsterBrain::new(MonsterSetup { model_flags, ..setup });
            brain.create(footing);
            (brain.state(), brain.falls())
        };
        assert_eq!(placed(0x1002, Footing::Air), (FALLING, true));
        assert_eq!(placed(0x1002, Footing::Nothing), (FALLING, false));
        assert_eq!(placed(0x1002, Footing::Water), (FALLING, true), "only a swimmer stays in the water");
        assert_eq!(placed(SWIMMER, Footing::Water), (SWIMMING, false));
        assert_eq!(placed(SWIMMER, Footing::Air), (FALLING, true));
        assert_eq!(placed(CRAWLER, Footing::Wall), (2, false));

        let mut crawler = watcher();
        crawler.setup.model_flags = CRAWLER;
        crawler.create(Footing::Wall);
        step(&mut crawler, prey(0, 60000, true));
        assert_eq!(crawler.state(), 2);
        (0..210).for_each(|_| step(&mut crawler, prey(0, -1000, true)));
        assert!(crawler.flying(), "it lets go of the wall some time after it sees him");
    }

    /// A monster at the origin facing `-y`, in state 2.
    fn watcher() -> MonsterBrain {
        let setup = MonsterSetup::new(&attributes(&[(640, 240, 2, 6, false)]), &[]).unwrap();
        let mut brain = MonsterBrain::new(setup);
        brain.create(Footing::Ground);
        brain
    }

    /// One tick with the sense turn.
    fn step(brain: &mut MonsterBrain, prey: Prey) {
        brain.refresh_senses([0; 3], &prey, &CollisionMesh::default());
        brain.think([0; 3], &prey, Some(385), &CollisionMesh::default());
    }

    fn prey(x: i32, y: i32, silent: bool) -> Prey {
        Prey { position: [x, y, 0], sight_point: [x, y, 0], silent, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    #[test]
    fn noticing_the_player_picks_the_state_by_distance() {
        let mut far = watcher();
        step(&mut far, prey(0, -3000, true));
        assert_eq!((far.state(), far.previous()), (25, 2));
        assert_eq!(far.setup.behaviour, 6, "the triggered behaviour is installed");

        let mut near = watcher();
        step(&mut near, prey(0, -1000, true));
        assert_eq!(near.state(), 24);
        for _ in 0..30 {
            step(&mut near, prey(0, -1000, true));
            assert_eq!(near.state(), 24, "500 ms are 30 ticks");
        }
        step(&mut near, prey(0, -1000, true));
        assert_eq!(near.state(), 13);
    }

    #[test]
    fn a_monster_that_hears_the_player_turns_to_face_them() {
        let mut brain = watcher();
        step(&mut brain, prey(5, 1000, true));
        assert_eq!((brain.state(), brain.facing()), (2, 0), "behind and silent: unnoticed");
        step(&mut brain, prey(5, 1000, false));
        assert_eq!(brain.state(), 24);
        step(&mut brain, prey(5, 1000, false));
        assert_eq!(brain.facing(), 120, "240 per frame is 120 per tick");
        for _ in 0..20 {
            step(&mut brain, prey(5, 1000, false));
        }
        assert_eq!(brain.facing(), 0x800 - 3);
    }

    #[test]
    fn the_player_is_forgotten_after_the_memory_time() {
        let mut brain = watcher();
        step(&mut brain, prey(0, -1000, false));
        // Beyond the sense limit nothing refreshes the record.
        let gone = prey(0, -20_000, false);
        for _ in 0..300 {
            step(&mut brain, gone);
            assert!(brain.sensed().is_some(), "remembered for five seconds");
        }
        for _ in 0..3 {
            step(&mut brain, gone);
        }
        assert!(brain.sensed().is_none());
        assert_eq!(brain.state(), 2, "state 13 falls back to 2");
    }

    #[test]
    fn a_monster_outside_its_zones_leaves_state_2_and_a_non_enemy_ignores_the_player() {
        let mut brain = watcher();
        brain.setup.zones = vec![7];
        step(&mut brain, prey(0, -20_000, true));
        assert_eq!(brain.state(), 1);

        let mut villager = watcher();
        villager.setup.variant.enemies = 2;
        step(&mut villager, prey(0, -1000, false));
        assert_eq!(villager.state(), 2);
    }

    #[test]
    fn it_does_not_follow_him_into_a_unit_that_it_may_not_be_in() {
        let mut brain = watcher();
        brain.setup.zones = vec![385];
        brain.hears_where(Some(7));
        step(&mut brain, prey(0, -3000, true));
        brain.switch(2);
        for _ in 0..300 {
            step(&mut brain, prey(0, -3000, true));
        }
        assert_eq!(brain.state(), 2, "it only watches");
        brain.hears_where(Some(385));
        step(&mut brain, prey(0, -3000, true));
        step(&mut brain, prey(0, -3000, true));
        assert_ne!(brain.state(), 2);
    }

    #[test]
    fn out_of_its_units_it_goes_back_to_where_it_was() {
        let mut brain = watcher();
        brain.setup.zones = vec![385];
        let him = prey(0, -3000, true);
        step(&mut brain, him);
        brain.travels([500, 0, 0], [500, 0, 0], &[]);
        brain.switch(1);
        brain.think([900, 0, 0], &him, Some(7), &CollisionMesh::default());
        assert_eq!((brain.state(), brain.seeks([900, 0, 0], &him)), (1, Some([500, 0, 0])));
        brain.think([500, 0, 0], &him, Some(385), &CollisionMesh::default());
        assert_ne!(brain.seeks([500, 0, 0], &him), Some([500, 0, 0]), "it is back");
    }

    #[test]
    fn one_that_was_never_in_its_units_goes_to_where_it_was_placed() {
        let mut brain = watcher();
        brain.setup.zones = vec![385];
        let him = prey(0, -3000, true);
        brain.think([500, 0, 0], &him, Some(7), &CollisionMesh::default());
        brain.switch(1);
        brain.think([900, 0, 0], &him, Some(7), &CollisionMesh::default());
        assert_eq!(brain.seeks([900, 0, 0], &him), Some([500, 0, 0]));
    }

    #[test]
    fn triggered_behaviour_8_forces_behaviour_4() {
        let model = attributes(&[(640, 240, 2, 8, false)]);
        let setup = MonsterSetup::new(&model, &[]).unwrap();
        assert_eq!((setup.behaviour, setup.initial_behaviour), (4, 4));
        let kept = MonsterSetup::new(&model, &[param(1, &[16])]).unwrap();
        assert_eq!(kept.behaviour, 16, "16 is kept");
        assert_eq!(MonsterSetup::new(&model, &[param(9, &[])]).unwrap().soul, Some(0));
    }
}

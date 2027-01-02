//! What a hit does to a monster (`docs/notes/monster-combat.md` section 8):
//! states 8, 9, 16 and 23 of [`MonsterBrain`].

use crate::engine::blood::{Bleeding, Blood, Flow, Wound};
use crate::engine::dissolve::Dissolving;
use crate::engine::drinking::POSSESSED;
use crate::engine::glyphs;
use crate::engine::kain::Drone;
use crate::engine::live::LiveId;
use crate::engine::memory::Wounds;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::Play;
use crate::engine::monster_ghost::{FLEEING, SHAKE, TIMID};
use crate::engine::perception::{self, Sensed};
use crate::engine::player_physics::TIME_MULT_PER_TICK;
use crate::level::TerrainGroup;
use crate::monster_moves::MonsterCombat;

/// How a body placed dead died, when it was by water.
const DROWNED: u8 = 3;

/// Reeling, stunned, dying and dead.
pub const REELING: i32 = 8;
pub const STUNNED: i32 = 9;
pub const DYING: i32 = 16;
pub const DEAD: i32 = 23;
/// A thrown staff is in it (`docs/notes/weapons.md` §7).
pub const SPEARED: i32 = 3;
/// Run through by a weapon in his hands (`docs/notes/weapons.md` §6).
pub const SKEWERED: i32 = 7;
/// Impaled on a marker (`MONSTER_STATE_TERRAINIMPALEDEATH`).
pub const IMPALED: i32 = 29;
/// Falling: after a wall or his grip, or placed in the air.
pub const FALLING: i32 = 4;
/// A swimmer that falls into the water (`docs/notes/monster-swim.md`).
pub const SWIMMING: i32 = 18;
/// In his grip, thrown, hitting a wall, breaking free, landing
/// (`docs/notes/vampire-grab.md`).
pub const GRABBED: i32 = 10;
pub const THROWN: i32 = 11;
pub const IMPACT: i32 = 12;
pub const BREAK_HOLD: i32 = 14;
pub const LANDING: i32 = 15;

/// The model flag of humans: without health they die instead of being stunned.
const HUMAN: u32 = 8;
/// A body disappears this long after it fell, in ticks (4096 ms).
const BODY_TICKS: u64 = 246;

const HURT_FRONT: usize = 0;
const HURT_BACK: usize = 1;
const STUN: usize = 5;
const RECOVER: usize = 0x0C;
const FALL: usize = 0x24;
const IN_GRIP: usize = 4;
const STRUGGLE: usize = 14;
const BREAK_FREE: usize = 15;
const FLYING: usize = 16;
const HIT_WALL: usize = 17;
const LAND: usize = 18;
const FALL_DOWN: usize = 19;
const FALL_FREE: usize = 20;
const LAND_THROWN: usize = 21;
/// What a wall does to it, and a hard landing by its fall speed.
const WALL_DAMAGE: i64 = 0x3000;
/// `MONSTER_ANIM_AGONY`: it writhes while the world kills it.
const AGONY: usize = 0x1B;
/// Its clips while a weapon goes in, once it is in, and when it rises
/// because the weapon was pulled out.
const RUN_THROUGH: usize = 0x0D;
const PIERCED: usize = 0x16;
const SPEAR: usize = 0x19;
const RISE: usize = 0x17;
/// A weapon that never goes in lets it go this long after its clip (1000 ms).
const LET_GO: u64 = 60;
/// The model flag of vampires.
pub(super) const VAMPIRE: u32 = 2;
/// Its clips on a marker: a level one (a spike out of a wall), or a steep one.
const ON_LEVEL_SPIKE: usize = 0x20;
const ON_STEEP_SPIKE: usize = 0x1F;
/// Stone, by the glyph of that name.
pub const PETRIFIED: i32 = 30;
/// It steps aside from a finishing blow that came too soon.
pub const DODGING: i32 = 22;
/// How long: 7000 ms, and it turns back in the last 1000.
const STONE_TICKS: u64 = 420;
const STONE_FADES: u64 = 60;
/// Its clip when the glyph of sound takes its health.
const DEAFENED: usize = 0x2B;
/// Stunned by the light of the sun.
const DAZZLED: usize = 0x2C;
/// The state of a monster the world only hurts (empty in the original).
pub const HARMED: i32 = 17;

/// What of the world reaches a monster (`0x100000C`'s data).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    Water = 0x10,
    Fire = 0x20,
    Sun = 0x40,
}

impl Exposure {
    /// What a face of the level does, by the flags of its terrain group, in a
    /// unit that lies in the `sun` or not; `None` at night.
    pub fn of_ground(flags: u16, sun: Option<bool>) -> impl Iterator<Item = Self> {
        let sun = flags & TerrainGroup::SHADE == 0 && sun.is_some_and(|sunny| sunny || flags & TerrainGroup::SUN != 0);
        let (water, fire) = (flags & TerrainGroup::WATER != 0, flags & TerrainGroup::FIRE != 0);
        [(water, Self::Water), (fire, Self::Fire), (sun, Self::Sun)].into_iter().filter_map(|(does, what)| does.then_some(what))
    }
}

/// How long a body burns (10000 ms), and how long one that the water killed
/// steams (12000 ms).
const BURNING: u64 = 600;
const STEAMING: u64 = 720;

/// What a glyph's wave does to a monster, besides its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spell {
    Nothing,
    /// It bleeds light: it dies burning.
    Burns,
    /// It writhes and gets up again.
    Writhes,
    /// The sun stuns it, which only one that hides outlives.
    Dazzled,
    /// It flies off.
    Thrown,
}

/// One hit on a monster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blow {
    /// Where the attacker stands.
    pub from: [i32; 3],
    pub damage: i64,
    /// How far it pushes back, and in how many 1/30 s frames.
    pub push_distance: i64,
    pub push_frames: i64,
    /// It sets it on fire: the Soul Reaver of the forge.
    pub fire: bool,
}

/// What a monster remembers of its wounds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Hurt {
    /// Health lost, in 1/4096 units.
    lost: i64,
    /// A script made it twice as strong.
    doubled: bool,
    blow: Option<Blow>,
    /// The push: distance along its facing, length in ticks, ticks done.
    push: (i64, i64, i64),
    /// Stunned and unable to heal until its clock passes these.
    stunned_until: u64,
    weak_until: u64,
    dead_since: u64,
    /// Raziel was its enemy when it fell dead, and nobody has asked yet.
    by_him: bool,
    /// Its soul has come out.
    souled: bool,
    /// It breaks free of his grip when its clock passes this.
    free_at: u64,
    /// Its blood flows until its clock passes this.
    gushes_until: u64,
    /// The frame that the clip of a weapon going in had, and the blood that it draws now.
    entering: Option<(u64, i64)>,
    flow: Option<Flow>,
    /// What of the world is killing it, and when it falls over.
    cause: Option<Exposure>,
    falls_at: u64,
    /// It is stone until its clock passes this.
    stone_until: u64,
    /// Its clip while it is stunned by a glyph, and whether that goes on.
    dazed: Option<(usize, bool)>,
    /// It is in flames until its clock passes this.
    burns_until: u64,
    steams_until: u64,
    /// On a marker: its clip, and whether it has ended (it is dead then).
    spike_clip: usize,
    pinned: bool,
    /// A weapon is in it.
    pierced: bool,
    /// Its body stays: it has a soul to come back, or was placed dead.
    kept: bool,
    /// Its soul is out and not eaten: the body waits.
    waits: bool,
    /// It was placed dead and has not risen since.
    placed: bool,
    /// Dead, it is getting up again.
    rising: bool,
    /// The Soul Reaver finished it: its body breaks when it is dead.
    torn: bool,
}

impl Hurt {
    pub(super) fn of(lost: i64) -> Self {
        Self { lost, ..Self::default() }
    }
}

pub(super) fn ticks(ms: i16) -> u64 {
    u64::try_from(ms).unwrap_or(0) * 60 / 1000
}

impl MonsterBrain {
    pub(super) fn combat(&self) -> Option<&MonsterCombat> {
        self.setup.moves.as_ref()?.variants.get(self.setup.variant_index)?.combat.as_ref()
    }

    pub(super) fn mortal(&self) -> bool {
        self.setup.model_flags & HUMAN != 0
    }

    /// What a saved game keeps of it.
    pub fn note(&self) -> Wounds {
        Wounds { lost: self.hurt.lost, dead: self.defeated() && !self.weak(), souled: self.hurt.souled, freed: self.is_free(), possessed: self.setup.variant_index == POSSESSED && self.setup.model_flags & VAMPIRE != 0, as_placed: self.corpse() && self.state() == DEAD && matches!(self.setup.death, 0 | DROWNED) }
    }

    /// Dead, and its body will go.
    pub fn fades(&self) -> bool {
        self.defeated() && !self.weak() && !self.stays_dead()
    }

    /// What is left of its health, in the units of the damage.
    pub fn health(&self) -> i64 {
        (self.combat().map_or(0, |combat| combat.health) - (self.hurt.lost >> 12)).max(0)
    }

    /// It lies or is falling dead, or is a weak creature of the spectral
    /// realm: it no longer blocks or gets hit.
    pub fn defeated(&self) -> bool {
        matches!(self.state(), DYING | DEAD | IMPALED | SKEWERED | SPEARED) || self.weak()
    }

    /// A vampire that can be run through.
    pub fn open_to_a_stab(&self) -> bool {
        self.setup.model_flags & (VAMPIRE | HUMAN) == VAMPIRE && self.defenceless()
    }

    /// Stunned, or not aware of him: a staff finishes it.
    pub fn defenceless(&self) -> bool {
        let busy = self.defeated() || self.falls() || matches!(self.state(), GRABBED | THROWN | IMPACT | BREAK_HOLD | LANDING);
        let unaware = self.enemy().is_none() || self.state() == 24;
        !self.setup.boss && !busy && !self.entry_pending() && (self.state() == STUNNED || unaware)
    }

    /// The Soul Reaver finishes it: a human and what is stone always, a vampire while
    /// it cannot heal after a stun, which is longer than it lies stunned.
    pub fn open_to_the_reaver(&self) -> bool {
        if self.kain().is_some() {
            return !self.vanished();
        }
        if let Some(open) = self.dumah_open() {
            return open;
        }
        let busy = self.defeated() || self.falls() || matches!(self.state(), GRABBED | THROWN | IMPACT | BREAK_HOLD | LANDING);
        let weak = self.setup.model_flags & VAMPIRE != 0 && self.clock() < self.hurt.weak_until;
        !self.setup.boss && !busy && self.hurt.cause.is_none() && (self.mortal() || weak || self.petrified())
    }

    /// He can try to finish it, whether that works or not. With Kain it always works.
    pub fn invites_a_try(&self) -> bool {
        self.kain().is_none() && self.dumah_open().unwrap_or(true) && self.setup.model_flags & (VAMPIRE | HUMAN) != 0 && !self.defeated() && !self.petrified() && self.hurt.cause.is_none()
    }

    /// He tried it too soon: it looks at him and steps aside, unless it is busy with
    /// something else.
    pub fn dodge(&mut self, toward: i64) {
        if !self.setup.boss && matches!(self.state(), 1 | 2 | 5 | 13) {
            self.face(toward);
            self.switch(DODGING);
        }
    }

    /// `0x1000023`: he begins to finish it, and it stands stunned.
    pub fn quail(&mut self) {
        if self.petrified() || self.kain().is_some() || self.is_dumah() {
            return;
        }
        (self.hurt.blow, self.hurt.push) = (None, (0, 0, 0));
        self.switch(STUNNED);
    }

    /// The same message with its blow: it is torn. Returns whether it counted.
    pub fn tear(&mut self) -> bool {
        self.feels_the_reaver();
        if let Some(counts) = self.kain_struck().or_else(|| self.dumah_shorn()) {
            return counts;
        }
        if self.defeated() || self.hurt.cause.is_some() {
            return false;
        }
        self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        self.hurt.torn = true;
        self.switch(DYING);
        true
    }

    /// Its body stays where it dies.
    pub(super) fn keep_body(&mut self) {
        self.hurt.kept = true;
    }

    /// It dies in flames, and stays black.
    pub(super) fn burn_to_death(&mut self) {
        self.killed_by(Exposure::Fire);
    }

    /// `0x40017`: a script kills it, by one of the original's list of causes.
    pub fn perish(&mut self, of: u8) {
        if self.defeated() {
            return;
        }
        match of {
            0 => self.killed_by(Exposure::Fire),
            1 => self.killed_by(Exposure::Sun),
            2 => self.killed_by(Exposure::Water),
            _ => {
                self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
                (self.hurt.blow, self.hurt.push) = (None, (0, 0, 0));
                // Sound shakes it before it falls over.
                self.hurt.dazed = (of == 3).then_some((DEAFENED, false));
                self.switch(DYING);
            }
        }
    }

    /// All its health goes with its soul.
    pub(super) fn loses_all(&mut self) {
        self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        (self.hurt.blow, self.hurt.push, self.hurt.souled) = (None, (0, 0, 0), true);
    }

    /// Lose the health of a blow and nothing else. Returns what is left.
    pub(super) fn wounds(&mut self, blow: Blow) -> i64 {
        self.lose(blow.damage);
        self.health()
    }

    /// It breaks in pieces as it dies.
    pub(super) fn tears(&mut self) {
        self.hurt.torn = true;
    }

    /// Its body breaks now.
    pub fn breaks(&self) -> bool {
        self.hurt.torn && self.lifeless()
    }

    /// `0x100000A`: he runs it through, `facing` him.
    pub fn skewer(&mut self, facing: i64) {
        self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        (self.hurt.pierced, self.hurt.push) = (false, (0, 0, 0));
        self.face(facing);
        self.switch(SKEWERED);
    }

    /// The same message again: the weapon is in it.
    pub fn pierce(&mut self) -> bool {
        if self.state() != SKEWERED {
            return false;
        }
        (self.hurt.pierced, self.hurt.kept) = (true, true);
        if !self.play_action(PIERCED, false) {
            self.stand();
        }
        true
    }

    /// `0x1000019`: a thrown staff goes in and stays.
    pub fn spear(&mut self) {
        self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        (self.hurt.pierced, self.hurt.push) = (true, (0, 0, 0));
        self.hurt.kept = self.setup.model_flags & (VAMPIRE | HUMAN) == VAMPIRE;
        self.switch(SPEARED);
    }

    /// Placed dead: its body stays, and its soul may be placed elsewhere.
    pub(super) fn lie(&mut self) {
        (self.hurt.souled, self.hurt.kept, self.hurt.placed) = (self.setup.placed_soul, true, true);
    }

    /// Placed dead, and still so.
    pub fn corpse(&self) -> bool {
        self.hurt.placed
    }

    /// A dead body as its level placed it. It has weight too: over no floor it falls.
    pub fn limp(&self) -> bool {
        self.corpse() && self.state() == DEAD && !self.hurt.rising
    }

    /// The water killed it: it sinks to the ground, also once it is dead.
    pub fn sinks_drowned(&self) -> bool {
        self.drowned() && matches!(self.state(), DYING | DEAD) && !self.hurt.rising
    }

    fn drowned(&self) -> bool {
        self.hurt.cause == Some(Exposure::Water) || self.corpse() && self.setup.death == DROWNED
    }

    /// It lies drowned, and now the surface of the water is under it.
    pub fn dries(&self, height: i32, water: Option<i32>) -> bool {
        self.state() == DEAD && !self.hurt.rising && self.drowned() && self.stays_dead() && water.is_none_or(|water| water < height)
    }

    /// `0x100001B`: the weapon is pulled out of the dead body, which gets up.
    pub fn pull_out(&mut self) {
        if self.state() == DEAD && self.stays_dead() && !self.hurt.rising {
            self.hurt = Hurt { rising: true, ..Hurt::default() };
            if !self.play_action(RISE, false) {
                self.stand();
            }
        }
    }

    /// The dead body does not go: something holds it, or its soul is still out.
    fn stays_dead(&self) -> bool {
        self.hurt.kept || self.hurt.waits
    }

    /// Its soul was eaten: nothing comes back to the body, and it fades.
    pub fn soulless(&mut self) {
        if self.stays_dead() {
            (self.hurt.kept, self.hurt.waits) = (false, false);
            self.fall_dead();
            self.leaves_maggot();
        }
    }

    /// It lies dead, or hangs dead on a marker.
    pub(super) fn lifeless(&self) -> bool {
        self.state() == DEAD && !self.hurt.rising || self.state() == IMPALED && self.hurt.pinned
    }

    /// What a script asks of it: whether it is dead, and whether it is dying,
    /// with a weapon in it, on a marker or from the last blow.
    pub fn fate(&self) -> (bool, bool) {
        let settled = !self.entry_pending();
        let dying = matches!(self.state(), SPEARED | SKEWERED | DYING | IMPALED);
        (settled && self.state() == DEAD && !self.hurt.rising, settled && dying)
    }

    /// `0x100001C`: a marker takes it. `level` when the marker's tilt is
    /// within `0x2AA` of level.
    pub fn impale(&mut self, level: bool) {
        self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        (self.hurt.spike_clip, self.hurt.pinned) = (if level { ON_LEVEL_SPIKE } else { ON_STEEP_SPIKE }, false);
        self.switch(IMPALED);
    }

    /// Once, when it lies dead: what its soul gives (`MON_DeadEntry`, which
    /// calls `MON_BirthSoul`). Humans die of blows, vampires of the world
    /// (`exposed`); both give the default `0x1000`.
    pub fn soul(&mut self) -> Option<i16> {
        if !self.lifeless() || self.hurt.souled || self.melchiah.is_some() {
            return None;
        }
        (self.hurt.souled, self.hurt.waits) = (true, true);
        Some(self.leftover())
    }

    /// `0x100000C`: the world reaches it. Its byte for that says whether it is
    /// hurt (state 17) or dies (state 16). Returns whether it is killed.
    pub fn exposed(&mut self, exposure: Exposure) -> bool {
        let burns = exposure != Exposure::Water;
        if !burns {
            self.hurt.burns_until = 0;
        }
        // A body just thrown is not reached yet. One that flies in flames still drowns.
        let leaving = self.state() == THROWN && self.entry_pending();
        if exposure == Exposure::Sun && self.is_shaded_by_water() {
            return false;
        }
        if self.defeated() || self.petrified() || self.state() == HARMED || self.hurt.cause.is_some() && burns || leaving {
            return false;
        }
        match self.fears(exposure) {
            1 => self.switch(HARMED),
            2 | 3 => {
                self.killed_by(exposure);
                return true;
            }
            _ => {}
        }
        false
    }

    pub(super) fn killed_by(&mut self, exposure: Exposure) {
        let burns = exposure != Exposure::Water;
        self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        self.hurt.cause = Some(exposure);
        if burns {
            self.hurt.burns_until = self.clock() + BURNING;
        }
        // In flames it flies on, and dies after it lands.
        if !burns || !self.falls() && !matches!(self.state(), THROWN | IMPACT | LANDING) {
            self.switch(DYING);
        }
    }

    /// The wave of the glyph `slot`, from `from`, comes to it at `position`
    /// (`docs/notes/glyphs.md`). Bosses feel none.
    pub fn enchant(&mut self, slot: usize, position: [i32; 3], from: [i32; 3]) -> Spell {
        if self.setup.boss || self.defeated() || self.petrified() || self.hurt.cause.is_some() || self.held() {
            return Spell::Nothing;
        }
        if self.lurk.is_hidden() {
            return self.is_found_by(slot);
        }
        let sound = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index)).map_or(0, |variant| variant.vulns.sound);
        match slot {
            glyphs::FORCE if !self.flying() && self.swim.is_none() => return Spell::Thrown,
            glyphs::STONE => self.switch(PETRIFIED),
            glyphs::SOUND if sound != 0 => {
                self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
                self.daze(DEAFENED, false);
            }
            // It only writhes, as a vampire in water, and gets up again.
            glyphs::WATER if self.fears(Exposure::Water) != 0 && !self.mortal() => {
                self.daze(AGONY, true);
                return Spell::Writhes;
            }
            glyphs::FIRE if self.fears(Exposure::Fire) != 0 => {
                self.killed_by(Exposure::Fire);
                return Spell::Burns;
            }
            // Also those that can walk in the sun of the world.
            glyphs::SUNLIGHT if !self.mortal() => {
                self.killed_by(Exposure::Sun);
                return Spell::Burns;
            }
            // A human is not hurt, but notices him.
            glyphs::SUNLIGHT => self.notice(position, from),
            _ => {}
        }
        Spell::Nothing
    }

    /// The bones that the light of its burning body goes along.
    pub fn light_bones(&self) -> Option<[[usize; 2]; 5]> {
        self.setup.moves.as_ref().map(|moves| moves.burns.glows)
    }

    /// What the water, or else the sun, does to one that hides.
    pub(super) fn is_dazed_by(&mut self, spell: Spell) {
        self.daze(if spell == Spell::Dazzled { DAZZLED } else { AGONY }, true);
    }

    fn daze(&mut self, clip: usize, looping: bool) {
        (self.hurt.blow, self.hurt.push) = (None, (0, 0, 0));
        self.hurt.dazed = Some((clip, looping));
        self.switch(STUNNED);
    }

    pub fn petrified(&self) -> bool {
        self.state() == PETRIFIED
    }

    /// How much of it is stone, up to `0x1000`.
    pub fn stone(&self) -> u16 {
        let left = if self.entry_pending() { STONE_TICKS } else { self.hurt.stone_until.saturating_sub(self.clock()) };
        if self.petrified() { (left.min(STONE_FADES) * 0x1000 / STONE_FADES) as u16 } else { 0 }
    }

    /// One tick as stone: it does not move.
    pub(super) fn stay_stone(&mut self) {
        if self.take_entry() {
            self.hurt.stone_until = self.clock() + STONE_TICKS;
        } else if self.clock() > self.hurt.stone_until {
            self.switch(2);
        }
    }

    /// A weapon strikes it while it is stone: it dies. Returns whether it was.
    pub fn smash(&mut self) -> bool {
        if !self.petrified() {
            return false;
        }
        self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        (self.hurt.blow, self.fight.play) = (None, None);
        self.switch(DYING);
        true
    }

    /// Its byte for what the world does: 0 is nothing.
    pub fn fears(&self, exposure: Exposure) -> u8 {
        let variant = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index));
        variant.map_or(0, |variant| match exposure {
            Exposure::Water => variant.vulns.water,
            Exposure::Fire => variant.vulns.fire,
            Exposure::Sun => variant.vulns.sun,
        })
    }

    /// The fire or the water left its dead body black. Of a human, only fire.
    pub fn charred(&self) -> bool {
        let chars = |cause| cause == Exposure::Fire || !self.mortal();
        self.state() == DEAD && !self.hurt.rising && self.hurt.cause.is_some_and(chars)
    }

    /// Stunned, it can be taken: not a monster that never breaks free.
    pub fn grabbable(&self) -> bool {
        self.state() == STUNNED && !self.entry_pending() && !self.is_faint() && self.combat().is_some_and(|combat| combat.hold_ms > 0)
    }

    /// `0x1000002`: in his grip, facing him (`facing` is its own angle).
    pub fn grab(&mut self, facing: i64) {
        let hold = self.combat().map_or(0, |combat| ticks(combat.hold_ms));
        self.hurt.free_at = self.clock() + hold;
        self.face(facing);
        self.switch(GRABBED);
    }

    /// `0x1000003`: thrown, it turns away from him and flies.
    pub fn throw(&mut self) {
        self.switch(THROWN);
    }

    /// It hangs in his grip, also while it breaks free.
    pub fn held(&self) -> bool {
        matches!(self.state(), GRABBED | BREAK_HOLD)
    }

    /// It flies: thrown or knocked against a wall.
    pub fn flying(&self) -> bool {
        matches!(self.state(), THROWN | IMPACT) || self.falls() || self.cling.leaps() || self.vault.flies() && self.state() == 1
    }

    /// The point he holds it by at this moment of its clip, seen from its bone 2.
    pub fn hung_by(&self) -> Option<[i32; 3]> {
        let (play, moves) = (self.fight.play.as_ref()?, self.setup.moves.as_ref()?);
        let (keys, clip) = (moves.hung.get(&play.anim())?, moves.clip(play.anim())?);
        let key = usize::try_from(play.time() / clip.key_time.max(1)).ok()?;
        keys.get(key).or(keys.last()).copied()
    }

    /// It drops: after hitting a wall, breaking out of his grip, or from where
    /// it was placed.
    pub fn falls(&self) -> bool {
        self.state() == FALLING && !self.stays
    }

    /// `0x1000007` while thrown: it hits a wall and falls. Without health it
    /// bleeds for a while. Returns whether it was thrown.
    pub fn hit_wall(&mut self) -> bool {
        if self.state() != THROWN {
            return false;
        }
        self.lose(WALL_DAMAGE);
        if self.health() == 0 {
            self.hurt.gushes_until = self.clock() + self.combat().map_or(0, |combat| ticks(combat.weak_ms));
        }
        self.switch(IMPACT);
        true
    }

    /// What a blow draws from it.
    pub fn blood(&self) -> Blood {
        if !self.feels_blows() { Blood::Nothing } else { Blood::of(self.setup.model_flags) }
    }

    /// A wound that no other body made, as monster `id`.
    pub fn own_wound(&self, id: LiveId, drops: i32) -> Option<Wound> {
        let bone = self.setup.moves.as_ref()?.bleeds[1];
        Some(Wound { by: id, bone, still: true, flow: Flow::Drops(drops), blood: self.blood(), on: None, burns: false })
    }

    /// A weapon goes in, or has.
    pub fn run_through(&self) -> bool {
        matches!(self.state(), SPEARED | SKEWERED)
    }

    /// The blood that a weapon or a marker in it draws in this tick, as monster `id`.
    pub fn take_flow(&mut self, id: LiveId) -> Option<Wound> {
        let flow = self.hurt.flow.take()?;
        let bone = self.setup.moves.as_ref()?.pierced.0;
        Some(Wound { by: id, bone, still: false, flow, blood: Blood::Red, on: None, burns: false })
    }

    /// While the weapon goes in, two frames of the clip draw blood.
    fn bleed_through(&mut self) {
        let shown = self.shown().filter(|shown| match self.state() {
            SPEARED => true,
            SKEWERED => Some(shown.anim) == self.action(RUN_THROUGH),
            _ => false,
        });
        let clip = shown.zip(self.setup.moves.as_ref()).and_then(|(shown, moves)| Some((shown, moves.clip(shown.anim)?, moves.pierced.1)));
        let now = self.fight.play.as_ref().zip(clip).map(|(play, (shown, clip, frames))| (shown.serial, clip.frame_at(play.time()), frames));
        let was = std::mem::replace(&mut self.hurt.entering, now.map(|(serial, frame, _)| (serial, frame)));
        let Some((serial, frame, [bursts, runs])) = now else { return };
        let was = was.filter(|(before, _)| *before == serial).map_or(frame, |(_, frame)| frame);
        if was < bursts && bursts <= frame {
            self.hurt.flow = Some(Flow::Burst);
        } else if was < runs && runs <= frame {
            self.hurt.flow = Some(Flow::Runs);
        }
    }

    /// The health it has lost, all that it had, and the colour that a mark takes its
    /// skin to.
    pub fn wear(&self) -> (i64, i64, [u8; 3]) {
        let most = self.combat().map_or(0, |combat| combat.health) << 12;
        let colour = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index)).map_or([0xFF, 0, 0], |variant| variant.mark);
        (self.hurt.lost, most, colour)
    }

    /// Whether blows leave marks on it. Those of the bosses and the ghosts do not.
    pub fn is_marked(&self) -> bool {
        self.blood() == Blood::Red && self.melchiah.is_none()
    }

    /// What it loses in this frame.
    pub fn bleeding(&self) -> Vec<Bleeding> {
        // The kinds with a blood of their own do not bleed by themselves.
        if self.blood() != Blood::Red {
            return Vec::new();
        }
        let gush = self.setup.moves.as_ref().filter(|_| self.clock() < self.hurt.gushes_until);
        let gush = gush.map(|moves| Bleeding::Gush(moves.bleeds[0], self.blood()));
        let sparks = self.setup.variant_index == 2 && self.setup.model_flags & VAMPIRE != 0 && !self.lifeless();
        let alight = self.clock() < self.hurt.burns_until;
        let fire = self.setup.moves.as_ref().filter(|_| alight).map(|moves| Bleeding::Fire(moves.burns));
        let steam = self.clock() < self.hurt.steams_until && self.setup.model_flags & VAMPIRE != 0;
        gush.into_iter().chain(sparks.then_some(Bleeding::Sparks)).chain(fire).chain(steam.then_some(Bleeding::Steam)).collect()
    }

    /// It lands with this vertical speed (per frame); a hard landing hurts.
    pub fn land(&mut self, fall: i64) {
        if self.ends_leap() {
            return;
        }
        if self.ends_vault() {
            return self.switch(LANDING);
        }
        let damage = match fall {
            -0x65.. => 0,
            -0xF6.. => 0x1000,
            -0x15D.. => 0x2000,
            _ => 0x3000,
        };
        self.lose(damage);
        self.switch(LANDING);
    }

    fn lose(&mut self, damage: i64) {
        let most = self.combat().map_or(0, |combat| combat.health) << 12;
        self.hurt.lost = (self.hurt.lost + (damage << 12)).min(most);
    }

    /// One tick of the grip and throw states.
    fn tick_grip(&mut self) {
        let playing = self.fight.play.is_some_and(|play| !play.ended);
        match self.state() {
            GRABBED if self.clock() > self.hurt.free_at => self.switch(BREAK_HOLD),
            GRABBED if !playing => {
                if !self.play_action(STRUGGLE, true) {
                    self.stand();
                }
            }
            // Without health it is stunned again (its entry restarts the
            // stun's timers).
            LANDING if !playing && self.hurt.cause.is_some() => self.switch(DYING),
            IMPACT | BREAK_HOLD if !playing => self.switch(FALLING),
            LANDING if !playing => self.switch(if self.health() == 0 { STUNNED } else { 13 }),
            _ => {}
        }
    }

    /// The entries of the grip and throw states.
    fn enter_grip(&mut self) {
        let (action, looping) = match self.state() {
            GRABBED => (IN_GRIP, false),
            THROWN => (FLYING, true),
            IMPACT => (HIT_WALL, false),
            BREAK_HOLD => (BREAK_FREE, false),
            FALLING if self.previous() == BREAK_HOLD => (FALL_FREE, false),
            FALLING => (FALL_DOWN, true),
            _ if self.previous() == THROWN => (LAND_THROWN, false),
            _ => (LAND, false),
        };
        if !self.play_action(action, looping) {
            self.stand();
        }
    }

    /// What it sounds like as long as it drowns.
    pub(super) fn chokes(&self) -> Option<Drone> {
        let drowns = self.state() == DYING && !self.entry_pending() && self.hurt.cause == Some(Exposure::Water);
        drowns.then_some(Drone { sound: 0x23, pitch: 600, volume: 80, reach: 10000, grows: false })
    }

    /// How far its dead body is gone, 4096 for all.
    fn wasted(&self) -> Option<i32> {
        let wastes = self.lifeless() && !self.stays_dead() && !self.has_left();
        wastes.then(|| (self.clock().saturating_sub(self.hurt.dead_since) * 0x1000 / BODY_TICKS).min(0x1000) as i32)
    }

    /// Its dead body burns away, and how far that is.
    pub fn dissolving(&self) -> Option<Dissolving> {
        let moves = self.setup.moves.as_ref().filter(|_| !self.mortal())?;
        Some(Dissolving { ends: moves.burns.ends(), time: self.wasted()? })
    }

    pub(super) fn is_burning(&self) -> bool {
        self.clock() < self.hurt.burns_until
    }

    /// That of a human only turns transparent.
    pub(super) fn ashes(&self) -> Option<i32> {
        self.wasted().filter(|_| self.mortal())
    }

    /// Its body has lain long enough to disappear.
    pub fn gone(&self) -> bool {
        self.has_left() || self.lurk.has_left() || self.lifeless() && !self.stays_dead() && self.clock() > self.hurt.dead_since + BODY_TICKS
    }

    /// Take a hit: lose health and reel, be stunned without any left, or die.
    /// Returns whether it counted: a monster without health data takes none.
    pub fn take_blow(&mut self, position: [i32; 3], blow: Blow) -> bool {
        if let Some(counts) = self.kain_struck() {
            return counts;
        }
        if let Some(counts) = self.rahab_struck() {
            return counts;
        }
        if let Some(counts) = self.dumah_struck(position, blow) {
            return counts;
        }
        if self.zephon.is_some() {
            self.notice(position, blow.from);
            return self.zephon_struck(blow).unwrap_or(false);
        }
        if self.flinches() {
            self.hurt.blow = Some(blow);
            self.notice(position, blow.from);
            self.fight.was_hit();
            return true;
        }
        if self.is_untouchable() || self.defeated() || self.petrified() || self.hurt.cause.is_some() || self.combat().is_none_or(|combat| combat.health == 0) {
            return false;
        }
        self.hurt.lost += blow.damage << 12;
        let state = match self.health() {
            0 if self.mortal() || self.ghostly() => DYING,
            0 => STUNNED,
            _ => REELING,
        };
        if state != REELING {
            self.hurt.lost = self.combat().map_or(0, |combat| combat.health) << 12;
        }
        if blow.fire {
            self.hurt.burns_until = self.clock() + BURNING;
        }
        self.hurt.blow = Some(blow);
        // A hit also tells it where the attacker is.
        self.notice(position, blow.from);
        self.fight.was_hit();
        self.switch(state);
        true
    }

    /// Raziel has run once around it: it is stunned, as healthy as it is. Returns whether that is
    /// all; to a human it is a whole blow.
    pub fn constrict(&mut self, blow: Blow) -> bool {
        if self.mortal() {
            return false;
        }
        if !self.setup.boss && !self.is_untouchable() && !self.defeated() && !self.petrified() && self.hurt.cause.is_none() && !self.held() {
            self.hurt.dazed = None;
            self.hurt.blow = Some(Blow { damage: 0, ..blow });
            self.switch(STUNNED);
        }
        true
    }

    /// Reel from a blow that does not hurt.
    pub(super) fn flinch(&mut self, position: [i32; 3], blow: Blow) {
        self.hurt.blow = Some(blow);
        self.notice(position, blow.from);
        self.fight.was_hit();
        self.switch(REELING);
    }

    fn notice(&mut self, position: [i32; 3], from: [i32; 3]) {
        let (distance, local) = perception::relative(position, self.facing(), from);
        let expires = self.memory_until();
        let record = Sensed { distance, local, senses: 0, fresh: false, expires };
        if let Some(who) = self.blamed.take() {
            return self.turns_on(who, record);
        }
        self.wronged = true;
        self.remember(record);
    }

    /// A script doubles the health it has, or gives it back as it was.
    pub fn strengthen(&mut self, on: bool) {
        if self.hurt.doubled != on {
            let now = self.health();
            let then = if on { now * 2 } else { (now + 1) / 2 };
            self.hurt.doubled = on;
            self.hurt.lost -= (then - now) << 12;
        }
    }

    /// It drinks so much health in a frame of 1/30 s, also more than it had.
    pub(super) fn gains(&mut self, amount: i64) {
        const MOST: i64 = 0x6000;
        let full = self.combat().map_or(0, |combat| combat.health);
        if full != 0 {
            self.hurt.lost = (self.hurt.lost - amount * TIME_MULT_PER_TICK).max((full - MOST) << 12);
        }
    }

    /// Health comes back a little every frame, but not soon after a stun.
    pub(super) fn heal(&mut self) {
        let Some(combat) = self.combat() else { return };
        let gain = i64::from(combat.regain) * TIME_MULT_PER_TICK;
        if !self.mortal() && !self.ghostly() && self.clock() > self.hurt.weak_until {
            self.hurt.lost = (self.hurt.lost - gain).max(self.hurt.lost.min(0));
        }
    }

    /// Play the clip of the blow. One from the front turns it to the attacker
    /// and throws it back, one from behind throws it ahead.
    pub(super) fn react(&mut self, position: [i32; 3], push: bool) {
        let Some(blow) = self.hurt.blow.take() else { return };
        let toward = perception::facing_toward(position, blow.from);
        let off = (self.facing() - toward) & 0xfff;
        let front = off.min(0x1000 - off) <= 0x400;
        if front {
            self.face(toward);
        }
        if push {
            let distance = if front { -blow.push_distance } else { blow.push_distance };
            self.hurt.push = (distance, blow.push_frames * 2, 0);
        }
        if !self.play_action(if front { HURT_FRONT } else { HURT_BACK }, false) {
            self.stand();
        }
    }

    /// The push of this tick: fast at first, at rest when it ends.
    pub(super) fn pushed(&mut self) -> [i32; 2] {
        let (distance, length, done) = self.hurt.push;
        if done >= length {
            return [0; 2];
        }
        let covered = |ticks: i64| distance * (length * length - (length - ticks).pow(2)) / (length * length);
        let step = covered(done + 1) - covered(done);
        self.hurt.push.2 += 1;
        // A monster looks along -y.
        let ahead = perception::turned([0, -step as i32, 0], self.facing());
        ahead.map(|axis| ((axis + 2048) >> 12) as i32)
    }

    /// The push of this tick in the water, which takes all but 20 of its speed after the
    /// first frame. It loses as much as on land all the same, and so comes back.
    pub(super) fn pushed_in_water(&mut self) -> [f64; 2] {
        const MOST: f64 = 20.0;
        let (distance, length, done) = self.hurt.push;
        if done >= length {
            return [0.0; 2];
        }
        self.hurt.push.2 += 1;
        let frames = length as f64 / 2.0;
        let turned = perception::turned([0, -0x1000, 0], self.facing()).map(|part| part as f64 / f64::from(1 << 24));
        turned.map(|way| {
            let mut speed = way * 2.0 * distance as f64 / frames;
            let loses = speed / frames;
            let mut step = 0.0;
            for tick in 0..=done {
                step = speed / 2.0 - loses / 8.0;
                speed -= loses / 2.0;
                if tick % 2 == 1 {
                    speed = speed.clamp(-MOST, MOST);
                }
            }
            step
        })
    }

    /// The entries of the states a blow leads to.
    pub(super) fn enter_hurt(&mut self, position: [i32; 3]) {
        if self.state() == DYING {
            self.ghost_falls();
        }
        match self.state() {
            GRABBED | THROWN | IMPACT | BREAK_HOLD | LANDING | FALLING => self.enter_grip(),
            REELING => self.react(position, true),
            STUNNED if self.is_faint() => self.collapses(),
            STUNNED => {
                let (stun, weak) = self.combat().map_or((0, 0), |combat| (ticks(combat.stun_ms), ticks(combat.weak_ms)));
                // Dazzled, it stands so for twice as long.
                let stun = if matches!(self.hurt.dazed, Some((DAZZLED, _))) { 2 * stun } else { stun };
                (self.hurt.stunned_until, self.hurt.weak_until) = (self.clock() + stun, self.clock() + weak);
                match self.hurt.dazed {
                    Some((clip, looping)) => {
                        self.fight.play = None;
                        if !self.play_action(clip, looping) {
                            self.stand();
                        }
                    }
                    None => self.react(position, true),
                }
            }
            DYING if self.hurt.cause.is_some() => self.enter_agony(),
            DYING if self.hurt.torn || self.is_emptied() => {
                self.fight.play = None;
                if !self.play_action(FALL, false) {
                    self.stand();
                }
            }
            DYING if self.hurt.dazed.is_some() => {
                self.fight.play = None;
                let shaken = self.hurt.dazed.take().is_some_and(|(clip, looping)| self.play_action(clip, looping));
                if !shaken {
                    self.react(position, false);
                }
            }
            SKEWERED => {
                self.fight.play = None;
                self.hurt.free_at = self.clock() + LET_GO;
                if !self.play_action(RUN_THROUGH, false) {
                    self.stand();
                }
            }
            SPEARED => {
                self.fight.play = None;
                if !self.play_action(SPEAR, false) {
                    self.stand();
                }
            }
            IMPALED => {
                self.fight.play = None;
                self.hurt.flow = Some(Flow::Runs);
                if !self.play_action(self.hurt.spike_clip, false) {
                    self.stand();
                }
            }
            _ => self.react(position, false),
        }
    }

    /// `MON_GeneralDeathEntry` for the world's causes: in water it writhes
    /// 3000 ms; burning, 2000 ms, and a human falls over at once.
    fn enter_agony(&mut self) {
        self.fight.play = None;
        let (ms, agony) = match self.hurt.cause {
            Some(Exposure::Water) => (3000, true),
            _ => (2000, !self.mortal()),
        };
        self.hurt.falls_at = self.clock() + ticks(ms);
        match self.hurt.cause {
            Some(Exposure::Water) => self.hurt.steams_until = self.clock() + STEAMING,
            _ => self.hurt.burns_until = self.clock() + BURNING,
        }
        let played = if agony { self.play_action(AGONY, true) } else { self.play_action(FALL, false) };
        if !played && !self.play_action(FALL, false) {
            self.stand();
        }
    }

    pub(super) fn fall_dead(&mut self) {
        self.hurt.dead_since = self.clock();
        self.hurt.by_him = self.rival().is_none() && self.is_enemy() && self.sensed().is_some();
    }

    /// Whether it fell dead with Raziel for an enemy since the last time.
    pub fn killed_by_him(&mut self) -> bool {
        std::mem::take(&mut self.hurt.by_him)
    }

    /// A hunter or a villager.
    pub fn is_human(&self) -> bool {
        self.setup.model_flags & crate::engine::monster::HUMANS != 0
    }

    /// One tick of the hurt states.
    pub(super) fn tick_hurt(&mut self) {
        self.bleed_through();
        let shown = self.shown().map(|shown| shown.anim);
        let playing = self.fight.play.is_some_and(|play| !play.ended);
        match self.state() {
            REELING => {
                if self.hurt.push.2 >= self.hurt.push.1 {
                    self.switch(13);
                } else if !playing {
                    self.stand();
                }
            }
            STUNNED if self.is_faint() => self.lies_faint(playing),
            STUNNED if self.clock() <= self.hurt.stunned_until => {
                if !playing && !self.play_action(STUN, false) {
                    self.stand();
                }
            }
            STUNNED => {
                self.hurt.dazed = None;
                let recovering = shown.is_some() && shown == self.action(RECOVER);
                if recovering && !playing || !recovering && !self.play_action(RECOVER, false) {
                    self.switch(13);
                }
            }
            GRABBED | THROWN | IMPACT | BREAK_HOLD | LANDING => self.tick_grip(),
            // Its clip ends: dead with the weapon in it, or let go.
            SKEWERED if playing => self.hurt.free_at = self.clock() + LET_GO,
            SPEARED if !playing => self.switch(DEAD),
            SKEWERED if self.hurt.pierced => self.switch(DEAD),
            SKEWERED if self.clock() > self.hurt.free_at => self.switch(13),
            DEAD if self.hurt.rising && !playing => {
                self.hurt.rising = false;
                self.switch(2);
            }
            // Its clip on the marker ends: it is dead, and its soul comes out.
            IMPALED if !playing && !self.hurt.pinned => {
                self.hurt.pinned = true;
                self.fall_dead();
            }
            DYING if self.hurt.torn => self.switch(DEAD),
            // The world kills it: it writhes, falls over when its time has
            // passed, and lies dead when that clip ends.
            DYING if self.hurt.cause.is_some() => {
                let falling = shown.is_some() && shown == self.action(FALL);
                // It writhes to the end of the clip's round.
                let turns = !falling && (!playing || self.fight.play.as_mut().is_none_or(Play::laps));
                if falling && !playing || turns && self.clock() > self.hurt.falls_at && !self.play_action(FALL, false) {
                    self.switch(DEAD);
                }
            }
            // It shakes, and runs away.
            DYING if self.weak() && !playing => {
                self.setup.behaviour = TIMID;
                let shaken = shown.is_some() && shown == self.action(SHAKE);
                if shaken || !self.play_action(SHAKE, false) {
                    self.switch(FLEEING);
                }
            }
            DYING if !playing => {
                let fallen = shown.is_some() && shown == self.action(FALL);
                if fallen || !self.play_action(FALL, false) {
                    self.switch(DEAD);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_fight::tests::fighter;
    use crate::engine::perception::Prey;

    /// A monster with 0x2000 health that is stunned 500 ms, does not heal for
    /// 1000 ms and then gets back 50 per frame.
    pub(crate) fn wounded(model_flags: u32) -> MonsterBrain {
        let mut brain = fighter(6);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        let combat = moves.variants[0].combat.as_mut().expect("combat");
        (combat.health, combat.stun_ms, combat.weak_ms, combat.regain) = (0x2000, 500, 1000, 50);
        combat.hold_ms = 1000;
        moves.variants[0].enums[FALL] = 1;
        moves.body = vec![([0, 0, 300], 100)];
        (brain.setup.model_flags, brain.setup.boss) = (model_flags, false);
        brain
    }

    fn blow(y: i32, damage: i64) -> Blow {
        Blow { from: [0, y, 0], damage, push_distance: 200, push_frames: 10, fire: false }
    }

    fn run(brain: &mut MonsterBrain, position: &mut [i32; 3], ticks: usize) -> Vec<i32> {
        let prey = Prey { position: [0, -9000, 0], sight_point: [0, -9000, 300], silent: true, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() };
        let mut states = vec![brain.state()];
        for _ in 0..ticks {
            let act = brain.think(*position, &prey, None, &CollisionMesh::default());
            (position[0], position[1]) = (position[0] + act.step[0], position[1] + act.step[1]);
            if states.last() != Some(&brain.state()) {
                states.push(brain.state());
            }
        }
        states
    }

    #[test]
    fn a_blow_takes_health_and_pushes_the_monster_away_from_it() {
        for (from, facing) in [(-300, 0), (300, 0x800)] {
            let (mut brain, mut position) = (wounded(0x42), [0; 3]);
            brain.face(facing + 0x100);
            assert!(brain.take_blow(position, blow(from, 0x1000)));
            assert_eq!((brain.state(), brain.health()), (REELING, 0x1000));
            assert!(brain.sensed().is_some(), "it knows who it was");
            assert_eq!(run(&mut brain, &mut position, 20), [REELING, 13]);
            assert_eq!(brain.facing(), facing, "it turned to the attacker");
            // The hurt clip of the test model carries it 40 ahead.
            assert_eq!(position, [0, (200 - 40) * -from.signum(), 0]);
        }
    }

    #[test]
    fn a_blow_from_behind_throws_it_ahead() {
        let (mut brain, mut position) = (wounded(0x42), [0; 3]);
        brain.take_blow(position, blow(300, 0x1000));
        run(&mut brain, &mut position, 20);
        assert_eq!((brain.facing(), position), (0, [0, -240, 0]));
    }

    #[test]
    fn a_script_doubles_its_health_once_and_takes_it_back() {
        let mut brain = wounded(0x42);
        for (on, health) in [(true, 0x4000), (true, 0x4000), (false, 0x2000)] {
            brain.strengthen(on);
            assert_eq!(brain.health(), health);
        }
        brain.strengthen(true);
        brain.take_blow([0; 3], blow(-300, 0x3000));
        assert_eq!(brain.health(), 0x1000);
        brain.heal();
        assert!(brain.health() >= 0x1000);
    }

    #[test]
    fn a_vampire_without_health_is_stunned_and_recovers() {
        let (mut brain, mut position) = (wounded(0x42), [0; 3]);
        brain.take_blow(position, blow(-300, 0x3000));
        assert_eq!((brain.state(), brain.health()), (STUNNED, 0));
        assert_eq!(run(&mut brain, &mut position, 30), [STUNNED], "500 ms");
        assert_eq!(run(&mut brain, &mut position, 20), [STUNNED, 13]);
        assert_eq!(brain.health(), 0, "it does not heal for 1000 ms");
        run(&mut brain, &mut position, 12 + 10);
        assert!((1..0x200).contains(&brain.health()), "{}", brain.health());
        assert!(brain.take_blow(position, blow(-300, 0x1000)));
        assert_eq!(brain.state(), STUNNED);
    }

    #[test]
    fn a_human_without_health_falls_dead_and_disappears() {
        let (mut brain, mut position) = (wounded(0x8008), [0; 3]);
        brain.take_blow(position, blow(-300, 0x3000));
        assert_eq!(run(&mut brain, &mut position, 20), [DYING, DEAD]);
        assert!(brain.defeated() && !brain.gone());
        assert!(!brain.take_blow(position, blow(-300, 0x1000)), "the dead take no blows");
        run(&mut brain, &mut position, 250);
        assert!(brain.gone());
        assert_eq!(brain.health(), 0);
    }

    /// [`wounded`] that never heals.
    fn unhealing() -> MonsterBrain {
        let mut brain = wounded(0x42);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].combat.as_mut().expect("combat").regain = 0;
        brain
    }

    #[test]
    fn a_stunned_vampire_in_his_grip_breaks_free_after_its_time() {
        let (mut brain, mut position) = (unhealing(), [0; 3]);
        assert!(!brain.grabbable(), "not before it is stunned");
        brain.take_blow(position, blow(-300, 0x3000));
        run(&mut brain, &mut position, 1);
        assert!(brain.grabbable());
        brain.grab(0x800);
        let held = position;
        assert_eq!(run(&mut brain, &mut position, 50), [GRABBED], "1000 ms");
        assert_eq!(position, held, "its clip does not move it");
        let states = run(&mut brain, &mut position, 20);
        assert!(states.starts_with(&[GRABBED, BREAK_HOLD, FALLING]), "{states:?}");
        assert!(brain.falls());
        brain.land(0);
        assert!(run(&mut brain, &mut position, 20).starts_with(&[LANDING, STUNNED]), "still without health");
    }

    #[test]
    fn thrown_against_a_wall_it_is_hurt_and_lands() {
        let (mut brain, mut position) = (unhealing(), [0; 3]);
        brain.take_blow(position, blow(-300, 0x1000));
        run(&mut brain, &mut position, 1);
        brain.grab(0);
        run(&mut brain, &mut position, 2);
        brain.throw();
        run(&mut brain, &mut position, 2);
        assert!(brain.flying() && brain.bleeding().is_empty());
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).bleeds = [13, 13];
        assert!(brain.hit_wall() && !brain.hit_wall(), "once");
        assert_eq!(brain.bleeding(), [Bleeding::Gush(13, Blood::Red)], "it has no health left");
        run(&mut brain, &mut position, 1);
        assert_eq!((brain.state(), brain.health()), (IMPACT, 0), "the wall takes 0x3000");
        let states = run(&mut brain, &mut position, 20);
        assert!(states == [IMPACT, FALLING] && brain.flying(), "it falls after the blow: {states:?}");
        brain.land(-120);
        let states = run(&mut brain, &mut position, 20);
        assert!(states.starts_with(&[LANDING, STUNNED]), "stunned again: {states:?}");
        brain.setup.variant_index = 2;
        brain.setup.model_flags = VAMPIRE;
        assert!(brain.bleeding().contains(&Bleeding::Sparks));
        brain.setup.model_flags = 0x802;
        assert!(brain.bleeding().is_empty(), "only the common kinds do");
    }

    /// [`unhealing`] that the water kills (its byte 3) and the sun hurts.
    fn drownable(model_flags: u32) -> MonsterBrain {
        let mut brain = unhealing();
        brain.setup.model_flags = model_flags;
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].vulns = crate::monster_moves::Vulns { sun: 1, fire: 2, water: 3, ..Default::default() };
        brain
    }

    #[test]
    fn the_water_kills_a_vampire_that_writhes_falls_and_gives_its_soul() {
        let (mut brain, mut position) = (drownable(0x42), [0; 3]);
        run(&mut brain, &mut position, 1);
        assert!(brain.exposed(Exposure::Water));
        assert_eq!((brain.state(), brain.health()), (DYING, 0));
        assert!(!brain.exposed(Exposure::Water), "once");
        assert_eq!(run(&mut brain, &mut position, 180), [DYING], "3000 ms of agony");
        assert_eq!(brain.bleeding(), [Bleeding::Steam]);
        assert_eq!(brain.soul(), None);
        assert_eq!(run(&mut brain, &mut position, 30), [DYING, DEAD], "then it falls over");
        assert_eq!(brain.soul(), Some(crate::engine::soul::HUMAN_JUICE));
    }

    #[test]
    fn a_burning_human_falls_over_at_once_and_a_harmless_world_does_nothing() {
        let (mut brain, mut position) = (drownable(0x8008), [0; 3]);
        run(&mut brain, &mut position, 1);
        assert!(brain.exposed(Exposure::Fire));
        assert_eq!(run(&mut brain, &mut position, 30), [DYING, DEAD], "no agony for a human");
        let (mut brain, mut position) = (drownable(0x42), [0; 3]);
        run(&mut brain, &mut position, 1);
        assert!(!brain.exposed(Exposure::Sun));
        assert_eq!(brain.state(), HARMED, "a 1 only hurts");
        let mut brain = unhealing();
        assert!(!brain.exposed(Exposure::Water), "a 0 is safe");
    }

    #[test]
    fn a_script_kills_it_by_sound_or_by_fire() {
        for (of, burns) in [(3, false), (0, true)] {
            let (mut brain, mut position) = (drownable(0x42), [0; 3]);
            run(&mut brain, &mut position, 1);
            brain.perish(of);
            assert_eq!((run(&mut brain, &mut position, 600), brain.health()), (vec![DYING, DEAD], 0));
            assert_eq!(brain.hurt.cause.is_some(), burns);
            brain.perish(of);
            assert_eq!(brain.state(), DEAD, "only once");
        }
    }

    #[test]
    fn in_flight_the_water_drowns_it_and_it_gets_up_when_the_water_goes() {
        let (mut brain, mut position) = (drownable(0x42), [0; 3]);
        brain.take_blow(position, blow(-300, 0x3000));
        run(&mut brain, &mut position, 1);
        brain.grab(0);
        run(&mut brain, &mut position, 2);
        brain.throw();
        assert!(!brain.exposed(Exposure::Water), "it has not left his hand");
        run(&mut brain, &mut position, 1);
        assert!(brain.exposed(Exposure::Water) && brain.sinks_drowned() && brain.drone().is_none());
        run(&mut brain, &mut position, 1);
        assert_eq!(brain.drone().map(|drone| drone.sound), Some(0x23));
        run(&mut brain, &mut position, 300);
        assert!(brain.state() == DEAD && brain.sinks_drowned() && brain.drone().is_none());
        assert!(brain.soul().is_some() && brain.charred());
        assert!(!brain.dries(0, Some(100)) && brain.dries(0, Some(-1)));
        brain.pull_out();
        assert!(!brain.sinks_drowned() && !brain.charred() && brain.health() > 0);
    }

    #[test]
    fn a_body_caught_by_the_sun_in_flight_burns_on_and_dies_where_it_lands() {
        let (mut brain, mut position) = (drownable(0x42), [0; 3]);
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].vulns.sun = 2;
        brain.take_blow(position, blow(-300, 0x3000));
        run(&mut brain, &mut position, 1);
        brain.throw();
        assert!(!brain.exposed(Exposure::Sun), "it has not left his hand");
        run(&mut brain, &mut position, 1);
        assert!(brain.exposed(Exposure::Sun) && !brain.exposed(Exposure::Sun));
        let fire = Bleeding::Fire(Default::default());
        assert!(brain.flying() && brain.bleeding().contains(&fire), "it flies on in flames");
        brain.land(-20);
        let states = run(&mut brain, &mut position, 100);
        assert!(states.starts_with(&[LANDING, DYING]), "{states:?}");
        assert!(!brain.charred(), "{states:?}");
        run(&mut brain, &mut position, 200);
        assert!(brain.charred() && brain.bleeding().ends_with(&[fire]));
        run(&mut brain, &mut position, 600);
        assert!(brain.charred() && brain.bleeding().is_empty(), "the fire is out");
    }

    #[test]
    fn shade_keeps_the_sun_of_a_unit_away() {
        assert_eq!(Exposure::of_ground(0x40, None).count(), 0, "at night");
        let does = |flags, sunny| Exposure::of_ground(flags, Some(sunny)).collect::<Vec<_>>();
        assert!(does(0, false).is_empty() && does(8, true).is_empty() && does(0x48, false).is_empty());
        assert!([does(0, true), does(0x40, false), does(0x10, false)].iter().all(|what| *what == [Exposure::Sun]));
        assert_eq!(does(0xA8, true), [Exposure::Water, Exposure::Fire]);
    }

    #[test]
    fn run_through_it_dies_and_gets_up_when_the_weapon_is_pulled_out() {
        let (mut brain, mut position) = (drownable(0x42), [0; 3]);
        brain.take_blow(position, blow(-300, 0x3000));
        run(&mut brain, &mut position, 1);
        assert!(brain.open_to_a_stab());
        brain.skewer(0x400);
        let at = position;
        assert!(brain.defeated() && !brain.open_to_a_stab());
        assert_eq!(brain.fate(), (false, false), "from its next frame on");
        run(&mut brain, &mut position, 1);
        assert_eq!(brain.fate(), (false, true), "dying");
        assert!(brain.pierce());
        assert_eq!(run(&mut brain, &mut position, 40).last(), Some(&DEAD));
        assert_eq!(brain.fate(), (true, false), "dead");
        assert_eq!((position, brain.soul()), (at, Some(crate::engine::soul::HUMAN_JUICE)));
        run(&mut brain, &mut position, 300);
        assert!(!brain.gone() && brain.dissolving().is_none(), "the body waits for its soul");
        let mut eaten = brain.clone();
        brain.pull_out();
        assert_eq!(brain.soul(), None, "it is not dead any more");
        let states = run(&mut brain, &mut position, 40);
        assert!(states.contains(&2), "up again: {states:?}");
        assert!(brain.health() > 0);
        eaten.soulless();
        run(&mut eaten, &mut position, 250);
        assert!(eaten.gone());
        eaten.pull_out();
        assert_eq!(eaten.state(), DEAD, "without a soul it stays dead");
    }

    #[test]
    fn a_corpse_stays_and_has_a_soul_unless_one_is_placed_for_it() {
        for placed_soul in [false, true] {
            let (mut brain, mut position) = (drownable(0x42), [0; 3]);
            (brain.setup.behaviour, brain.setup.initial_behaviour, brain.setup.placed_soul) = (13, 13, placed_soul);
            brain.create(crate::engine::monster::Footing::Ground);
            assert_eq!((brain.state(), brain.soul().is_none()), (DEAD, placed_soul));
            run(&mut brain, &mut position, 400);
            assert!(!brain.gone());
            brain.pull_out();
            assert!(run(&mut brain, &mut position, 40).contains(&2), "it wakes");
        }
    }

    #[test]
    fn a_weapon_that_goes_in_draws_a_burst_and_then_blood_runs() {
        let id = LiveId { index: 3, generation: 1 };
        let mut flows = |frames, starts: fn(&mut MonsterBrain)| {
            let (mut brain, mut position) = (drownable(0x42), [0; 3]);
            let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
            moves.pierced = (2, frames);
            run(&mut brain, &mut position, 1);
            starts(&mut brain);
            let mut flows = Vec::new();
            for _ in 0..60 {
                run(&mut brain, &mut position, 1);
                flows.extend(brain.take_flow(id).map(|wound| (wound.bone, wound.flow)));
            }
            flows
        };
        assert_eq!(flows([1, 3], MonsterBrain::spear), [(2, Flow::Burst), (2, Flow::Runs)]);
        assert_eq!(flows([1, 3], |brain| brain.skewer(0)), [(2, Flow::Burst), (2, Flow::Runs)]);
        assert_eq!(flows([90, 99], MonsterBrain::spear), [], "its clip has no such frames");
        assert_eq!(flows([1, 3], |brain| brain.impale(true)), [(2, Flow::Runs)], "a marker");
    }

    #[test]
    fn a_weapon_that_never_goes_in_lets_it_go() {
        let (mut brain, mut position) = (drownable(0x42), [0; 3]);
        run(&mut brain, &mut position, 1);
        brain.skewer(0);
        assert_eq!(run(&mut brain, &mut position, 100).first(), Some(&SKEWERED));
        assert!(brain.state() != SKEWERED && brain.state() != DEAD);
        brain.setup.model_flags = 0x8008;
        assert!(!brain.open_to_a_stab(), "not a human");
    }

    #[test]
    fn on_a_spike_it_dies_when_its_clip_ends_and_its_body_goes() {
        let (mut brain, mut position) = (unhealing(), [0; 3]);
        brain.take_blow(position, blow(-300, 0x3000));
        run(&mut brain, &mut position, 1);
        brain.grab(0);
        run(&mut brain, &mut position, 2);
        brain.throw();
        run(&mut brain, &mut position, 2);
        brain.impale(true);
        run(&mut brain, &mut position, 1);
        assert_eq!((brain.state(), brain.health()), (IMPALED, 0));
        assert!(brain.defeated() && !brain.take_blow(position, blow(-300, 0x1000)));
        run(&mut brain, &mut position, 30);
        assert_eq!(brain.soul(), Some(crate::engine::soul::HUMAN_JUICE), "its clip has ended");
        assert_eq!(brain.state(), IMPALED, "it stays on the marker");
        run(&mut brain, &mut position, 250);
        assert!(!brain.gone() && brain.dissolving().is_none(), "its soul is still out");
        brain.soulless();
        run(&mut brain, &mut position, 124);
        assert!(brain.dissolving().is_some_and(|body| (0x780..0x880).contains(&body.time)), "half of it is gone");
        assert_eq!(brain.faint(), 0);
        let vampire = std::mem::replace(&mut brain.setup.model_flags, 0x2008);
        assert!(brain.dissolving().is_none() && (0x780..0x880).contains(&brain.faint()), "a human turns transparent");
        brain.setup.model_flags = vampire;
        run(&mut brain, &mut position, 125);
        assert!(brain.gone());
    }
}

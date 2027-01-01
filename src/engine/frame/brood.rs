//! What Zephon and his legs do to one another and to the level
//! (`docs/notes/zephon.md`): the messages between them, the egg that he lays and
//! the sting that comes out of the floor.

use super::{DeferredSpawn, FrameState, PlayerClip};
use crate::engine::cast::{CastOrder, Part};
use crate::engine::live::LiveId;
use crate::engine::realm::Plane;
use crate::engine::scenes::SceneClip;
use crate::engine::shatter::Wreck;
use crate::engine::soundscape::Cue;
use crate::engine::weapons::{Missile, Weapon};
use crate::engine::zephon::{EGG, FIRE, Kin, STING, Say, Sting, far, milliseconds, said, span};
use crate::level::Who;

/// The clips of an egg: it hangs, lies, hatches, breaks open and burns up.
const HANGS: usize = 0;
const LIES: usize = 1;
const HATCHES: usize = 2;
const OPENS: usize = 3;
const BURNS_UP: usize = 4;
/// How long the last two take, and how long the rest of it stays, in ms.
const OPENS_MS: i64 = 198;
const BURNS_UP_MS: i64 = 330;
const REST_MS: i64 = 3960;
/// When its shell flies apart in those two: frame 3, of a frame and a half each.
const SHELL_MS: i64 = 150;
/// How it falls: ahead of him, up, and what it gains each frame.
const FALLS: [i64; 3] = [0x3C, 0x28, -16];
/// The sphere of its body: it stays as it touches the floor with it.
const SHELL: ([i32; 3], i32) = ([0, 0, 130], 86);
/// The clip of the egg's file that Raziel plays while it holds him.
const HELD_CLIP: usize = 6;

/// The egg that is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Egg {
    id: Option<LiveId>,
    stage: Stage,
    /// Since when it is like this, and the clip that it shows.
    since: u64,
    clip: usize,
    hangs: bool,
    /// Raziel had it in his hand.
    taken: bool,
    /// Its shell is still whole.
    shell: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Whole,
    Opens,
    Rest,
}

/// How far the floor is with its sting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Floor {
    Waits(u64),
    Aims(u64, [i32; 3]),
    Out { since: u64, id: Option<LiveId>, at: [i32; 3], yaw: i64, hit: bool },
}

/// What only the unit of his fight has.
#[derive(Debug, Clone, Default)]
pub struct Brood {
    /// What a fresh egg is, and the sting.
    egg: Option<Weapon>,
    sting: Option<Sting>,
    now: Option<Egg>,
    floor: Option<Floor>,
    /// Ticks of the material realm, and those of the spectral one.
    clock: u64,
    spectral_clock: u64,
    holds_him: bool,
}

impl FrameState {
    /// The things that he makes in his fight.
    pub fn furnish_brood(&mut self, egg: Option<Weapon>, sting: Option<Sting>) {
        // It does not burn yet, though its record has the light.
        let egg = egg.map(|egg| Weapon { lit: false, glow: 0, ..egg });
        self.brood = Brood { egg, sting, ..Brood::default() };
    }

    /// Tell each of them about the others before they think.
    pub(super) fn gather_brood(&mut self) {
        if self.brood.egg.is_none() {
            return;
        }
        let legs: Vec<_> = self.monsters.iter().filter(|(_, brain)| brain.is_leg()).map(|(id, brain)| (*id, brain.leg_reach(), brain.leg_skips())).collect();
        let alive = legs.iter().any(|(id, ..)| self.monsters.get(id).is_some_and(|leg| leg.state() != crate::engine::monster_hurt::DEAD));
        let (skips, egg) = (legs.iter().map(|(.., skips)| skips).sum(), self.brood.now.is_some());
        for (id, brain) in &mut self.monsters {
            let own = brain.leg_reach();
            let nearer = legs.iter().any(|(other, reach, _)| other != id && reach.zip(own).is_some_and(|(reach, own)| reach < own));
            brain.knows(Kin { legs: alive, egg, skips, nearer });
        }
    }

    /// Deliver what they said, and one tick of the egg and of the sting.
    pub(super) fn tick_brood(&mut self) {
        if self.brood.egg.is_none() {
            return;
        }
        let said: Vec<_> = self.monsters.iter_mut().flat_map(|(id, brain)| brain.takes_says().into_iter().map(|say| (*id, say)).collect::<Vec<_>>()).collect();
        for (id, say) in said {
            self.deliver(id, say);
        }
        // A script that freezes the monsters does not hold what they laid.
        let away = self.guest.is_some() && self.frozen;
        if away {
            return;
        }
        if self.realm.player_plane() == Plane::Material {
            self.brood.clock += 1;
            self.tick_egg();
        }
        // Only the floor of the spectral realm stings.
        if self.realm.settled() != Some(Plane::Spectral) {
            if let Some(Floor::Out { id: Some(id), .. }) = self.brood.floor.take() {
                self.despawn_queue.push(id);
            }
        } else if !self.frozen {
            self.brood.spectral_clock += 1;
            self.tick_sting();
        }
    }

    /// It points the way that it falls. Returns how high it is over the floor as
    /// it touches it. Other things lie on it.
    pub(super) fn turns_as_it_falls(&mut self, id: LiveId) -> i32 {
        let looks = self.missiles.get(&id).filter(|missile| missile.turns).map(Missile::looks);
        let Some(([x, y, z], Ok(object))) = looks.map(|looks| (looks, self.live.get_mut(id))) else { return 0 };
        object.rotation = [x + 0x400, y, z];
        let (centre, radius) = SHELL;
        (radius - crate::engine::weapons::turned_point([0; 3], object.rotation, centre)[2]).max(0)
    }

    fn deliver(&mut self, id: LiveId, say: Say) {
        let Ok(at) = self.live.get(id).map(|object| object.position) else { return };
        match say {
            Say::Body(what) | Say::Legs(what) => {
                let legs = matches!(say, Say::Legs(_));
                self.monsters.values_mut().filter(|brain| if legs { brain.is_leg() } else { brain.is_zephon() }).for_each(|brain| brain.told(what, at));
            }
            Say::Forget => self.monsters.values_mut().for_each(crate::engine::monster::MonsterBrain::forgets),
            Say::Cries => self.cue([Cue::cries(at)]),
            Say::Slams => self.cue([Cue::slams(at)]),
            Say::Egg if self.brood.now.is_none() => {
                let weapon = self.brood.egg.clone();
                self.spawn_queue.push(DeferredSpawn { weapon, ..DeferredSpawn::plain(EGG, at, [0; 3]) });
                self.brood.now = Some(Egg { id: None, stage: Stage::Whole, since: self.brood.clock, clip: HANGS, hangs: true, taken: false, shell: true });
            }
            Say::Egg => {}
            Say::EggFalls(place) => {
                let facing = self.monsters.get(&id).map_or(0, |brain| brain.facing());
                let Some(egg) = self.brood.now.as_mut().filter(|egg| egg.hangs) else { return };
                egg.hangs = false;
                if let Some(egg) = egg.id {
                    if let Ok(object) = self.live.get_mut(egg) {
                        object.position = place;
                    }
                    self.missiles.insert(egg, Missile::tossed(facing, FALLS));
                }
                self.show_egg(LIES, true);
            }
        }
    }

    fn show_egg(&mut self, clip: usize, looping: bool) {
        let Some(egg) = &mut self.brood.now else { return };
        egg.clip = clip;
        if let Some(id) = egg.id {
            self.cast.obey(id, CastOrder::Clip(SceneClip { clip, looping, ..SceneClip::default() }));
        }
    }

    /// The object of that name that no record placed.
    fn born(&self, name: &str) -> Option<LiveId> {
        self.live.iter().find(|(id, object)| object.name == name && self.cast.part(*id).is_none()).map(|(id, _)| id)
    }

    fn tick_egg(&mut self) {
        let (Some(egg), Some((life, ..))) = (self.brood.now, self.monsters.values().find_map(|brain| brain.nest())) else { return };
        let Some(id) = egg.id else {
            // It comes in at the end of the tick that asked for it.
            if let Some(id) = self.born(EGG) {
                self.cast.join(None, id, Part::default());
                self.newcomers += 1;
                self.brood.now = Some(Egg { id: Some(id), ..egg });
                self.show_egg(egg.clip, true);
            }
            return;
        };
        let Ok(at) = self.live.get(id).map(|object| object.position) else {
            self.brood.now = None;
            return;
        };
        let clock = self.brood.clock;
        let (age, held) = (clock - egg.since, self.player_held == Some(id));
        match egg.stage {
            Stage::Whole => {
                if held != egg.taken {
                    self.brood.now = Some(Egg { taken: held, since: if held { clock } else { egg.since }, ..egg });
                    if held {
                        self.show_egg(LIES, true);
                    }
                    return;
                }
                let (hatches, opens) = (span(life.rests), span(life.rests) + span(life.hatches));
                if age >= opens {
                    self.open_egg(id);
                } else if age >= hatches && egg.clip != HATCHES {
                    self.show_egg(HATCHES, true);
                }
                let at = if held { self.player_position().unwrap_or(at) } else { at };
                if !self.burns(id) && self.fire_near(at, life.lights) && let Some(weapon) = self.weapons.get_mut(&id) {
                    weapon.lit = true;
                }
            }
            Stage::Opens => {
                if egg.shell && age >= milliseconds(SHELL_MS) {
                    self.brood.now = Some(Egg { shell: false, ..egg });
                    self.shell_breaks(id);
                    return;
                }
                if age < milliseconds(if egg.clip == BURNS_UP { BURNS_UP_MS } else { OPENS_MS }) {
                    return;
                }
                let since = if held { clock } else { egg.since };
                self.brood.now = Some(Egg { stage: Stage::Rest, since, ..egg });
                if let Some(weapon) = self.weapons.get_mut(&id) {
                    weapon.lit = false;
                }
                if held {
                    self.hold_him(span(life.holds));
                    self.brood.holds_him = true;
                    (self.player_held, self.player_lift) = (None, None);
                }
            }
            Stage::Rest => {
                if age >= milliseconds(REST_MS) {
                    self.despawn_queue.push(id);
                    self.brood.now = None;
                }
            }
        }
    }

    /// Its pieces fly. What the clip leaves of it stays there.
    fn shell_breaks(&mut self, id: LiveId) {
        let splinters = self.weapons.get(&id).and_then(|weapon| weapon.splinters);
        if let (Some(splinters), Ok(object)) = (splinters, self.live.get(id)) {
            self.wrecks.push(Wreck { id, object: object.clone(), splinters, age: 0 });
        }
    }

    fn open_egg(&mut self, id: LiveId) {
        let clip = if self.burns(id) { BURNS_UP } else { OPENS };
        if let Some(egg) = &mut self.brood.now {
            (egg.stage, egg.since) = (Stage::Opens, self.brood.clock);
        }
        self.show_egg(clip, false);
    }

    /// A fire that lights an egg: a burning weapon, or the one of his lair.
    fn fire_near(&self, at: [i32; 3], reach: i64) -> bool {
        let near = |id: LiveId| self.live.get(id).is_ok_and(|object| far(object.position, at) < reach);
        let fires = self.fixtures.keys().filter(|id| self.live.get(**id).is_ok_and(|object| object.name.trim_end_matches('_') == FIRE));
        self.weapons.keys().filter(|id| self.burns(**id)).chain(fires).any(|&id| near(id))
    }

    /// Whether a thrown egg met him: it breaks open there, and if it burns, so
    /// does he.
    pub(super) fn egg_hits(&mut self, id: LiveId, monster: LiveId) -> bool {
        let is_egg = self.brood.now.is_some_and(|egg| egg.id == Some(id));
        let burns = self.burns(id);
        let Some(boss) = self.monsters.get_mut(&monster).filter(|brain| is_egg && brain.is_zephon()) else { return false };
        if burns && let Ok(object) = self.live.get(monster) {
            boss.told(said::BURNT, object.position);
        }
        self.missiles.remove(&id);
        self.open_egg(id);
        true
    }

    /// Nobody can take it: it hangs from him yet, or it is open.
    pub(super) fn egg_is_shut_off(&self, id: LiveId) -> bool {
        self.brood.now.is_some_and(|egg| egg.id == Some(id) && (egg.hangs || egg.stage != Stage::Whole))
    }

    /// The egg while it hangs from him.
    pub(super) fn egg_of_zephon(&self) -> Option<(LiveId, LiveId, usize, [i32; 3])> {
        let egg = self.brood.now.filter(|egg| egg.hangs)?.id?;
        let (boss, bone) = self.monsters.iter().find_map(|(id, brain)| Some((*id, brain.nest()?.2)))?;
        Some((egg, boss, bone, [0; 3]))
    }

    /// What came out of the egg holds Raziel, who plays a clip of its file.
    pub(super) fn egg_holds_him(&self) -> bool {
        self.brood.holds_him && self.player_held_for > 0
    }

    pub(super) fn egg_clip(&self) -> Option<PlayerClip> {
        self.egg_holds_him().then(|| PlayerClip { leave_frames: 3, ..PlayerClip::looped(HELD_CLIP, 0) })
    }

    /// Whether the face under his feet is one that stings.
    fn on_a_stinging_floor(&self) -> bool {
        let room = &self.world.room;
        let Some(at) = self.player_position().filter(|_| self.player_grounded && room.stings.contains(&true)) else { return false };
        let vertices = self.room_vertices();
        let solid: Vec<_> = room.faces_for(Who::Raziel).collect();
        let faces: Vec<_> = solid.iter().map(|(face, _)| *face).collect();
        let (vertices, solid) = room.moved(&vertices, solid);
        let under = crate::engine::collision::CollisionMesh::floor_under(&vertices, &solid, at);
        under.and_then(|(number, _)| room.stings.get(*faces.get(number)?)).is_some_and(|stings| *stings)
    }

    /// While he stands without a victim in reach, the floor stings the one who
    /// stays on it.
    fn tick_sting(&mut self) {
        let clock = self.brood.spectral_clock;
        let boss = self.monsters.iter().find_map(|(id, brain)| Some((brain.nest()?.1, brain.stings() && self.cast.free(*id), self.live.get(*id).ok()?.position)));
        let (Some(([every, after], stands, nest)), Some(player)) = (boss, self.player_position()) else { return };
        let Some(sting) = self.brood.sting.clone() else { return };
        let next = match self.brood.floor.unwrap_or(Floor::Waits(clock + span(every))) {
            Floor::Out { id: None, since, at, yaw, hit } => {
                let id = self.born(STING);
                if let Some(id) = id {
                    self.cast.join(None, id, Part::default());
                    self.newcomers += 1;
                    self.cast.obey(id, CastOrder::Clip(SceneClip::default()));
                }
                Floor::Out { id, since, at, yaw, hit }
            }
            Floor::Out { id: Some(id), since, at, yaw, hit } => {
                let time = ((clock - since) * 50) as i64;
                let hits = !hit && self.prey().is_some_and(|prey| sting.hits(at, yaw, time, &prey));
                if hits {
                    self.strike_player(sting.damage, at);
                }
                if time > sting.lasts() {
                    self.despawn_queue.push(id);
                    Floor::Waits(clock + span(every))
                } else {
                    Floor::Out { id: Some(id), since, at, yaw, hit: hit || hits }
                }
            }
            other if !stands => other,
            Floor::Waits(_) if !self.on_a_stinging_floor() => Floor::Waits(clock + span(every)),
            Floor::Waits(until) if clock < until => Floor::Waits(until),
            Floor::Waits(_) => Floor::Aims(clock + span(after), player),
            Floor::Aims(until, at) if clock < until => Floor::Aims(until, at),
            Floor::Aims(_, at) => {
                let yaw = crate::engine::perception::facing_toward(at, nest);
                self.spawn_queue.push(DeferredSpawn::plain(STING, at, [0, 0, yaw as i16]));
                Floor::Out { since: clock, id: None, at, yaw, hit: false }
            }
        };
        self.brood.floor = Some(next);
    }

    /// How many objects came in after the unit began: they need their clips.
    pub fn newcomers(&self) -> u64 {
        self.newcomers
    }
}

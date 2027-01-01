//! Flames, smoke and sparks: the particles that objects throw
//! (`docs/notes/particles.md`).
//!
//! Only the picture has them. The simulation never sees them, so their chance
//! does not touch its determinism.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::engine::dissolve::{Sieve, spark};
use crate::engine::blood::{self, Bleeding, Blood, Flow, Wound, GUSH_DROPS};
use crate::engine::fading;
use crate::engine::frame::FrameState;
use crate::engine::frame::wet::Wave;
use crate::engine::swim::Breath;
use crate::engine::flame_thrower;
use crate::engine::swirl::{self, Swirl};
use crate::engine::glows::{self, Beam, Glow, Shape, FIRELIGHT};
use crate::engine::glyphs::Touched;
use crate::engine::live::LiveId;
use crate::engine::marks::Skin;
use crate::engine::next_rooms::ScreenPart;
use crate::engine::realm;
use crate::engine::reaver;
use crate::engine::reaver_bolt::{self, Shots};
use crate::engine::ripples::{self, Ripples};
use crate::engine::spells::{self, Bolt, Flash, Place, Ring};
use crate::engine::rumble::Shock;
use crate::engine::trails::{self, Cone, Sweep, Trail};
use crate::engine::whirl::{drain, Whirl};
use crate::engine::scene::{ActorPose, SceneAssets, Sprite};
use crate::object;

/// The object that holds the table of emitters and the shared sprites.
const COMMON: &str = "particle";
/// The object header: its models, its data and its list of effects.
const MODELS: usize = 0x0C;
pub const DATA: usize = 0x1C;
const EFFECTS: usize = 0x36;
/// One entry of the emitter table.
const RECORD: usize = 0x30;
/// Effect types: a torch and an emitter of the table.
const TORCH: u8 = 1;
const TABLE: u8 = 5;
/// 1.0 of a scale or a blend.
pub const ONE: i32 = 0x1000;
/// The type of a clip's event that starts an effect.
const CLIP_EFFECT: u8 = 1;
/// The original has this many particles. The oldest one makes room.
const POOL: usize = 0x1000;
/// A unit that was out of sight this many frames starts afresh, with as many
/// frames already done.
const STALE: u64 = 32;
/// A torch that moves this far in a frame loses some of its flame.
const SWUNG: i32 = 0x29;

/// How thick the light along each pair of bones of a burning body is.
const BURNING_HALVES: [i32; 5] = [0xA0, 0xA0, 0x80, 0x80, 0xC0];

/// Where a particle comes from and whether it goes along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Around a bone; the particle is then free.
    Free,
    /// Around a bone, whose moves it repeats.
    Bone,
    /// The same, for a torch: it lags and a swing makes it smaller.
    Torch,
    /// Anywhere between the bone and this other one.
    Towards(usize),
    /// The same, and it goes to the bone as a line.
    Streak(usize),
}

/// A square of a texture page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Look {
    page: u16,
    uv: [u8; 4],
    /// It adds a quarter of its light.
    faint: bool,
}

/// One emitter: what it throws and how often.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emitter {
    look: Look,
    source: Source,
    bone: usize,
    size: i32,
    spread: i32,
    offset: [i32; 3],
    speed: [i32; 3],
    /// The speed is not shared out by chance.
    exact: bool,
    gain: [i32; 3],
    colours: [[u8; 3]; 2],
    /// Red and blue change places in the spectral realm.
    swaps: bool,
    /// They do with the Soul Reaver of fire.
    fiery: bool,
    life: i32,
    /// How many frames it works, if it ever ends.
    lasts: Option<i32>,
    /// Particles a frame; below 0, one every so many frames on average.
    count: i32,
    wave: u8,
    scale: i32,
    shrink: i32,
}

pub fn half(data: &[u8], at: usize) -> Option<i32> {
    Some(i32::from(i16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?)))
}

pub fn word(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// Sprite `index` of a model: the pictures that follow the one of its second
/// face, in the same 16-byte records.
fn look(data: &[u8], model: usize, index: usize) -> Option<Look> {
    picture(data, model, 1, index + 1)
}

/// The picture `index` records after that of a face of a model.
fn picture(data: &[u8], model: usize, face: usize, index: usize) -> Option<Look> {
    let model = word(data, word(data, MODELS)? + 4 * model)?;
    if word(data, model + 0x10)? < 2 {
        return None;
    }
    let at = word(data, word(data, model + 0x14)? + 12 * face + 8)? + index * 16;
    let record = data.get(at..at + 16)?;
    let (u, v) = ([record[0], record[4], record[8]], [record[1], record[5], record[9]]);
    let [low, high] = [|side: [u8; 3]| side[0].min(side[1]).min(side[2]), |side: [u8; 3]| side[0].max(side[1]).max(side[2])];
    Some(Look {
        page: u16::from_le_bytes([record[2], record[3]]) & object::TEXTURE_PAGE_MASK,
        uv: [low(u), low(v), high(u), high(v)],
        faint: record[6] & 0x40 != 0,
    })
}

/// Entry `index` of the table. An object names another bone or time than the
/// entry with a value that is not 0.
/// With `asked`, also one that does not work from the start.
fn entry(data: &[u8], common: &[u8], [_, index, bone, lasts]: [u8; 4], asked: bool) -> Option<Emitter> {
    let at = word(common, word(common, DATA)?)? + usize::from(index) * RECORD;
    let record = common.get(at..at + RECORD)?;
    let signed = |at: usize| i32::from(record[at] as i8);
    let half = |at: usize| half(record, at).unwrap_or_default();
    // One that waits to be asked or has no sprite.
    if record[0x02] == 0 && !asked || record[0x1B] == 0xFF {
        return None;
    }
    let source = match record[0x03] {
        0 => Source::Free,
        1 => Source::Bone,
        2 => Source::Towards(usize::from(record[0x07])),
        3 => Source::Streak(usize::from(record[0x07])),
        _ => return None,
    };
    let streak = matches!(source, Source::Streak(_));
    let sprite = look(if record[0x13] == 0 { common } else { data }, usize::from(record[0x17]), usize::from(record[0x1B]));
    let lasts = if lasts == 0 { half(0x1C) } else { i32::from(lasts) };
    Some(Emitter {
        // A streak is a line, so its sprite does not show.
        look: if streak { sprite.unwrap_or_default() } else { sprite? },
        source,
        bone: usize::from(if bone == 0 { record[0x06] } else { bone }),
        size: half(0x00),
        spread: half(0x04),
        offset: [0x28, 0x2A, 0x2C].map(half),
        speed: [0x08, 0x0A, 0x0C].map(half),
        exact: record[0x0F] != 0,
        gain: [0x10, 0x11, 0x12].map(signed),
        colours: [0x14, 0x18].map(|at| [record[at], record[at + 1], record[at + 2]]),
        swaps: record[0x0E] == 1,
        fiery: record[0x0E] == 2,
        life: i32::from(record[0x1E]).max(1),
        lasts: (lasts > 0).then_some(lasts),
        count: signed(0x24),
        wave: record[0x25],
        scale: half(0x2E),
        shrink: if streak { 0 } else { half(0x26) },
    })
}

/// The flame of a torch, its core and its sparks.
fn torch(data: &[u8], common: &[u8], bone: u8) -> Option<[Emitter; 3]> {
    let flame = |index, spread, count, speed| {
        Some(Emitter {
            look: look(data, 1, index)?,
            source: Source::Torch,
            bone: usize::from(bone),
            size: 0x30,
            spread,
            offset: [0; 3],
            speed,
            exact: false,
            gain: [0, 0, 1],
            colours: [[0xF0, 0x40, 0], [0; 3]],
            swaps: true,
            fiery: false,
            life: 0x10,
            lasts: None,
            count,
            wave: 0,
            scale: ONE,
            shrink: 100,
        })
    };
    let core = flame(1, 8, -1, [0x18, 0x10, 0x10])?;
    let sparks = Emitter {
        look: look(common, 0, 1)?,
        source: Source::Free,
        size: 10,
        spread: 0x14,
        speed: [0x80; 3],
        colours: [[0xE4, 0x93, 0], [0; 3]],
        life: 0xF,
        count: 1,
        shrink: 0,
        ..core.clone()
    };
    Some([flame(0, 0x10, -5, [0x30, 0x20, 0x38])?, core, sparks])
}

/// What a burning body throws from one bone in a frame: two bursts of two
/// flames, the one that starts now and the one of the last frame.
fn burst(look: Look, bone: usize) -> Emitter {
    Emitter {
        look,
        source: Source::Free,
        bone,
        size: 0x30,
        spread: 0x32,
        offset: [0; 3],
        speed: [0x80, 0x80, 0xA0],
        exact: false,
        gain: [0, 0, 1],
        colours: [FIRELIGHT, [0; 3]],
        swaps: false,
        fiery: false,
        life: 4,
        lasts: None,
        count: 4,
        wave: 0,
        scale: ONE,
        shrink: 0,
    }
}

/// The blood that runs out of a body with something through it.
fn running_blood(look: Look, bone: usize) -> Emitter {
    Emitter {
        size: 0xE,
        spread: 0x14,
        speed: [0x100; 3],
        gain: [0, 0, -2],
        colours: [blood::THROUGH, [0; 3]],
        life: 10,
        lasts: Some(blood::RUNS),
        count: 10,
        ..burst(look, bone)
    }
}

/// What one effect does.
#[derive(Debug, Clone, PartialEq)]
enum Work {
    Throws(Emitter),
    Glows(Glow),
    Rings(Ring),
    Bolts(Bolt),
    Flashes(Flash),
    Trails(Trail),
    Cones(Cone),
}

impl Work {
    /// The same when the Soul Reaver is that of fire.
    fn in_fire(self) -> Self {
        match self {
            Work::Throws(mut emitter) if emitter.fiery => {
                emitter.colours.iter_mut().for_each(|colour| colour.swap(0, 2));
                Work::Throws(emitter)
            }
            Work::Bolts(bolt) => Work::Bolts(bolt.in_fire()),
            work => work,
        }
    }

    /// Whether it still works after this many frames.
    fn works(&self, age: i32) -> bool {
        let lasts = match self {
            Work::Throws(emitter) => return emitter.lasts.is_none_or(|lasts| age < lasts),
            Work::Glows(glow) => glow.lasts,
            Work::Rings(ring) => ring.lasts,
            Work::Bolts(bolt) => bolt.lasts,
            Work::Flashes(flash) => Some(flash.lasts()),
            // It only looks at the bones in its first frame.
            Work::Trails(trail) => trail.lasts(),
            Work::Cones(_) => None,
        };
        // The picture still has light at the end of its last frame.
        lasts.is_none_or(|lasts| age <= lasts)
    }
}

/// What an object does from the start, out of its list of effects. It carries
/// nothing yet.
fn works(data: &[u8], common: &[u8]) -> Vec<Work> {
    let count = half(data, EFFECTS).unwrap_or_default().max(0) as usize;
    (0..count).filter_map(|index| listed(data, index)).filter(|effect| !spells::on_carried(common, *effect)).flat_map(|effect| works_of(data, common, effect, false)).collect()
}

/// Effect `index` of an object's list.
pub fn listed(data: &[u8], index: usize) -> Option<[u8; 4]> {
    let at = word(data, EFFECTS + 2).filter(|_| (index as i32) < half(data, EFFECTS).unwrap_or_default())? + 4 * index;
    data.get(at..at + 4)?.try_into().ok()
}

/// The type of the effect that breaks an object in pieces.
const BREAKS: u8 = 17;

/// Which effects of an object's own list break it in pieces.
pub fn breaking(data: &[u8]) -> Vec<u8> {
    (0..=u8::MAX).map_while(|number| listed(data, number.into()).map(|effect| (number, effect[0]))).filter(|(_, kind)| *kind == BREAKS).map(|(number, _)| number).collect()
}

/// What one effect does: its type and three arguments.
fn works_of(data: &[u8], common: &[u8], effect: [u8; 4], asked: bool) -> Vec<Work> {
    match effect {
        [TORCH, bone, ..] => torch(data, common, bone).into_iter().flatten().map(Work::Throws).collect(),
        [TABLE, ..] => entry(data, common, effect, asked).into_iter().map(Work::Throws).collect(),
        _ => {
            let glow = glows::glow(common, effect, asked).map(Work::Glows);
            let ring = || spells::ring(common, effect, asked).map(Work::Rings);
            let bolt = || spells::bolt(common, effect).map(Work::Bolts);
            let flash = || spells::flash(common, effect, asked).map(Work::Flashes);
            let trail = || trails::trail(common, effect, asked).map(Work::Trails);
            let cone = || trails::cone(common, effect).map(Work::Cones);
            glow.or_else(ring).or_else(bolt).or_else(flash).or_else(trail).or_else(cone).into_iter().collect()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Particle {
    at: [i32; 3],
    was: [i32; 3],
    speed: [i32; 3],
    gain: [i32; 3],
    /// The bone whose moves it repeats, and whether it burns on a torch.
    rides: Option<(LiveId, usize, bool)>,
    look: Look,
    /// From one end of a streak to the other.
    streak: Option<[i32; 3]>,
    size: i32,
    scale: i32,
    shrink: i32,
    colours: [[u8; 3]; 2],
    fade: i32,
    fades: i32,
    life: i32,
    /// How many frames ago it was made, and what part of a frame it waits for
    /// those of its emitter that go before it.
    age: i32,
    late: i32,
}

impl Particle {
    /// One frame; `false` once it is gone. `moved` is how far its bone went.
    fn step(&mut self, moved: Option<[i32; 3]>) -> bool {
        self.was = self.at;
        self.age = self.age.saturating_add(1);
        if let (Some((_, _, torch)), Some(mut moved)) = (self.rides, moved) {
            if torch {
                moved = moved.map(|way| way * 0x6E / 0x80);
                let far: i32 = moved.iter().map(|way| way.abs()).sum();
                self.gain[2] = i32::from(far < SWUNG);
                if far >= SWUNG {
                    self.scale = (self.scale - far * 3 / 2).max(0);
                }
            }
            self.at = [0, 1, 2].map(|axis| self.at[axis] + moved[axis]);
        }
        self.life -= 1;
        self.fade = (self.fade + self.fades).clamp(0, ONE);
        self.scale -= self.shrink;
        self.speed = [0, 1, 2].map(|axis| self.speed[axis] + self.gain[axis]);
        self.at = [0, 1, 2].map(|axis| self.at[axis] + self.speed[axis]);
        self.life > 0 && self.scale > 0
    }

    /// Whether the picture of `tick` has it: not before the bones are where they
    /// were when it was made.
    fn is_out(&self, tick: u64) -> bool {
        let time = self.age.saturating_mul(2) + 1 + (tick % 2) as i32;
        i64::from(time) * i64::from(ONE) >= i64::from(ONE + self.late) * 2
    }

    /// Where the picture of `tick` has it. The even tick of a frame is halfway to
    /// where the step went.
    fn shown(&self, tick: u64) -> [f32; 3] {
        let way = if tick % 2 == 0 { 0.5 } else { 1.0 };
        [0, 1, 2].map(|axis| self.was[axis] as f32 + (self.at[axis] - self.was[axis]) as f32 * way)
    }

    fn colour(&self) -> [u8; 3] {
        [0, 1, 2].map(|part| {
            let colour = blend(self.colours[0][part], self.colours[1][part], self.fade);
            if self.look.faint { colour / 4 } else { colour }
        })
    }
}

/// A free particle that fades out in `life` frames.
fn mote(look: Look, at: [i32; 3], speed: [i32; 3], size: i32, life: i32, colour: [u8; 3]) -> Particle {
    Particle {
        at,
        was: at,
        speed,
        gain: [0; 3],
        rides: None,
        look,
        streak: None,
        size,
        scale: ONE,
        shrink: 0,
        colours: [colour, [0; 3]],
        fade: 0,
        fades: ONE / life,
        life,
        age: 0,
        late: 0,
    }
}

fn blend(from: u8, to: u8, weight: i32) -> u8 {
    ((i32::from(from) * (ONE - weight) + i32::from(to) * weight) >> 12) as u8
}

/// What burns in one unit.
#[derive(Debug, Default)]
struct Burning {
    frame: u64,
    /// Where the bones of each object were, and how long it has burned.
    sources: HashMap<LiveId, (Vec<[i32; 3]>, i32)>,
    particles: Vec<Particle>,
    /// What the trails have left.
    sweeps: Vec<Sweep>,
    /// What the water shows, what waits for the next frame, and where Raziel's
    /// bones were in the last one.
    ripples: Ripples,
    waves: Vec<Wave>,
    breaths: Vec<Breath>,
    limbs: Vec<[i32; 3]>,
    /// The lights around Raziel while he sucks souls in.
    swirl: Swirl,
    /// What a clip or a script started, and how long ago.
    started: Vec<(LiveId, Work, i32)>,
    /// The wounds that wait for the next frame, and where the bones of what
    /// strikes were in the last one.
    wounds: Vec<Wound>,
    strikers: HashMap<LiveId, Vec<[i32; 3]>>,
    /// The bodies that burned in the last frame.
    alight: HashSet<LiveId>,
    /// The light behind who runs in circles, and how many frames each monster has
    /// drunk Raziel's life.
    whirl: Whirl,
    /// What blows and fire left on the monsters.
    skins: HashMap<LiveId, Skin>,
    drunk: HashMap<LiveId, i32>,
    /// The bolts in the air, and what each was doing.
    shots: HashMap<LiveId, reaver_bolt::Stage>,
    /// The light of the glows, the rings and the bolts, and of the flashes, now.
    lights: Vec<Shape>,
    flash: [f32; 3],
}

/// An object that burns now, with its bones in the world.
struct Burner {
    id: LiveId,
    works: Arc<[Work]>,
    bones: Vec<[i32; 3]>,
    /// How transparent it is, 4096 for all.
    haze: i32,
}

/// What draws the Soul Reaver.
#[derive(Clone)]
struct Arm {
    colours: reaver::Colours,
    blade: reaver::Blade,
    look: Look,
}

/// The particles of every unit in sight.
#[derive(Default)]
pub struct Flames {
    common: Option<Option<Arc<[u8]>>>,
    known: BTreeMap<String, (Arc<[Work]>, Option<Arc<[u8]>>)>,
    units: BTreeMap<String, Burning>,
    /// The last attack of the player whose trail was started.
    attack: u64,
    chance: u32,
    /// The Soul Reaver, once it is asked for.
    reaver: Option<Option<Arm>>,
    shots: Option<Shots>,
    /// The pictures of the water, by model, once they are asked for.
    water: Option<[Vec<Look>; 3]>,
    /// Where Raziel's bones are, in the unit that is followed next.
    victim: Vec<[i32; 3]>,
    /// The effects that clips started, and where: some shake the pad.
    shaken: Vec<([u8; 4], [i32; 3])>,
}

impl Flames {
    /// What the clips started for the pad since the last call, with the eye at
    /// `eye`.
    pub fn take_shocks(&mut self, eye: [i32; 3]) -> impl Iterator<Item = Shock> + '_ {
        self.shaken.drain(..).filter_map(move |(effect, at)| {
            let away = [0, 1, 2].map(|axis| (at[axis] - eye[axis]) as f32);
            Shock::of(effect, away.iter().map(|side| side * side).sum::<f32>().sqrt() as i32)
        })
    }

    /// The marks on the monsters of a unit.
    pub fn skins(&self, name: &str) -> HashMap<LiveId, Skin> {
        self.units.get(name).map(|burning| burning.skins.clone()).unwrap_or_default()
    }

    /// Tell where Raziel's bones are, whatever unit he is in, for the next unit that
    /// is followed.
    pub fn see_victim(&mut self, bones: Vec<[i32; 3]>) {
        self.victim = bones;
    }

    /// Read how the bolts look, with the clips in `folder`.
    pub fn load_shots(&mut self, assets: &SceneAssets, folder: Option<&std::path::Path>) {
        let clips = folder.and_then(|folder| std::fs::read(folder.join(format!("{}.SRA", reaver_bolt::OBJECT.to_ascii_uppercase()))).ok());
        self.shots = assets.object_bytes(reaver_bolt::OBJECT).zip(clips).and_then(|(object, clips)| Shots::read(&object, clips));
    }

    /// The bones of the bolts in the air. No object of a unit has their ids.
    fn shot_places(&self, unit: &FrameState) -> HashMap<LiveId, Vec<Place>> {
        let shots = self.shots.iter().flat_map(|shots| unit.bolts().iter().map(move |bolt| (shots, bolt)));
        shots.map(|(shots, bolt)| (shot_id(bolt), shots.places(bolt))).collect()
    }

    /// The bones of what no unit has as an object: the bolts in the air, and the
    /// Soul Reaver while something of a unit works on it.
    fn loose_places(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose]) -> HashMap<LiveId, Vec<Place>> {
        let mut places = self.shot_places(unit);
        if self.units.get(name).is_some_and(|burning| burning.started.iter().any(|(id, ..)| *id == BLADE)) {
            places.extend(self.blade_places(assets, unit, poses).map(|blade| (BLADE, blade)));
        }
        places
    }

    /// The bones of the Soul Reaver on his arm.
    fn blade_places(&mut self, assets: &mut SceneAssets, unit: &FrameState, poses: &[ActorPose]) -> Option<Vec<Place>> {
        let (_, player) = unit.blade().zip(unit.player())?;
        let object = unit.live().get(player).ok().filter(|object| object.visible)?;
        let hand = *assets.bone_places(object, poses.iter().find(|pose| pose.actor == player))?.get(reaver::BONE)?;
        let bones = &self.arm(assets)?.blade.bones;
        Some(bones.iter().map(|bone| Place { at: hand.point(bone.map(|side| side as f32)).map(|side| side.round() as i32), ..hand }).collect())
    }

    /// Start what the clips of the bolts throw.
    fn start_shots(&mut self, assets: &SceneAssets, name: &str, unit: &FrameState) {
        let Some(shots) = &self.shots else { return };
        let burning = self.units.entry(name.to_string()).or_default();
        burning.shots.retain(|id, _| unit.bolts().iter().any(|bolt| shot_id(bolt) == *id));
        let mut begun = Vec::new();
        for bolt in unit.bolts() {
            let (id, stage) = (shot_id(bolt), reaver_bolt::stage(bolt));
            if burning.shots.insert(id, stage) != Some(stage) {
                begun.extend(shots.effects(bolt.kind, stage.0).iter().map(|effect| (id, *effect)));
            }
        }
        for (id, effect) in begun {
            self.start(assets, name, unit, reaver_bolt::OBJECT, id, |_| Some(effect));
        }
    }

    /// Bring the particles of a unit to `tick`. Two ticks make a frame.
    pub fn follow(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose], tick: u64) {
        for pose in poses {
            for event in pose.events.iter().filter(|event| event.kind == CLIP_EFFECT) {
                if let (Some(&effect), Ok(object)) = (event.data.first_chunk::<4>(), unit.live().get(pose.actor)) {
                    self.shaken.push((effect, object.position));
                    self.start(assets, name, unit, &object.name, pose.actor, |_| Some(effect));
                }
            }
        }
        // Only the unit he is in has an attack of his.
        if let Some((attack, id, mut record)) = unit.player_trail().filter(|(attack, ..)| *attack != self.attack) {
            self.attack = attack;
            // The one of the Soul Reaver is of its blade, in the colour of its
            // kind, whose bones come after his.
            if let Some((kind, arm)) = unit.blade().zip(self.arm(assets).cloned())
                && let Ok(object) = unit.live().get(id)
                && let Some(bones) = assets.bones_in_world(object, poses.iter().find(|pose| pose.actor == id))
            {
                record.colours = [arm.colours.blade(kind), [0; 3]];
                record.bones = record.bones.map(|bone| bone + bones.len());
            }
            let trail = Trail::of(record).map(|trail| (id, Work::Trails(trail), 0));
            self.units.entry(name.to_string()).or_default().started.extend(trail);
        }
        self.start_shots(assets, name, unit);
        let frame = tick / 2;
        if self.units.get(name).is_none_or(|burning| burning.frame != frame) {
            self.burn(assets, name, unit, poses, frame);
        }
        self.shine(assets, name, unit, poses, tick);
    }

    /// Put the light of a unit where its bones are in this tick.
    fn shine(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose], tick: u64) {
        let (mut lights, mut flash) = (Vec::new(), [0.0; 3]);
        // The even tick of a frame is halfway through it.
        let (frame, way) = (tick / 2, if tick % 2 == 0 { 0.5 } else { 1.0 });
        let mut loose = self.loose_places(assets, name, unit, poses);
        let objects = unit.live().iter().filter(|(_, object)| object.visible).map(|(id, object)| (id, Some(object)));
        for (id, object) in objects.chain(loose.keys().map(|id| (*id, None)).collect::<Vec<_>>()) {
            let works = object.filter(|_| !unit.is_spent(id)).map_or_else(|| [].into(), |object| self.known(assets, &object.name).0);
            let Some(burning) = self.units.get_mut(name) else { return };
            let age = burning.sources.get(&id).map_or(0, |(_, age)| *age);
            let shines = |work: &Work, age: i32| !matches!(work, Work::Throws(_) | Work::Trails(_)) && work.works(age);
            let mut started: Vec<_> = burning.started.iter_mut().filter(|(asked, work, age)| *asked == id && shines(work, *age)).collect();
            if started.is_empty() && !works.iter().any(|work| shines(work, age)) {
                continue;
            }
            let pose = poses.iter().find(|pose| pose.actor == id);
            let Some(places) = object.map_or_else(|| loose.remove(&id), |object| assets.bone_places(object, pose)) else { continue };
            for (_, work, _) in &mut started {
                if let Work::Rings(ring) = work {
                    ring.start(&places);
                }
            }
            let bones: Vec<_> = places.iter().map(|place| place.at).collect();
            let haze = unit.haze(id).into();
            // A ring only pales while the realm changes.
            let pale = if unit.realm().settled().is_some() { ONE } else { ONE - haze };
            let own = works.iter().filter(|work| shines(work, age)).map(|work| (work, age));
            for (work, age) in own.chain(started.iter().map(|(_, work, age)| (work, *age))) {
                let frames = (age as f32 - 1.0 + way).max(0.0);
                match work {
                    Work::Throws(_) | Work::Trails(_) => {}
                    Work::Cones(cone) => lights.extend(cone.shapes(&bones)),
                    Work::Glows(glow) => lights.extend(glow.shapes(&bones, (frames * glows::FRAME as f32) as i32, fading::glow(haze, unit.realm()))),
                    Work::Rings(ring) => lights.extend(ring.shape(&places, frames, frame).map(|ring| ring.dimmed(pale))),
                    Work::Bolts(bolt) => {
                        // Each bolt has its own chance in every frame.
                        let chance = |frame: u64| (frame as u32).wrapping_mul(0x9E37_79B1).wrapping_add(lights.len() as u32 * 0x2_4C7B) >> 8;
                        let chance = [frame.saturating_sub(1), frame].map(chance);
                        lights.extend(bolt.shapes(&places, age, way, chance));
                    }
                    Work::Flashes(one) => {
                        let light = one.light(frames);
                        flash = [0, 1, 2].map(|part| flash[part] + light[part]);
                    }
                }
            }
        }
        for (id, brain) in unit.monsters() {
            let Some((glow, time)) = brain.aura().filter(|_| !unit.is_spent(*id)) else { continue };
            let light = fading::glow(unit.haze(*id).into(), unit.realm());
            lights.extend(bones_of(assets, unit, poses, *id).map(|bones| glow.shapes(&bones, time, light)).into_iter().flatten());
        }
        lights.extend(self.lights_of_kain(assets, unit, poses, frame, way));
        if let Some(burning) = self.units.get_mut(name) {
            lights.extend(burning.whirl.shapes(way));
            for (id, bone) in unit.drinkers() {
                let ends = bones_of(assets, unit, poses, id).and_then(|bones| bones.get(bone).copied()).zip(self.victim.get(drain::TO).copied());
                let Some((from, to)) = ends else { continue };
                let age = burning.drunk.get(&id).copied().unwrap_or_default();
                lights.extend(Bolt::drain().shapes(&[Place::level(from), Place::level(to)], age, way, [0; 2]));
            }
            (burning.lights, burning.flash) = (lights, flash);
        }
    }

    /// The light that closes around his hand, and the one that leaves it.
    fn lights_of_kain(&mut self, assets: &mut SceneAssets, unit: &FrameState, poses: &[ActorPose], frame: u64, way: f32) -> Vec<Shape> {
        let mut lights = Vec::new();
        for (id, brain) in unit.monsters().filter(|(_, brain)| brain.charge().is_some() || brain.rays().is_some()) {
            let Some(object) = unit.live().get(*id).ok().filter(|object| object.visible) else { continue };
            let Some(places) = assets.bone_places(object, poses.iter().find(|pose| pose.actor == *id)) else { continue };
            if let Some((place, left)) = brain.charge().and_then(|(bone, left)| Some((places.get(bone)?, left))) {
                lights.push(crate::engine::kain::halo(place.at, left));
            }
            let Some((rays, from)) = brain.rays().and_then(|rays| Some((rays, *places.get(rays.bone)?))) else { continue };
            let (_, Some(data)) = self.known(assets, &object.name) else { continue };
            let Some(Some(common)) = &self.common else { continue };
            let Some(bolt) = listed(&data, usize::from(rays.effect)).and_then(|effect| spells::bolt(common, effect)).map(spells::Bolt::joining) else { continue };
            let bones = match rays.target {
                Some(target) => bones_of(assets, unit, poses, target).unwrap_or_default(),
                None => self.victim.clone(),
            };
            for (number, end) in (1..).zip(rays.tips(from.at, &bones)) {
                let chance = |frame: u64| (frame as u32).wrapping_add(number * 0x1_0001).wrapping_mul(0x9E37_79B1) >> 8;
                lights.extend(bolt.shapes(&[from, spells::Place::level(end)], frame as i32 & 0xFFFF, way, [frame.saturating_sub(1), frame].map(chance)));
            }
        }
        lights
    }

    fn burn(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose], frame: u64) {
        let loose = self.loose_places(assets, name, unit, poses);
        let burning = self.units.entry(name.to_string()).or_default();
        burning.started.retain(|(id, ..)| unit.live().get(*id).is_ok() || loose.contains_key(id));
        let asked: HashSet<LiveId> = burning.started.iter().map(|(id, ..)| *id).collect();
        let loose = loose.into_iter().map(|(id, places)| Burner { id, works: [].into(), bones: places.iter().map(|place| place.at).collect(), haze: 0 });
        let mut burners: Vec<_> = loose.collect();
        for (id, object) in unit.live().iter() {
            if !object.visible {
                continue;
            }
            let works = if unit.is_spent(id) { [].into() } else { self.known(assets, &object.name).0 };
            if works.is_empty() && !asked.contains(&id) {
                continue;
            }
            let pose = poses.iter().find(|pose| pose.actor == id);
            let Some(places) = assets.bone_places(object, pose) else { continue };
            let mut bones: Vec<_> = places.iter().map(|place| place.at).collect();
            if unit.player() == Some(id)
                && unit.blade().is_some()
                && let Some((arm, hand)) = self.arm(assets).zip(places.get(reaver::BONE))
            {
                bones.extend(arm.blade.bones.iter().map(|bone| hand.point(bone.map(|side| side as f32)).map(|side| side.round() as i32)));
            }
            burners.push(Burner { id, works, bones, haze: unit.haze(id).into() });
        }
        let passed = frame.saturating_sub(self.units.get(name).map_or(0, |burning| burning.frame));
        self.advance(name, frame, unit.realm().vertex_weight(), &burners);
        self.drink(assets, name, unit, poses);
        self.bleed(assets, name, unit, poses, passed);
        self.dissolve(assets, name, unit, poses);
        self.stir(assets, name, unit, poses, passed);
        self.swirl(assets, name, unit, poses, frame, passed);
        if (1..STALE).contains(&passed) {
            self.spray(assets, name, unit, poses);
        }
    }

    /// One frame of the flames that hunters throw.
    fn spray(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose]) {
        let Some(Some(common)) = self.common.clone() else { return };
        let Some(look) = look(&common, 0, 0) else { return };
        let mut thrown = Vec::new();
        for (id, hand, slots) in unit.jets() {
            let Some(from) = bones_of(assets, unit, poses, id).and_then(|bones| bones.get(hand).copied()) else { continue };
            let light = ONE - i32::from(unit.haze(id));
            for (far, way, size) in flame_thrower::flames(slots.into_iter()) {
                let to = crate::engine::monster_fight::ahead(from, way, far as i32);
                let at = to.map(|axis| axis + (self.roll() & 0xF) as i32);
                let flame = mote(look, at, [0; 3], size as i32, flame_thrower::LASTS, flame_thrower::COLOUR.map(|part| (i32::from(part) * light >> 12) as u8));
                thrown.push(flame);
            }
        }
        if let Some(burning) = self.units.get_mut(name) {
            burning.particles.extend(thrown);
        }
    }

    /// One frame of the light behind who runs in circles, and of what flies to who
    /// drinks Raziel's life.
    fn drink(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose]) {
        let circle = unit.circle().map(|circle| {
            let bones = bones_of(assets, unit, poses, circle.by);
            (circle, bones.and_then(|bones| Some([*bones.get(circle.bones[0])?, *bones.get(circle.bones[1])?])))
        });
        let mut sparks = Vec::new();
        for (id, bone) in unit.drinkers() {
            let Some(to) = bones_of(assets, unit, poses, id).and_then(|bones| bones.get(bone).copied()) else { continue };
            let chance = self.roll();
            let look = self.common.iter().flatten().find_map(|common| look(common, 0, 0));
            let spark = drain::spark(&self.victim, to, chance).zip(look);
            sparks.push((id, spark.map(|((at, speed), look)| mote(look, at, speed, drain::SIZE, drain::LIVES, drain::COLOUR))));
        }
        let Some(burning) = self.units.get_mut(name) else { return };
        burning.whirl.step(circle);
        for (id, spark) in sparks {
            *burning.drunk.entry(id).or_default() += 1;
            burning.particles.extend(spark);
        }
    }

    /// The sparks of the bodies that burn away.
    fn dissolve(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose]) {
        let Some(look) = self.common.iter().flatten().find_map(|common| look(common, 0, 1)) else { return };
        let mut sparks = Vec::new();
        for pose in poses {
            let shine = unit.shine(pose.actor);
            if shine.dissolving.is_none() && shine.sieve.is_none() {
                continue;
            }
            let Some(object) = unit.live().get(pose.actor).ok().filter(|object| object.visible) else { continue };
            let place = pose.position.unwrap_or(object.position);
            let (cut, colour) = match shine.dissolving {
                Some(body) => (assets.cut(object, Some(pose), body), spark::COLOUR),
                None => (shine.sieve.map(|sieve| sieve.cut(place)), Sieve::COLOUR),
            };
            let Some((cut, (positions, indices))) = cut.zip(assets.body(object, pose)) else { continue };
            for point in cut.crossings(&positions, &indices) {
                let Some((off, speed)) = spark::thrown(self.roll() << 15 | self.roll()) else { continue };
                let at = [0, 1, 2].map(|axis| place[axis] + point[axis].round() as i32 + off[axis]);
                sparks.push(Particle { gain: spark::FALLS, ..mote(look, at, speed, spark::SIZE, spark::LIVES, colour) });
            }
        }
        if let Some(burning) = self.units.get_mut(name) {
            burning.particles.extend(sparks);
        }
    }

    /// Wounds of a unit, to show from the next frame on.
    pub fn wound(&mut self, name: &str, wounds: Vec<Wound>) {
        if !wounds.is_empty() {
            self.units.entry(name.to_string()).or_default().wounds.extend(wounds);
        }
    }

    /// The light on those that the wave of a glyph touched, along the bones of a fire.
    pub fn light_up(&mut self, name: &str, touched: Vec<Touched>) {
        if touched.is_empty() {
            return;
        }
        let lights = touched.into_iter().flat_map(|Touched { id, along, colour }| {
            along.into_iter().zip(BURNING_HALVES).map(move |(bones, half)| (id, Work::Glows(Glow::touching(bones, half, colour)), 0))
        });
        self.units.entry(name.to_string()).or_default().started.extend(lights);
    }

    /// Who goes through the water of a unit, and Raziel's bubbles, to show from the
    /// next frame on.
    pub fn wet(&mut self, name: &str, waves: Vec<Wave>, breaths: Vec<Breath>) {
        if !waves.is_empty() || !breaths.is_empty() {
            let burning = self.units.entry(name.to_string()).or_default();
            burning.waves.extend(waves);
            burning.breaths.extend(breaths);
        }
    }

    /// The water of a unit, `passed` frames after the last one.
    fn stir(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose], passed: u64) {
        let Some(water) = unit.world().level.water else { return };
        let now = unit.player().and_then(|id| bones_of(assets, unit, poses, id)).unwrap_or_default();
        if self.water.is_none() {
            let (_, data) = self.known(assets, ripples::OBJECT);
            let looks = |model, face, first, count: usize| {
                let data = data.as_deref();
                (0..count).filter_map(|index| picture(data?, model, face, first + index)).collect()
            };
            self.water = Some([looks(ripples::RING, 0, 0, 1), looks(ripples::RIPPLE, 0, 0, 1), looks(ripples::BUBBLE, 1, 1, ripples::BUBBLES as usize)]);
        }
        let drop = self.common.iter().flatten().find_map(|common| look(common, 0, 0));
        let Some(mut burning) = self.units.remove(name) else { return };
        if passed < STALE {
            (0..passed).for_each(|_| burning.ripples.step(water));
        } else {
            burning.ripples.clear();
            burning.limbs.clear();
        }
        for Wave { at, lights, splashes } in std::mem::take(&mut burning.waves) {
            (0..lights).for_each(|_| burning.ripples.stand(at));
            // The drops come with each of its lights.
            for look in drop.iter().filter(|_| splashes).cycle().take(if splashes { ripples::DROPS * usize::from(lights) } else { 0 }) {
                let (off, speed) = ripples::drop([self.roll(), self.roll()]);
                let at = [0, 1, 2].map(|axis| at[axis] + off[axis]);
                let drop = mote(*look, at, speed, ripples::DROP_SIZE, ripples::DROP_LIVES, ripples::DROP_COLOUR);
                burning.particles.push(Particle { gain: ripples::DROP_FALLS, ..drop });
            }
        }
        for breath in std::mem::take(&mut burning.breaths) {
            for &bone in breath.bones {
                let Some(&now) = now.get(bone) else { continue };
                let was = burning.limbs.get(bone).copied().unwrap_or(now);
                (0..breath.pairs).for_each(|_| burning.ripples.breathe(was, now, breath.rise, || self.roll()));
            }
        }
        burning.limbs = now;
        self.units.insert(name.to_string(), burning);
    }

    /// The lights around Raziel while he sucks souls in, `passed` frames after the
    /// last one.
    fn swirl(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose], frame: u64, passed: u64) {
        let toward = unit.sucks_toward();
        let Some(mut burning) = self.units.remove(name) else { return };
        if passed >= STALE {
            burning.swirl.clear();
        }
        if passed < STALE && (toward.is_some() || !burning.swirl.is_empty()) {
            let middle = unit.player().and_then(|id| bones_of(assets, unit, poses, id)).and_then(|bones| bones.get(swirl::BONE).copied());
            (0..passed).rev().for_each(|before| burning.swirl.step(frame - before, middle, toward, || self.roll()));
        }
        self.units.insert(name.to_string(), burning);
    }

    /// Raziel, `id`, picks up a weapon: a light in his hand.
    pub fn grasp(&mut self, name: &str, id: LiveId) {
        self.units.entry(name.to_string()).or_default().started.push((id, Work::Glows(Glow::grasp()), 0));
    }

    /// The blood of this frame, `passed` frames after the last one.
    fn bleed(&mut self, assets: &mut SceneAssets, name: &str, unit: &FrameState, poses: &[ActorPose], passed: u64) {
        let mut bones = |id: LiveId| {
            let object = unit.live().get(id).ok().filter(|object| object.visible)?;
            assets.bones_in_world(object, poses.iter().find(|pose| pose.actor == id))
        };
        let Some(burning) = self.units.get_mut(name) else { return };
        let wounds = std::mem::take(&mut burning.wounds);
        let now = unit.strikers_in_sight().into_iter().filter_map(|id| Some((id, bones(id)?))).collect();
        let was = std::mem::replace(&mut burning.strikers, now);
        let burned = std::mem::take(&mut burning.alight);
        let mut skins = std::mem::take(&mut burning.skins);
        let (mut fresh, mut flashes) = (Vec::new(), Vec::new());
        let Some(Some(common)) = self.common.clone() else { return };
        let (mut spilt, mut running) = (Vec::new(), Vec::new());
        for wound in wounds {
            let Some(at) = bones(wound.by).and_then(|bones| bones.get(wound.bone).copied()) else { continue };
            let was = was.get(&wound.by).and_then(|bones| bones.get(wound.bone)).filter(|_| !wound.still && (1..STALE).contains(&passed));
            let way = was.map_or([0; 3], |was| [0, 1, 2].map(|axis| (at[axis] - was[axis]) / passed as i32));
            let drops = match wound.flow {
                Flow::Drops(drops) => drops,
                Flow::Burst => {
                    self.burst_out(&common, at, way, &mut spilt);
                    continue;
                }
                Flow::Runs => {
                    running.extend(look(&common, 0, 1).map(|look| (wound.by, Work::Throws(running_blood(look, wound.bone)), 0)));
                    continue;
                }
            };
            fresh.extend(wound.on.map(|on| (on, at, wound.burns)));
            if wound.blood.flashes() {
                flashes.push((wound.on.or(wound.still.then_some(wound.by)), at, wound.burns));
            }
            self.spill(&common, at, way, drops, wound.blood, &mut spilt);
        }
        let (mut alight, mut kindled) = (HashSet::new(), Vec::new());
        for (id, bleeding) in unit.bleeding() {
            let Some(bones) = bones(id).filter(|bones| !bones.is_empty()) else { continue };
            match bleeding {
                Bleeding::Gush(bone, blood) => {
                    if let Some(&at) = bones.get(bone) {
                        self.spill(&common, at, [0; 3], GUSH_DROPS, blood, &mut spilt);
                    }
                }
                Bleeding::Sparks => {
                    let at = bones[self.roll() as usize % bones.len()];
                    let speed = [4 - (self.roll() & 7) as i32, 4 - (self.roll() & 7) as i32, 0];
                    let spark = look(&common, 0, 2).map(|look| mote(look, at, speed, 0x18, 0x10, [0x28, 0x28, 0xFF]));
                    spilt.extend(spark.map(|spark| Particle { gain: [0, 0, 1], ..spark }));
                }
                Bleeding::Fire(fire) => {
                    alight.insert(id);
                    if !burned.contains(&id) {
                        fresh.extend(unit.live().get(id).ok().map(|object| (id, object.position, true)));
                        let glows = fire.glows.into_iter().zip(BURNING_HALVES);
                        kindled.extend(glows.map(|(bones, half)| (id, Work::Glows(Glow::along(bones, half)), 0)));
                    }
                    let Some(look) = look(&common, 0, 0) else { continue };
                    let burner = Burner { id, works: [].into(), bones, haze: 0 };
                    for bone in fire.flames {
                        self.emit(&Work::Throws(burst(look, bone)), &burner, 0, 0, &mut spilt);
                    }
                }
                Bleeding::Steam => {
                    for at in &bones[1..] {
                        let at = at.map(|side| side - 64 + (self.roll() & 0x7F) as i32);
                        let steam = look(&common, 0, 0).map(|look| mote(look, at, [0, 0, 0x18], 0x50, 0x20, [4; 3]));
                        spilt.extend(steam.map(|steam| Particle { shrink: -0x100, ..steam }));
                    }
                }
            }
        }
        for (on, at, burns) in flashes {
            let marked = on.and_then(|id| Some((id, unit.monster(id).filter(|brain| brain.is_marked())?)));
            // Without any health lost, a blow does not flash on one that keeps marks.
            if marked.is_some_and(|(_, brain)| !burns && brain.wear().0 <= 0) {
                continue;
            }
            let body = marked.and_then(|(id, _)| {
                let object = unit.live().get(id).ok().filter(|object| object.visible)?;
                assets.skin(object, poses.iter().find(|pose| pose.actor == id))
            });
            let at = body.map_or(at, |body| body.struck(at, burns));
            spilt.extend(look(&common, 0, 0).map(|look| mote(look, at, [0; 3], 0x60, 8, [0xFF; 3])));
        }
        for (id, at, burns) in fresh {
            let Some(brain) = unit.monster(id).filter(|brain| brain.is_marked()) else { continue };
            let Some(object) = unit.live().get(id).ok().filter(|object| object.visible) else { continue };
            let Some(body) = assets.skin(object, poses.iter().find(|pose| pose.actor == id)) else { continue };
            let (lost, most, colour) = brain.wear();
            if burns {
                skins.entry(id).or_default().burn(&body, at);
            } else if lost > 0 && most > 0 {
                skins.entry(id).or_default().blow(&body, at, (lost.min(most) * 0x100 / most) as i32, colour);
            }
        }
        for (&id, brain) in unit.monsters().filter(|(_, brain)| brain.gashes() > 0) {
            if skins.get(&id).is_some_and(|skin| skin.gashes() >= brain.gashes()) {
                continue;
            }
            let Some(object) = unit.live().get(id).ok().filter(|object| object.visible) else { continue };
            let Some(body) = assets.skin(object, poses.iter().find(|pose| pose.actor == id)) else { continue };
            skins.entry(id).or_default().gash(&body, object.position, brain.gashes(), brain.wear().2);
        }
        skins.retain(|id, skin| {
            if alight.contains(id) {
                skin.darken();
            }
            let wear = unit.monster(*id).map(|brain| brain.wear());
            // Melchiah's are not of his health.
            skin.gashes() > 0 || wear.is_some_and(|(lost, most, colour)| skin.heal(lost, most, colour))
        });
        if let Some(burning) = self.units.get_mut(name) {
            burning.skins = skins;
            burning.particles.extend(spilt);
            for (id, work, age) in &mut burning.started {
                if let Work::Glows(glow) = work {
                    if burned.contains(id) && !alight.contains(id) {
                        glow.put_out(*age);
                    }
                }
            }
            burning.started.extend(kindled);
            burning.started.extend(running);
            burning.alight = alight;
        }
    }

    /// The drops of one wound: each goes a smaller part of `way`, how far the
    /// blow moves in a frame.
    fn spill(&mut self, common: &[u8], at: [i32; 3], way: [i32; 3], drops: i32, blood: Blood, spilt: &mut Vec<Particle>) {
        let Some(((colour, size, gain), look)) = blood.drops().zip(look(common, 0, 1)) else { return };
        for part in (1..=drops).rev() {
            let speed = way.map(|way| way * part / 0x80 - 4 + (self.roll() & 7) as i32);
            spilt.push(Particle { gain, ..mote(look, at, speed, size, 0x10, colour) });
        }
    }

    /// A weapon comes out of the body: each drop goes a larger part of `way`.
    fn burst_out(&mut self, common: &[u8], at: [i32; 3], way: [i32; 3], spilt: &mut Vec<Particle>) {
        let Some(look) = look(common, 0, 1) else { return };
        for part in 1..=blood::BURST_DROPS {
            let speed = way.map(|way| way * part / 0x40 - 7 + (self.roll() & 0xF) as i32);
            spilt.push(Particle { gain: [0, 0, -2], fades: 0xBB, ..mote(look, at, speed, 0x10, blood::BURST_LIVES, blood::THROUGH) });
        }
    }

    /// Start effect `number` of an object's own list.
    pub fn start_listed(&mut self, assets: &SceneAssets, name: &str, unit: &FrameState, id: LiveId, number: u8) {
        if let Ok(object) = unit.live().get(id) {
            self.start(assets, name, unit, &object.name, id, |data| listed(data, usize::from(number)));
        }
    }

    fn start(&mut self, assets: &SceneAssets, name: &str, unit: &FrameState, model: &str, id: LiveId, effect: impl Fn(&[u8]) -> Option<[u8; 4]>) {
        let (_, Some(data)) = self.known(assets, model) else { return };
        let Some(Some(common)) = &self.common else { return };
        let Some(effect) = effect(&data) else { return };
        // Only Raziel starts effects on what he carries, and all are for the Soul Reaver.
        let kind = unit.blade();
        let id = match (spells::on_carried(common, effect), kind) {
            (false, _) => id,
            (true, Some(_)) if unit.player() == Some(id) => BLADE,
            _ => return,
        };
        let fire = kind == Some(reaver::FIRE);
        let works = works_of(&data, common, effect, true).into_iter().map(|work| if fire { work.in_fire() } else { work });
        let started = &mut self.units.entry(name.to_string()).or_default().started;
        started.extend(works.map(|work| (id, work, 0)));
    }

    /// What a flake of snow looks like, at no place.
    pub fn flake(&mut self, assets: &SceneAssets) -> Option<Sprite> {
        let (_, data) = self.known(assets, COMMON);
        let look = look(&data?, 0, 1)?;
        let light = if look.faint { 0xFF / 4 } else { 0xFF };
        Some(Sprite { at: [0.0; 3], half: 0.0, page: look.page, uv: look.uv, colour: [light; 3], part: None, flat: false })
    }

    /// What an object does from the start, and its data.
    fn known(&mut self, assets: &SceneAssets, name: &str) -> (Arc<[Work]>, Option<Arc<[u8]>>) {
        if let Some(known) = self.known.get(name) {
            return known.clone();
        }
        let view = |name: &str| Some(Arc::from(object::object_view(&assets.object_bytes(name)?)?.0));
        let common = self.common.get_or_insert_with(|| view(COMMON)).clone();
        let data: Option<Arc<[u8]>> = common.is_some().then(|| view(name)).flatten();
        let found = data.as_ref().zip(common).map_or_else(Vec::new, |(data, common)| works(data, &common));
        let found = (Arc::from(found), data);
        self.known.insert(name.to_string(), found.clone());
        found
    }

    fn advance(&mut self, name: &str, frame: u64, spectral: i32, burners: &[Burner]) {
        let mut burning = self.units.remove(name).unwrap_or_default();
        let steps = match frame.checked_sub(burning.frame) {
            Some(steps) if steps < STALE => steps,
            _ => {
                // What was started went on out of sight.
                let unseen = frame.saturating_sub(burning.frame + STALE).min(i32::MAX as u64) as i32;
                if burning.frame > 0 {
                    burning.started.iter_mut().for_each(|(_, _, age)| *age = age.saturating_add(unseen));
                }
                burning.particles.clear();
                burning.sweeps.clear();
                burning.sources.clear();
                STALE
            }
        };
        burning.frame = frame;
        burning.sources.retain(|id, _| burners.iter().any(|burner| burner.id == *id));
        for step in 0..steps {
            // Bones only move in the first frame of several.
            let moved = |id: LiveId, bone: usize| {
                let now = burners.iter().find(|burner| burner.id == id)?.bones.get(bone)?;
                let was = burning.sources.get(&id)?.0.get(bone)?;
                Some([0, 1, 2].map(|axis| now[axis] - was[axis])).filter(|_| step == 0)
            };
            burning.particles.retain_mut(|particle| {
                let moved = particle.rides.and_then(|(id, bone, _)| moved(id, bone));
                particle.step(moved)
            });
            burning.sweeps.retain_mut(Sweep::step);
            for burner in burners {
                let age = burning.sources.entry(burner.id).or_default();
                for work in burner.works.iter().filter(|work| work.works(age.1)) {
                    self.emit(work, burner, frame - (steps - 1 - step).min(frame), spectral, &mut burning.particles);
                }
                age.1 = age.1.saturating_add(1);
                age.0.clone_from(&burner.bones);
            }
            for (id, work, age) in &mut burning.started {
                // Hidden, it throws nothing, but its time goes on.
                if let Some(burner) = burners.iter().find(|burner| burner.id == *id) {
                    match work {
                        Work::Trails(trail) => burning.sweeps.extend(trail.step(&burner.bones)),
                        _ => self.emit(work, burner, frame - (steps - 1 - step).min(frame), spectral, &mut burning.particles),
                    }
                }
                *age = age.saturating_add(1);
            }
            burning.started.retain(|(_, work, age)| work.works(*age));
        }
        let spare = burning.particles.len().saturating_sub(POOL);
        burning.particles.drain(..spare);
        self.units.insert(name.to_string(), burning);
    }

    fn emit(&mut self, work: &Work, burner: &Burner, frame: u64, spectral: i32, particles: &mut Vec<Particle>) {
        let Work::Throws(emitter) = work else { return };
        let count = match emitter.count {
            count if count < 0 => i32::from(self.roll() as i32 % count == 0),
            count => count,
        };
        let Some(&bone) = burner.bones.get(emitter.bone) else { return };
        let reach = match emitter.source {
            Source::Towards(end) | Source::Streak(end) => match burner.bones.get(end) {
                Some(end) => [0, 1, 2].map(|axis| end[axis] - bone[axis] + emitter.spread),
                None => return,
            },
            _ => [emitter.spread; 3],
        };
        for number in 0..count {
            let mut at = [0, 1, 2].map(|axis| {
                bone[axis] + emitter.offset[axis] - emitter.spread / 2 + ((self.roll() & 0x7F) as i32 * (reach[axis] * 32) >> 12)
            });
            at[2] += wave(emitter.wave, frame);
            let streak = matches!(emitter.source, Source::Streak(_)).then(|| [0, 1, 2].map(|axis| -((at[axis] - bone[axis]) / emitter.life)));
            let speed = streak.unwrap_or_else(|| {
                emitter.speed.map(|speed| if emitter.exact { speed } else { speed * ((self.roll() & 0x1FF) as i32 - 0xFF) / ONE })
            });
            let [mut from, to] = emitter.colours;
            if emitter.swaps {
                from = [blend(from[0], from[2], spectral), from[1], blend(from[2], from[0], spectral)];
            }
            // Of a transparent body it starts that far gone, and with less light too.
            let dim = |colour: [u8; 3]| colour.map(|part| blend(part, 0, burner.haze));
            particles.push(Particle {
                at,
                was: at,
                speed,
                gain: emitter.gain,
                rides: match emitter.source {
                    Source::Bone => Some((burner.id, emitter.bone, false)),
                    Source::Torch => Some((burner.id, emitter.bone, true)),
                    _ => None,
                },
                look: emitter.look,
                streak,
                size: emitter.size,
                scale: if emitter.shrink == 0 { ONE } else { emitter.scale },
                shrink: emitter.shrink,
                colours: [dim(from), dim(to)],
                fade: burner.haze,
                fades: (ONE - burner.haze) / emitter.life,
                life: emitter.life,
                age: 0,
                late: number * ONE / count,
            });
        }
    }

    /// 15 bits of chance.
    fn roll(&mut self) -> u32 {
        self.chance = self.chance.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        self.chance >> 16 & 0x7FFF
    }

    /// The light over the whole picture that a unit makes; 1 is white.
    pub fn flash(&self, name: &str) -> [f32; 3] {
        self.units.get(name).map_or([0.0; 3], |burning| burning.flash)
    }

    /// The light without a texture of a unit in the picture of `tick`.
    pub fn beams(&self, name: &str, tick: u64, shift: [i32; 3], part: Option<ScreenPart>) -> impl Iterator<Item = Beam> + '_ {
        let burning = || self.units.get(name).into_iter();
        let streaks = burning().flat_map(|burning| &burning.particles).filter(move |particle| particle.is_out(tick)).filter_map(move |particle| {
            let from = particle.shown(tick);
            let to = particle.streak.map(|way| [0, 1, 2].map(|axis| from[axis] + way[axis] as f32))?;
            Some(Shape::Line { ends: [from, to], colours: particle.colours })
        });
        let lights = burning().flat_map(|burning| &burning.lights).copied();
        let sweeps = burning().flat_map(|burning| &burning.sweeps).map(move |sweep| sweep.shape(tick));
        streaks.chain(lights).chain(sweeps).map(move |shape| Beam { shape: shape.moved(shift), part })
    }

    fn arm(&mut self, assets: &SceneAssets) -> Option<&Arm> {
        let read = || {
            let data = |name: &str| Some(object::object_view(&assets.object_bytes(name)?)?.0.to_vec());
            let blade = reaver::Blade::read(&assets.object_bytes(reaver::OBJECT)?)?;
            Some(Arm { colours: reaver::Colours::read(&data(reaver::OBJECT)?)?, blade, look: look(&data(COMMON)?, 0, 0)? })
        };
        self.reaver.get_or_insert_with(read).as_ref()
    }

    /// The Soul Reaver on the arm of the Raziel of `unit`.
    pub fn reaver(&mut self, assets: &mut SceneAssets, unit: &FrameState, poses: &[ActorPose], shift: [i32; 3], part: Option<ScreenPart>) -> (Vec<Sprite>, Vec<Beam>) {
        let none = (Vec::new(), Vec::new());
        let Some((blade, player)) = unit.reaver().zip(unit.player()) else { return none };
        let Some(Arm { colours, look, .. }) = self.arm(assets) else { return none };
        let Some(object) = unit.live().get(player).ok().filter(|object| object.visible) else { return none };
        let Some(bones) = assets.bone_places(object, poses.iter().find(|pose| pose.actor == player)) else { return none };
        let squares = blade.squares(&bones, colours).into_iter().map(|(at, half, colour)| Sprite {
            at: [0, 1, 2].map(|axis| at[axis] + shift[axis] as f32),
            half,
            page: look.page,
            uv: look.uv,
            colour: if look.faint { colour.map(|part| part / 4) } else { colour },
            part,
            flat: false,
        });
        let beams = blade.shapes(&bones, colours, unit.ticks()).into_iter().map(|shape| Beam { shape: shape.moved(shift), part });
        (squares.collect(), beams.collect())
    }

    /// The particles of a unit as the picture of `tick` shows them.
    pub fn sprites(&self, name: &str, tick: u64, shift: [i32; 3], part: Option<ScreenPart>) -> impl Iterator<Item = Sprite> + '_ {
        let squares = self.units.get(name).into_iter().flat_map(|burning| &burning.particles).filter(move |particle| particle.streak.is_none() && particle.is_out(tick));
        let moved = move |at: [f32; 3]| [0, 1, 2].map(|axis| at[axis] + shift[axis] as f32);
        let squares = squares.map(move |particle| Sprite {
            at: moved(particle.shown(tick)),
            half: ((particle.size + 1) * particle.scale >> 12) as f32,
            page: particle.look.page,
            uv: particle.look.uv,
            colour: particle.colour(),
            part,
            flat: false,
        });
        let wet = self.units.get(name).into_iter().flat_map(move |burning| burning.ripples.shown(tick));
        let spot = self.common.iter().flatten().find_map(|common| look(common, 0, 0));
        let swirl = self.units.get(name).into_iter().flat_map(move |burning| burning.swirl.shown(tick)).filter_map(move |(at, half, colour)| {
            let look = spot?;
            let colour = if look.faint { colour.map(|part| part / 4) } else { colour };
            Some(Sprite { at: moved(at), half, page: look.page, uv: look.uv, colour, part, flat: false })
        });
        squares.chain(swirl).chain(wet.filter_map(move |one| {
            let look = self.water.as_ref()?[one.model].get(one.picture)?;
            let light = if look.faint { one.light / 4 } else { one.light };
            Some(Sprite { at: moved(one.at), half: one.half, page: look.page, uv: look.uv, colour: [light; 3], part, flat: one.flat })
        }))
    }
}

/// Where the bones of an object in sight are.
fn bones_of(assets: &mut SceneAssets, unit: &FrameState, poses: &[ActorPose], id: LiveId) -> Option<Vec<[i32; 3]>> {
    let object = unit.live().get(id).ok().filter(|object| object.visible)?;
    assets.bones_in_world(object, poses.iter().find(|pose| pose.actor == id))
}

/// The Soul Reaver, for what works on its bones. No object of a unit has this id.
const BLADE: LiveId = LiveId { index: u32::MAX - 1, generation: 0 };

pub(super) fn shot_id(bolt: &crate::engine::force::Bolt) -> LiveId {
    LiveId { index: u32::MAX, generation: bolt.number }
}

/// How far up a flame starts as it sways.
fn wave(kind: u8, frame: u64) -> i32 {
    let (turn, high) = match kind {
        1 => (0x80, 20),
        2 => (0x100, 10),
        3 => (0x100, 8),
        4 => (0x100, 4),
        _ => return 0,
    };
    let sway = if kind == 3 { 15 } else { high * 2 };
    let angle = (frame * turn & 0xFFF) as f32 / realm::ONE as f32 * std::f32::consts::TAU;
    (angle.sin() * sway as f32) as i32 + high
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRE: [u8; RECORD] = {
        let mut record = [0; RECORD];
        record[0x00] = 0x30; // size
        record[0x02] = 1; // from the start
        record[0x03] = 1; // goes along
        record[0x04] = 0x10; // spread
        record[0x06] = 1; // bone
        record[0x08] = 0x20; // speed along x
        record[0x0E] = 1; // blue in the spectral realm
        record[0x12] = 1; // rises
        record[0x13] = 0xFF; // its own sprite
        record[0x14] = 0xF0;
        record[0x15] = 0x40;
        record[0x17] = 1; // model
        record[0x1B] = 1; // sprite
        record[0x1C] = 0xFF;
        record[0x1D] = 0xFF; // for ever
        record[0x1E] = 0x10; // life
        record[0x24] = 0xFE; // one every 2 frames
        record[0x26] = 100; // shrinks
        record[0x2F] = 0x10; // from 1.0
        record
    };

    fn put(data: &mut [u8], at: usize, bytes: &[u8]) {
        data[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// An object of two models with three sprites each and these effects.
    fn model(effects: &[[u8; 4]], blend: u8) -> Vec<u8> {
        let mut data = vec![0; 0x400];
        let word = |value: u32| value.to_le_bytes();
        put(&mut data, MODELS, &word(0x60));
        put(&mut data, DATA, &word(0x70));
        put(&mut data, EFFECTS, &[effects.len() as u8, 0]);
        put(&mut data, EFFECTS + 2, &word(0x80));
        put(&mut data, 0x80, &effects.concat());
        put(&mut data, 0x60, &[word(0x100), word(0x100)].concat());
        put(&mut data, 0x110, &word(2));
        put(&mut data, 0x114, &word(0x140));
        put(&mut data, 0x140 + 12 + 8, &word(0x180));
        for index in 0..4u8 {
            put(&mut data, 0x180 + 16 * usize::from(index), &[0, 30 + index, 61, 0x60, 30, 30 + index, blend << 5 | 8, 1, 30, index, 1, 0]);
        }
        data
    }

    fn common() -> Vec<u8> {
        let mut data = model(&[], 1);
        put(&mut data, 0x70, &0x200u32.to_le_bytes());
        put(&mut data, 0x200 + RECORD, &FIRE);
        data
    }

    fn throws(works: Vec<Work>) -> Vec<Emitter> {
        let emitter = |work| match work {
            Work::Throws(emitter) => Some(emitter),
            _ => None,
        };
        works.into_iter().filter_map(emitter).collect()
    }

    fn emitters(data: &[u8], common: &[u8]) -> Vec<Emitter> {
        throws(works(data, common))
    }

    fn burner(emitters: Vec<Emitter>, at: [i32; 3]) -> (LiveId, Burner) {
        let id = LiveId { index: 0, generation: 1 };
        (id, Burner { id, works: emitters.into_iter().map(Work::Throws).collect(), bones: vec![[0; 3], at], haze: 0 })
    }

    #[test]
    fn an_object_names_its_emitters_in_the_shared_table() {
        let fire = &emitters(&model(&[[TABLE, 1, 0, 0]], 1), &common())[0];
        assert_eq!((fire.source, fire.bone, fire.size, fire.life, fire.count, fire.lasts), (Source::Bone, 1, 0x30, 0x10, -2, None));
        assert_eq!((fire.speed, fire.gain, fire.scale, fire.shrink), ([0x20, 0, 0], [0, 0, 1], ONE, 100));
        // Sprite 1 comes two records after the picture of the second face.
        assert_eq!(fire.look, Look { page: 61, uv: [0, 2, 30, 32], faint: false });
        assert!(emitters(&model(&[[TABLE, 1, 0, 0]], 2), &common())[0].look.faint);
        // The object names another bone and an end.
        let other = &emitters(&model(&[[TABLE, 1, 3, 9]], 1), &common())[0];
        assert_eq!((other.bone, other.lasts), (3, Some(9)));
        // One that waits for a script, and an effect that is not an emitter.
        assert!(emitters(&model(&[[TABLE, 0, 0, 0], [6, 1, 0, 0]], 1), &common()).is_empty());
        assert_eq!(emitters(&model(&[[TORCH, 5, 0, 0]], 1), &common()).len(), 3);
    }

    #[test]
    fn a_flame_keeps_burning_and_dies_with_its_object() {
        let mut flames = Flames::default();
        let (_, fire) = burner(emitters(&model(&[[TABLE, 1, 0, 0]], 1), &common()), [1000, 0, 500]);
        flames.advance("a", 100, 0, std::slice::from_ref(&fire));
        for frame in 101..200 {
            flames.advance("a", frame, 0, std::slice::from_ref(&fire));
            let alive = flames.units["a"].particles.len();
            assert!((1..=16).contains(&alive), "{alive} at {frame}");
        }
        let sprites: Vec<_> = flames.sprites("a", 399, [0, 0, 7], None).collect();
        assert!(sprites.iter().all(|sprite| (sprite.at[0] - 1000.0).abs() < 60.0 && (490.0..=650.0).contains(&sprite.at[2])));
        assert!(sprites.iter().all(|sprite| sprite.colour[0] >= sprite.colour[1] && sprite.colour[2] == 0 && sprite.half <= 49.0));
        for frame in 200..216 {
            flames.advance("a", frame, 0, &[]);
        }
        assert!(flames.units["a"].particles.is_empty());
        // In the spectral realm it burns blue.
        flames.advance("a", 300, ONE, std::slice::from_ref(&fire));
        assert!(flames.sprites("a", 600, [0; 3], None).all(|sprite| sprite.colour[0] == 0 && sprite.colour[2] > 0));
    }

    #[test]
    fn a_transparent_body_burns_with_less_light() {
        let light = |haze: i32| {
            let mut flames = Flames::default();
            let (_, mut fire) = burner(emitters(&model(&[[TABLE, 1, 0, 0]], 1), &common()), [1000, 0, 500]);
            fire.haze = haze;
            flames.advance("a", 100, 0, std::slice::from_ref(&fire));
            flames.sprites("a", 200, [0; 3], None).map(|sprite| u32::from(sprite.colour[0])).max().expect("a flame")
        };
        let [whole, half, none] = [0, ONE / 2, ONE].map(light);
        // Its colour is halved, and it is halfway to its last one.
        assert!(whole > 0 && none == 0 && half < whole / 2, "{whole} {half} {none}");
    }

    #[test]
    fn blood_goes_the_way_of_the_blow_and_falls() {
        let mut flames = Flames::default();
        let mut spilt = Vec::new();
        flames.spill(&common(), [100, 0, 500], [1280, 0, 0], 0x20, Blood::Red, &mut spilt);
        let along: Vec<_> = spilt.iter().map(|drop| drop.speed[0]).collect();
        assert_eq!(along.len(), 0x20);
        // The first takes a quarter of the blow's speed, the last almost none.
        assert!((316..=323).contains(&along[0]) && (6..=13).contains(&along[31]), "{along:?}");
        assert!(spilt.iter().all(|drop| (-4..=3).contains(&drop.speed[1]) && drop.colours == [[0xD0, 0, 0x18], [0; 3]]));
        let mut drop = spilt[31];
        for _ in 0..15 {
            assert!(drop.step(None));
        }
        assert!(drop.at[2] < 500 - 2 * 60 && !drop.step(None));
        spilt.clear();
        flames.spill(&common(), [0; 3], [0; 3], 0x20, Blood::Dry, &mut spilt);
        assert!(spilt.is_empty());
    }

    #[test]
    fn what_goes_through_draws_a_burst_and_then_it_runs() {
        let mut flames = Flames::default();
        let mut spilt = Vec::new();
        flames.burst_out(&common(), [0; 3], [640, 0, 0], &mut spilt);
        assert_eq!((spilt.len(), spilt[0].life, spilt[0].colours[0]), (63, 22, [0xFF, 0, 0x18]));
        assert!((3..=18).contains(&spilt[0].speed[0]) && (623..=638).contains(&spilt[62].speed[0]));
        assert!(spilt.iter().all(|drop| (-7..=8).contains(&drop.speed[2])));
        let look = look(&common(), 0, 1).expect("a drop");
        let (_, body) = burner(vec![running_blood(look, 1)], [1000, 0, 500]);
        flames.advance("a", 0, 0, std::slice::from_ref(&body));
        flames.advance("a", 1, 0, std::slice::from_ref(&body));
        let drops = &flames.units["a"].particles;
        assert!(drops.len() >= 10 && drops.iter().all(|drop| (drop.was[0] - 1000).abs() <= 30), "{}", drops.len());
        assert!(!Work::Throws(running_blood(look, 1)).works(0x50));
    }

    #[test]
    fn a_streak_is_a_line_that_goes_to_its_bone() {
        let mut lines = FIRE;
        (lines[0x03], lines[0x07], lines[0x1B], lines[0x24]) = (3, 1, 9, 2);
        (lines[0x04], lines[0x05], lines[0x12]) = (0, 8, 0);
        let mut common = common();
        let table = word(&common, word(&common, DATA).unwrap()).unwrap();
        put(&mut common, table + RECORD, &lines);
        let streaks = emitters(&model(&[[TABLE, 1, 0, 0]], 1), &common);
        assert_eq!((streaks[0].source, streaks[0].shrink), (Source::Streak(1), 0), "its sprite does not matter");
        let mut flames = Flames::default();
        let (_, burner) = burner(streaks, [1000, 0, 500]);
        flames.advance("a", 100, 0, &[burner]);
        assert_eq!(flames.sprites("a", 200, [0; 3], None).count(), 0);
        for particle in &flames.units["a"].particles {
            let way = particle.streak.unwrap();
            assert_eq!(way, particle.speed);
            let left = [0, 1, 2].map(|axis| [1000, 0, 500][axis] - particle.at[axis] - way[axis] * particle.life);
            assert!(left.iter().all(|left| left.abs() < 16), "{left:?}");
        }
        let beams: Vec<_> = flames.beams("a", 201, [5, 0, 0], None).collect();
        let (first, colours) = (flames.units["a"].particles[0], [[0xF0, 0x40, 0], [0; 3]]);
        let ends = [first.at, [0, 1, 2].map(|axis| first.at[axis] + first.speed[axis])].map(|[x, y, z]| [x + 5, y, z].map(|side| side as f32));
        assert_eq!((beams.len(), beams[0].shape), (flames.units["a"].particles.len() - 1, Shape::Line { ends, colours }));
    }

    #[test]
    fn those_of_one_frame_come_out_one_after_another() {
        let mut fire = emitters(&model(&[[TABLE, 1, 0, 0]], 1), &common());
        fire[0].count = 4;
        let (_, burner) = burner(fire, [1000, 0, 500]);
        let mut flames = Flames::default();
        flames.units.entry("a".into()).or_default().frame = 99;
        flames.advance("a", 100, 0, &[burner]);
        let seen = |flames: &Flames, tick| flames.sprites("a", tick, [0; 3], None).count();
        assert_eq!([200, 201].map(|tick| seen(&flames, tick)), [0, 1], "not before its bone is there");
        flames.advance("a", 101, 0, &[]);
        assert_eq!([202, 203].map(|tick| seen(&flames, tick)), [3, 4]);
    }

    #[test]
    fn what_is_on_the_soul_reaver_waits_for_it_and_burns_in_its_colour() {
        let mut common = common();
        let table = word(&common, word(&common, DATA).unwrap()).unwrap();
        let mut carried = FIRE;
        (carried[0x0E], carried[0x1F]) = (2, 1);
        put(&mut common, table + RECORD, &carried);
        let effect = [TABLE, 1, 0, 0];
        assert!(emitters(&model(&[effect], 1), &common).is_empty(), "not on the object itself");
        assert!(spells::on_carried(&common, effect));
        let thrown = |fire: bool| throws(works_of(&model(&[], 1), &common, effect, true).into_iter().map(|work| if fire { work.in_fire() } else { work }).collect()).remove(0).colours[0];
        assert_eq!((thrown(false), thrown(true)), ([0xF0, 0x40, 0], [0, 0x40, 0xF0]));
    }

    #[test]
    fn what_a_clip_starts_ends_by_itself() {
        let mut waits = FIRE;
        waits[0x02] = 0;
        let mut common = common();
        let table = word(&common, word(&common, DATA).unwrap()).unwrap();
        put(&mut common, table + RECORD, &waits);
        let data = model(&[[TABLE, 1, 0, 0]], 0x20);
        assert!(emitters(&data, &common).is_empty(), "it waits to be asked");
        assert_eq!((listed(&data, 0), listed(&data, 1)), (Some([TABLE, 1, 0, 0]), None));
        let mut asked = throws(works_of(&data, &common, [TABLE, 1, 1, 3], true));
        assert_eq!(asked[0].lasts, Some(3));
        asked[0].count = 2;
        let mut flames = Flames::default();
        let (id, burner) = burner(Vec::new(), [0; 3]);
        let burners = [burner];
        flames.advance("a", 100, 0, &burners);
        flames.units.get_mut("a").unwrap().started = vec![(id, Work::Throws(asked[0].clone()), 0)];
        let mut thrown = |frame, seen: bool| {
            flames.advance("a", frame, 0, if seen { &burners } else { &[] });
            (flames.units["a"].particles.len(), flames.units["a"].started.len())
        };
        assert_eq!(thrown(101, true), (2, 1));
        assert_eq!(thrown(102, false), (2, 1), "hidden, it throws nothing");
        assert_eq!(thrown(103, true), (4, 0), "and its time goes on");
        assert_eq!(thrown(104, true), (4, 0));
    }

    #[test]
    fn a_torch_takes_its_flame_along_and_a_swing_makes_it_smaller() {
        let list = emitters(&model(&[[TORCH, 1, 0, 0]], 1), &common());
        let core = |flames: &Flames, life| {
            let burning = flames.units["a"].particles.iter().copied();
            burning.into_iter().find(|particle| particle.rides.is_some() && particle.life == life).expect("a flame")
        };
        let mut flames = Flames::default();
        flames.advance("a", 100, 0, &[burner(list.clone(), [0; 3]).1]);
        let before = core(&flames, 10);
        flames.advance("a", 101, 0, &[burner(list.clone(), [20, 0, 0]).1]);
        let slow = core(&flames, 9);
        assert!((15..=19).contains(&(slow.at[0] - before.at[0] - slow.speed[0])), "it lags");
        flames.advance("a", 102, 0, &[burner(list, [400, 0, 0]).1]);
        let swung = core(&flames, 8);
        assert_eq!((slow.scale - swung.scale, swung.gain[2]), (100 + 380 * 0x6E / 0x80 * 3 / 2, 0));
    }
}

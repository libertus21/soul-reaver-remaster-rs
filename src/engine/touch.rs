//! What Raziel's blows touch, and what a script breaks (`docs/notes/struck-things.md`).

use std::path::Path;
use std::sync::Arc;

use crate::engine::live::LiveId;
use crate::engine::movers::Shape;
use crate::engine::shatter::Splinters;
use crate::object;
use crate::pose;
use crate::sra::{PlaybackLoop, SraAnimation};

/// How an object can be touched and broken.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Touch {
    /// Its spheres that do not strike, in the resting model: middle and radius.
    pub spheres: Vec<([i32; 3], i32)>,
    /// Those that Raziel cannot go through.
    pub rounds: Vec<([i32; 3], i32)>,
    /// What it is solid with.
    pub shape: Shape,
    /// It is solid with a box.
    pub boxed: bool,
    /// The same along each of its clips, when it has clips.
    pub moves: Arc<[MovingShape]>,
    /// It stands there for Raziel, as it was last put: place, turn and clip time.
    pub stands: Option<Standing>,
    /// Who stands on it goes with the bone under his feet.
    pub takes_along: bool,
    pub splinters: Option<Splinters>,
    /// The effects of its list that break it in pieces.
    pub breaks: Vec<u8>,
    /// It goes to pieces even when a script only takes it away.
    pub fragile: bool,
    /// The glyph of fire burns it: an egg.
    pub burns: bool,
}

/// Where a fixed object stands, how it is turned, and the time in its clip.
pub type Standing = ([i32; 3], [i16; 3], Option<(usize, u64)>);

/// What an object is solid with along one of its clips: a shape for each key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovingShape {
    keys: Vec<Shape>,
    /// The time units from one key to the next.
    units: u64,
}

impl MovingShape {
    /// The time a clip that has run so long is at.
    pub fn time(&self, ran: u64, looping: bool) -> u64 {
        let keys = self.keys.len() as u64;
        if looping { ran % (keys * self.units) } else { ran.min((keys - 1) * self.units) }
    }

    /// Its shape at that time, between two keys as its picture is.
    pub fn at(&self, time: u64) -> Shape {
        let (key, part) = ((time / self.units) as usize, (time % self.units) as i64);
        let (here, next) = (&self.keys[key % self.keys.len()], &self.keys[(key + 1) % self.keys.len()]);
        if part == 0 {
            return here.clone();
        }
        let between = |a: i32, b: i32| a + (i64::from(b - a) * part / self.units as i64) as i32;
        let faces = here.iter().zip(next.iter());
        faces.map(|(a, b)| [0, 1, 2].map(|corner| [0, 1, 2].map(|axis| between(a[corner][axis], b[corner][axis])))).collect()
    }
}

/// Header flag of an object that takes along who stands on it.
const TAKES_ALONG: u32 = 0x400;

impl Touch {
    /// Its shape at that time of a clip, or at rest.
    pub fn shape_at(&self, time: Option<(usize, u64)>) -> Shape {
        time.map_or_else(|| self.shape.clone(), |(clip, time)| self.moves[clip].at(time))
    }
}

/// The most keys that are read of a clip.
const MOST_KEYS: usize = 1024;

/// The solid shape of the container `bytes` along the clips of its own `.SRA`.
pub fn moving_shape(dat: &Path, bytes: &[u8], model: &object::ObjectModel) -> Vec<MovingShape> {
    let file = dat.with_file_name("OBJECT").join(format!("{}.SRA", model.name.to_uppercase()));
    let read = std::fs::read(&file).ok().and_then(|sra| SraAnimation::load_beside(&file, sra, model.bones.len()).ok());
    let Some(animation) = read.map(|animation| animation.with_rest(model)) else { return Vec::new() };
    (0..animation.clip_count())
        .map_while(|clip| {
            let units = u64::try_from(animation.divisor_of(clip).ok()?).ok().filter(|&units| units > 0)?;
            let count = animation.frame_count_of(clip).ok().filter(|count| (1..=MOST_KEYS).contains(count))?;
            let shape = |key: usize| {
                let poses = animation.poses_at_time(clip, key as u64 * units, PlaybackLoop::Once).ok()?;
                Some(Shape::from(object::posed_solid_triangles(bytes, &poses)))
            };
            Some(MovingShape { keys: (0..count).map(shape).collect::<Option<_>>()?, units })
        })
        .collect()
}

/// What was struck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Struck {
    Object(LiveId),
    /// A terrain group, by its place among the groups.
    Group(usize),
}

/// The flag of an object header behind [`Touch::fragile`].
const FRAGILE: u32 = 0x8000;
/// Its tuning, and the mark of a physical one, whose tuning says other things.
const TUNING: usize = 0x1C;
const PHYSICAL: u16 = 0xB00B;
/// The flag at `+6` of a physical one that is behind [`Touch::burns`].
const BURNS: u16 = 0x4000;
/// The bit of the first byte of a tuning for pieces that the floor does not stop.
const FLIES_ON: u8 = 2;
/// A record that lasts longer than this many frames is not one.
const LONGEST: u64 = 600;

impl Touch {
    /// Of the container `bytes` of an object.
    pub fn of(bytes: &[u8], model: &object::ObjectModel) -> Self {
        let all = object::spheres(bytes);
        let place = |sphere: &object::Sphere| {
            let bone = object::bone_rest_position(model, sphere.bone)?;
            Some(([0, 1, 2].map(|axis| bone[axis] + sphere.centre[axis]), sphere.radius))
        };
        let spheres = all.iter().filter(|sphere| sphere.id != object::STRIKES).filter_map(place);
        let rounds = all.iter().filter(|sphere| sphere.stops && !matches!(sphere.id, object::STRIKES | object::BODY_SPHERE)).filter_map(place).collect();
        let splinters = object::object_view(bytes).and_then(|(data, _)| splinters(data));
        Self { moves: Arc::new([]), stands: None, takes_along: object::header_flags(bytes) & TAKES_ALONG != 0, spheres: spheres.collect(), rounds, boxed: object::has_solid_box(bytes), shape: object::solid_triangles(bytes).into(), splinters, breaks: object::object_view(bytes).map(|(data, _)| crate::engine::flames::breaking(data)).unwrap_or_default(), fragile: object::header_flags(bytes) & FRAGILE != 0, burns: object::object_view(bytes).is_some_and(|(data, _)| burns(data) == Some(true)) }
    }

    /// Whether one of `hands` touches it where it is.
    pub fn meets(&self, at: [i32; 3], rotation: [i16; 3], hands: &[([i32; 3], i32)]) -> bool {
        let turn = pose::placed_turn(rotation);
        self.spheres.iter().any(|&(centre, radius)| {
            let centre = [0, 1, 2].map(|row| at[row] + (0..3).map(|axis| turn[row][axis] * centre[axis] as f32).sum::<f32>().round() as i32);
            hands.iter().any(|&(hand, reach)| {
                let gap: i64 = (0..3).map(|axis| i64::from(hand[axis] - centre[axis]).pow(2)).sum();
                gap <= i64::from(reach + radius).pow(2)
            })
        })
    }
}

fn burns(data: &[u8]) -> Option<bool> {
    let tuning = u32::from_le_bytes(data.get(TUNING..TUNING + 4)?.try_into().ok()?) as usize;
    let word = |at: usize| Some(u16::from_le_bytes(data.get(tuning + at..tuning + at + 2)?.try_into().ok()?));
    Some(tuning != 0 && word(4)? == PHYSICAL && word(6)? & BURNS != 0)
}

/// The way an object breaks: the second word of its tuning.
fn splinters(data: &[u8]) -> Option<Splinters> {
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize);
    let tuning = word(TUNING).filter(|&at| at != 0)?;
    let mark = data.get(tuning + 4..tuning + 6)?;
    if u16::from_le_bytes([mark[0], mark[1]]) == PHYSICAL {
        return None;
    }
    let at = word(tuning + 4).filter(|&at| at != 0)?;
    let found = Splinters::read(data, at).filter(|splinters| (1..=LONGEST).contains(&splinters.life))?;
    // The tuning can also say that the floor does not stop them.
    Some(Splinters { lands: found.lands && data[tuning] & FLIES_ON == 0, ..found })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_touches_a_turned_sphere() {
        let bell = Touch { spheres: vec![([1000, 0, 0], 200)], ..Touch::default() };
        let hand = |at| [(at, 50)];
        assert!(bell.meets([0, 0, 500], [0; 3], &hand([760, 0, 500])));
        assert!(!bell.meets([0, 0, 500], [0; 3], &hand([740, 0, 500])));
        assert!(bell.meets([0, 0, 500], [0, 0, 1024], &hand([0, 1000, 500])), "a quarter turn");
        assert!(!bell.meets([0, 0, 500], [0, 0, 1024], &[]));
    }

    #[test]
    fn the_tuning_says_how_it_breaks_unless_it_is_physical() {
        let mut data = vec![0u8; 0x80];
        data[0x1C] = 0x40;
        data[0x40] = 2;
        data[0x44] = 0x48;
        for (field, value) in [(4, 45), (6, 10), (8, 4), (0xA, 30), (0xC, 30), (0xE, 1000), (0x10, 7), (0x12, -9i16)] {
            data[0x48 + field..0x4A + field].copy_from_slice(&value.to_le_bytes());
        }
        let found = splinters(&data).expect("pieces");
        assert_eq!((found.speed, found.rise, found.spread, found.scatter, found.life, found.turn, found.fall), (45, 10, 4, 30, 30, 7, -9));
        assert!(!found.lands, "its tuning begins with 2");
        data[0x40] = 1;
        assert!(splinters(&data).expect("pieces").lands);
        data[0x44..0x46].copy_from_slice(&PHYSICAL.to_le_bytes());
        assert_eq!(splinters(&data), None);
        data[0x1C] = 0;
        assert_eq!(splinters(&data), None);
    }
    #[test]
    fn a_shape_along_a_clip_is_between_its_keys_and_comes_round() {
        let key = |z: i32| Shape::from(vec![[[0, 0, z], [100, 0, z], [0, 100, z]]]);
        let moves = MovingShape { keys: vec![key(0), key(100)], units: 100 };
        let height = |ran, looping| moves.at(moves.time(ran, looping))[0][0][2];
        assert_eq!([0, 50, 100, 150, 200].map(|ran| height(ran, true)), [0, 50, 100, 50, 0]);
        assert_eq!([0, 50, 100, 150, 900].map(|ran| height(ran, false)), [0, 50, 100, 100, 100]);
    }
}

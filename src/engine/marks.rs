//! What blows and fire leave on the skin of a monster
//! (`docs/notes/particles.md` §16). Only the picture knows them.

use crate::engine::scene::MeshData;
use crate::engine::spells::Place;

/// How far a blow colours the skin around it, and how near a blow is the same one.
const BLOW: f32 = 100.0;
const SAME: f32 = 50.0;
/// Farther than this from the skin, a blow counts where the skin is nearest.
const APART: i32 = 0x33;
/// How far the fire takes from the skin, of 256, and its mark.
const BURN: i32 = 600;
const BURNT: f32 = 2400.0;
const BURNT_TO: f32 = 128.0 / 255.0;
const BURNT_LEAST: f32 = 64.0 / 255.0;
/// How dark a frame in flames makes the skin, and how light one that heals.
const DARKENS: u8 = 2;
const HEALS: u8 = 8;
const HEALED: f32 = 0.999_99;
/// How high over his feet Melchiah is wounded, and how far for each wound.
const GASH_UP: i32 = 0x280;
const GASH: i32 = 200;

/// A place on the skin whose colour goes over to another, less with the distance.
/// It is on the model at rest, so it moves with the skin.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mark {
    pub at: [f32; 3],
    pub reach: f32,
    pub colour: [f32; 3],
    pub strength: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    None,
    Blow,
    Burn,
}

/// The colour of one corner of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tone {
    colour: [u8; 3],
    heals: bool,
}

const CLEAN: Tone = Tone { colour: [0xFF; 3], heals: false };

impl Tone {
    /// `strength` of 256 of a mark that reaches `reach`, this far from it.
    fn marked(self, colour: [u8; 3], away: i32, reach: i32, strength: i32) -> Self {
        if away >= reach {
            return self;
        }
        let much = ((reach - away) * strength * 2 / reach).min(0x100);
        Self { colour: colour.map(|part| !((0xFF - i32::from(part)) * much >> 8) as u8), heals: true }
    }

    fn burnt(away: i32) -> Self {
        let left = if away < BURN { ((away << 12) / BURN >> 4).min(0xFE) } else { 0xFE };
        Self { colour: [left as u8; 3], heals: true }
    }
}

/// The corners of a monster's model as it stands.
#[derive(Debug, Clone, Default)]
pub struct Body {
    pub bones: Vec<Place>,
    /// The first and the last corner of each bone.
    pub parts: Vec<Option<(usize, usize)>>,
    /// Each corner from its bone, and on the model at rest.
    pub corners: Vec<[i32; 3]>,
    pub rest: Vec<[f32; 3]>,
}

impl Body {
    /// How far a corner is from a point, by the largest side in the space of its bone.
    fn away(&self, corner: usize, bone: usize, point: [i32; 3]) -> i32 {
        let place = &self.bones[bone];
        let gap = [0, 1, 2].map(|axis| (point[axis] - place.at[axis]) as f32);
        let from_bone = [0, 1, 2].map(|axis| (0..3).map(|row| place.turn[row][axis] * gap[row]).sum::<f32>().round() as i32);
        (0..3).map(|axis| (self.corners[corner][axis] - from_bone[axis]).abs()).max().unwrap_or(0)
    }

    /// Every corner with its bone. The original leaves out the first bone.
    fn all(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let parts = self.parts.iter().enumerate().take(self.bones.len()).skip(1);
        parts.filter_map(|(bone, part)| part.map(|(first, last)| (bone, first, last.min(self.corners.len().saturating_sub(1)))))
            .flat_map(|(bone, first, last)| (first..=last).map(move |corner| (corner, bone)))
    }

    /// The corner nearest to a point, its bone, and how far it is.
    fn nearest(&self, point: [i32; 3]) -> Option<(usize, usize, i32)> {
        self.all().map(|(corner, bone)| (corner, bone, self.away(corner, bone, point))).min_by_key(|&(.., away)| away)
    }

    /// How far the first corner of the model is.
    fn first(&self, point: [i32; 3]) -> Option<i32> {
        self.all().find(|(corner, _)| *corner == 0).map(|(corner, bone)| self.away(corner, bone, point))
    }

    /// Where a blow or a fire at `point` shows its light: on the nearest skin when
    /// it is far from it.
    pub fn struck(&self, point: [i32; 3], burns: bool) -> [i32; 3] {
        let far = if burns { BURN / 2 + 1 } else { APART };
        self.nearest(point).filter(|&(.., away)| away >= far).map_or(point, |(corner, bone, _)| self.in_world(corner, bone))
    }

    fn in_world(&self, corner: usize, bone: usize) -> [i32; 3] {
        self.bones[bone].point(self.corners[corner].map(|side| side as f32)).map(|side| side.round() as i32)
    }
}

/// The marks of one monster.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    marks: [Mark; 4],
    kinds: [Kind; 4],
    count: usize,
    last: usize,
    gashes: i32,
    /// The colour of the model's first corner, which the whole body takes, and
    /// that of the last corner struck, by which the marks heal.
    first: Tone,
    struck: Tone,
    /// The health that it had lost in the last frame.
    lost: i64,
}

impl Default for Skin {
    fn default() -> Self {
        Self { marks: Default::default(), kinds: Default::default(), count: 0, last: 0, gashes: 0, first: CLEAN, struck: CLEAN, lost: 0 }
    }
}

impl Skin {
    /// A blow lands at `point`, and `lost` of 256 of the health is gone.
    pub fn blow(&mut self, body: &Body, point: [i32; 3], lost: i32, colour: [u8; 3]) {
        let Some((corner, bone, mut away)) = body.nearest(point) else { return };
        let mut points = vec![point];
        if away >= APART {
            points.push(body.in_world(corner, bone));
            away = 0;
        }
        let reach = BLOW as i32;
        for point in points {
            self.first = body.first(point).map_or(self.first, |away| self.first.marked(colour, away, reach, lost));
        }
        self.struck = self.struck.marked(colour, away, reach, lost);
        let Some(&at) = body.rest.get(corner) else { return };
        let gap = |mark: &Mark| (0..3).map(|axis| (mark.at[axis] - at[axis]).abs()).fold(0.0, f32::max);
        // They fill from the second on, so the newest is not found until there are four.
        let known = (0..self.count).filter(|&slot| self.kinds[slot] == Kind::Blow).map(|slot| (slot, gap(&self.marks[slot])));
        let known = known.min_by(|(_, one), (_, other)| one.total_cmp(other)).filter(|(_, gap)| *gap < SAME);
        let strength = lost as f32 / 256.0 * 2.0;
        match known {
            Some((slot, _)) => (self.marks[slot].colour, self.marks[slot].strength) = (parts(colour), strength),
            None => self.put(Mark { at, reach: BLOW, colour: parts(colour), strength }),
        }
    }

    /// How many wounds of Melchiah it shows.
    pub fn gashes(&self) -> i32 {
        self.gashes
    }

    /// Melchiah, who stands at `feet`, has this many wounds.
    pub fn gash(&mut self, body: &Body, feet: [i32; 3], wounds: i32, colour: [u8; 3]) {
        self.gashes = wounds;
        let (point, reach) = ([feet[0], feet[1], feet[2] + GASH_UP], wounds * GASH);
        let Some((corner, _, away)) = body.nearest(point) else { return };
        self.first = body.first(point).map_or(self.first, |away| self.first.marked(colour, away, reach, 0x100));
        self.struck = self.struck.marked(colour, away, reach, 0x100);
        if let Some(&at) = body.rest.get(corner) {
            self.put(Mark { at, reach: reach as f32, colour: parts(colour), strength: 2.0 });
        }
    }

    /// A new mark takes the place of the oldest, but not of a burn.
    fn put(&mut self, mark: Mark) {
        self.last = (self.last + 1) % 4;
        if self.kinds[self.last] == Kind::Burn {
            self.last = (self.last + 1) % 4;
        }
        (self.marks[self.last], self.kinds[self.last]) = (mark, Kind::Blow);
        self.count = (self.count + 1).min(4);
    }

    /// Fire reaches it at `point`.
    pub fn burn(&mut self, body: &Body, point: [i32; 3]) {
        let Some((corner, bone, away)) = body.nearest(point) else { return };
        let (point, away) = if away > BURN / 2 { (body.in_world(corner, bone), 0) } else { (point, away) };
        self.first = body.first(point).map_or(self.first, Tone::burnt);
        self.struck = Tone::burnt(away);
        let Some(&at) = body.rest.get(corner) else { return };
        let known = (0..self.count).find(|&slot| self.kinds[slot] == Kind::Burn);
        let slot = known.unwrap_or(self.last);
        let colour = known.map_or([BURNT_TO; 3], |slot| self.marks[slot].colour.map(|part| (part / 2.0).max(BURNT_LEAST)));
        (self.marks[slot], self.kinds[slot]) = (Mark { at, reach: BURNT, colour, strength: 1.0 }, Kind::Burn);
        if self.last == slot {
            self.last = (self.last + 1) % 4;
        }
        self.count = (self.count + 1).min(4);
    }

    /// A frame in flames.
    pub fn darken(&mut self) {
        for tone in [&mut self.first, &mut self.struck] {
            tone.colour = tone.colour.map(|part| part.checked_sub(DARKENS).unwrap_or(part));
            tone.heals = false;
        }
        for mark in &mut self.marks {
            mark.colour = mark.colour.map(|part| (part - f32::from(DARKENS) / 255.0).max(0.0));
        }
    }

    /// The health it has lost now, of `most`. What comes back takes the marks off.
    /// Returns whether any may be left.
    pub fn heal(&mut self, lost: i64, most: i64, colour: [u8; 3]) -> bool {
        let gains = lost < std::mem::replace(&mut self.lost, lost);
        if lost <= 0 || most <= 0 {
            return false;
        }
        let [r, g, b] = self.struck.colour;
        let (least, to) = if r < g && r < b {
            (r, colour[0])
        } else if r >= g && g < b {
            (g, colour[1])
        } else {
            (b, colour[2])
        };
        let share = (lost.min(most) * 0x100 / most) as i32;
        if gains && self.struck.heals && i32::from(least) < (0xFF - i32::from(to)) * (0x100 - share) >> 8 {
            self.lighten();
        }
        true
    }

    fn lighten(&mut self) {
        for slot in (0..4).filter(|&slot| self.kinds[slot] != Kind::None).collect::<Vec<_>>() {
            let mark = &mut self.marks[slot];
            mark.colour = mark.colour.map(|part| (part + f32::from(HEALS) / 255.0).min(1.0));
            if mark.colour.iter().all(|part| *part > HEALED) {
                self.kinds[slot] = Kind::None;
                self.count = self.count.saturating_sub(1);
            }
        }
        for tone in [&mut self.first, &mut self.struck].into_iter().filter(|tone| tone.heals) {
            tone.colour = tone.colour.map(|part| part.saturating_add(HEALS));
            tone.heals = tone.colour != [0xFF; 3];
        }
    }

    /// Put them on the model, whose corners at rest are `rest`.
    pub fn show(&self, mesh: &mut MeshData, rest: &[[f32; 3]]) {
        // The original takes a colour of 0 for one that is not there.
        let whole = if self.first.colour == [0; 3] && !self.first.heals { [0xFF; 3] } else { self.first.colour };
        for colour in &mut mesh.colors {
            *colour = [0, 1, 2].map(|part| (u16::from(colour[part]) * u16::from(whole[part]) / 0xFF) as u8);
        }
        if rest.len() == mesh.positions.len() {
            mesh.rest = rest.to_vec();
            mesh.marks = self.marks.iter().copied().filter(|mark| mark.strength > 0.0 && mark.reach > 0.0).collect();
        }
    }
}

fn parts(colour: [u8; 3]) -> [f32; 3] {
    colour.map(|part| f32::from(part) / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [0xFF, 0, 0];

    /// A bone that stands 1000 to the right and has turned a quarter, with a
    /// column of corners each 40 up.
    fn body() -> Body {
        Body {
            bones: vec![Place { at: [0; 3], turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] }, Place { at: [1000, 0, 0], turn: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]] }],
            parts: vec![None, Some((0, 9))],
            corners: (0..10).map(|step| [10, 0, step * 40]).collect(),
            rest: (0..10).map(|step| [10.0, 0.0, 500.0 + step as f32 * 40.0]).collect(),
        }
    }

    fn mesh() -> MeshData {
        MeshData { positions: vec![[0.0; 3]; 10], colors: vec![[200, 100, 50]; 10], ..MeshData::default() }
    }

    fn shown(skin: &Skin) -> MeshData {
        let mut mesh = mesh();
        skin.show(&mut mesh, &body().rest);
        mesh
    }

    #[test]
    fn a_blow_marks_the_nearest_skin_by_the_health_that_is_gone() {
        let mut skin = Skin::default();
        // In the world the column stands at (1000, 10).
        skin.blow(&body(), [1000, 40, 205], 0x40, RED);
        let marks = shown(&skin).marks;
        assert_eq!(marks, [Mark { at: [10.0, 0.0, 700.0], reach: 100.0, colour: [1.0, 0.0, 0.0], strength: 0.5 }]);
        assert_eq!(shown(&skin).colors, mesh().colors, "the first corner is far away");
        skin.blow(&body(), [1000, 10, 245], 0x80, RED);
        assert_eq!(shown(&skin).marks.len(), 2, "the second does not find the first");
        skin.blow(&body(), [1000, 10, 205], 0xC0, RED);
        assert_eq!(shown(&skin).marks.iter().map(|mark| mark.strength).collect::<Vec<_>>(), [1.5, 1.0], "but the third does");
        skin.blow(&body(), [1000, 900, 0], 0x100, RED);
        assert_eq!(shown(&skin).marks.len(), 3);
        assert_eq!(shown(&skin).colors[3], [200, 0, 0], "the first corner is struck");
        for height in [360, 280, 100] {
            skin.blow(&body(), [1000, 10, height], 0x100, RED);
        }
        assert_eq!(shown(&skin).marks.len(), 4, "never more");
    }

    #[test]
    fn the_light_of_a_blow_goes_to_the_nearest_skin() {
        let body = body();
        assert_eq!(body.struck([1000, 60, 0], false), [1000, 60, 0], "50 away it stays");
        assert_eq!(body.struck([1000, 61, 0], false), [1000, 10, 0]);
        assert_eq!(body.struck([1000, 310, 0], true), [1000, 310, 0], "a fire goes 300");
        assert_eq!(body.struck([1000, 311, 0], true), [1000, 10, 0]);
    }

    #[test]
    fn the_marks_go_as_it_heals() {
        let mut skin = Skin::default();
        skin.blow(&body(), [1000, 10, 200], 0x80, RED);
        assert!(skin.heal(500, 1000, RED));
        let before = skin.clone();
        assert!(skin.heal(500, 1000, RED));
        assert_eq!(skin, before, "nothing comes back");
        assert!(skin.heal(400, 1000, RED));
        assert!(skin.marks[1].colour[1] > 0.03, "{:?}", skin.marks);
        for lost in (1..400).rev() {
            assert!(skin.heal(lost, 1000, RED));
        }
        assert!(skin.marks[1].colour[1] > 0.95);
        assert!(!skin.heal(0, 1000, RED), "none are left");
    }

    #[test]
    fn each_gate_wounds_melchiah_more() {
        let mut skin = Skin::default();
        skin.gash(&body(), [1000, 10, -600], 1, RED);
        assert_eq!(shown(&skin).marks, [Mark { at: [10.0, 0.0, 540.0], reach: 200.0, colour: [1.0, 0.0, 0.0], strength: 2.0 }]);
        assert_eq!(shown(&skin).colors[0], [200, 0, 0], "40 of 200 away, twice as strong");
        skin.gash(&body(), [1000, 10, -600], 2, RED);
        assert_eq!((skin.gashes(), shown(&skin).marks[1].reach), (2, 400.0));
    }

    #[test]
    fn fire_burns_it_black() {
        let mut skin = Skin::default();
        skin.burn(&body(), [1000, 10, 150]);
        let shown_at = |skin: &Skin| shown(skin).colors[0];
        assert_eq!(skin.kinds[0], Kind::Burn);
        assert_eq!((skin.marks[0].reach, skin.marks[0].strength), (2400.0, 1.0));
        assert_eq!(shown_at(&skin), [50, 25, 12], "150 of 600 from the first corner");
        for _ in 0..20 {
            skin.darken();
        }
        assert!(shown_at(&skin)[0] < 30);
        skin.burn(&body(), [1000, 10, 150]);
        assert_eq!(skin.count, 2);
        assert_eq!(skin.kinds.iter().filter(|kind| **kind == Kind::Burn).count(), 1, "one burn only");
        assert!((skin.marks[0].colour[0] - BURNT_LEAST).abs() < 0.001);
        skin.blow(&body(), [1000, 10, 360], 0x100, RED);
        assert_eq!(skin.kinds[0], Kind::Burn, "a blow leaves it");
    }
}

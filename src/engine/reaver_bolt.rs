//! How the bolts look (`docs/notes/soul-reaver.md` §6): what the clips of the
//! object `force` throw as they fly and as they end.

use crate::engine::flames::{word, DATA};
use crate::engine::force::Bolt;
use crate::engine::spells::Place;
use crate::object;
use crate::pose;
use crate::sra::SraAnimation;

/// The object of every bolt.
pub const OBJECT: &str = "force";
/// Its table of bolts, from its data: how many bytes one has, and which
/// would be the one of kind 0 of the Soul Reaver. The first is of his bare hands.
const TABLE: usize = 0x0C;
const ROW: usize = 12;
const FIRST: usize = 2;
const ROWS: usize = 13;
/// The type of a clip's event that starts an effect.
const EFFECT: u8 = 1;
/// The clip that flies begins again after this many frames of 1/30 s.
const LOOP: u32 = 9;

/// What a bolt plays: whether it has ended, and how often its clip has begun.
pub type Stage = (bool, u32);

pub fn stage(bolt: &Bolt) -> Stage {
    (bolt.over.is_some(), if bolt.over.is_some() { 0 } else { bolt.age / 2 / LOOP })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shots {
    bones: Vec<[i32; 3]>,
    /// The effects of each bolt of the table, flying and at its end.
    rows: Vec<[Vec<[u8; 4]>; 2]>,
}

impl Shots {
    /// From the object and its clips.
    pub fn read(object: &[u8], clips: Vec<u8>) -> Option<Self> {
        let data = object::object_view(object)?.0;
        let table = word(data, word(data, DATA)? + TABLE)?;
        let rows: Vec<&[u8]> = (0..ROWS).map(|row| data.get(table + ROW * row..)?.get(..4)).collect::<Option<_>>()?;
        // All of the Soul Reaver share a model.
        let shape = usize::from(rows[FIRST + usize::from(crate::engine::reaver::MATERIAL)][0]);
        let model = object::parse_object(&object::with_model(object, shape)?).ok()?;
        let clips = SraAnimation::load(clips, model.bones.len()).ok()?;
        let effects = |clip: u8| {
            let events = if clip == 0xFF { &[] } else { clips.events_of(usize::from(clip)) };
            events.iter().filter(|event| event.kind == EFFECT).filter_map(|event| event.data.first_chunk().copied()).collect()
        };
        Some(Self {
            bones: (0..model.bones.len()).map(|bone| object::bone_rest_position(&model, bone).unwrap_or_default()).collect(),
            rows: rows.iter().map(|row| [effects(row[2]), effects(row[3])]).collect(),
        })
    }

    /// What a bolt of a kind throws. The one of his bare hands has a light of its
    /// own while it flies (`crate::engine::force::halo`).
    pub fn effects(&self, kind: Option<u8>, over: bool) -> &[[u8; 4]] {
        if kind.is_none() && !over {
            return &[];
        }
        self.rows.get(kind.map_or(0, |kind| FIRST + usize::from(kind))).map_or(&[], |row| &row[usize::from(over)])
    }

    /// Its bones in the world. It looks where it flies, and what ends it stands
    /// across that.
    pub fn places(&self, bolt: &Bolt) -> Vec<Place> {
        // Both turn about the same axis of the bolt.
        let [up, _, along] = bolt.missile.looks().map(f32::from);
        let turn = pose::rotation_from_binary_angles(if bolt.over.is_some() { up + 1024.0 } else { up }, 0.0, along);
        let middle = Place { at: bolt.at, turn };
        let place = |bone: &[i32; 3]| Place { at: middle.point(bone.map(|side| side as f32)).map(|side| side.round() as i32), turn };
        self.bones.iter().map(place).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::weapons::Missile;

    #[test]
    fn what_ends_a_bolt_stands_across_its_way() {
        let shots = Shots { bones: vec![[0; 3], [0, 0, 10]], rows: vec![Default::default(), Default::default(), Default::default(), Default::default(), [vec![[1; 4]], Vec::new()]] };
        // It flies along +x and up as much.
        let missile = Missile::thrown([0; 3], 0, Some([1000, 0, 1000]), 344);
        let mut bolt = Bolt { at: [5, 0, 0], missile, age: 40, kind: Some(2), thing: None, foe: None, by: None, number: 1, over: None };
        assert_eq!((stage(&bolt), shots.effects(Some(2), false).len()), ((false, 2), 1));
        let flying = shots.places(&bolt);
        assert_eq!((flying[0].at, flying[1].at), ([5, 0, 0], [-2, 0, 7]), "its head is up");
        bolt.over = Some(3);
        assert_eq!((stage(&bolt), shots.places(&bolt)[1].at), ((true, 0), [12, 0, 7]), "ahead of it");
    }
}

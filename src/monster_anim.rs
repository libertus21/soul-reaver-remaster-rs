//! Monster animation tables: the data the original's monster library plays.
//!
//! The actor block (signature `0xACE00065`, data `+0x1C`) has the PS1
//! `MonsterAttributes` shape: a header, 24 count bytes at `+0x18` and a 32-bit
//! pointer table at `+0x30`. This module reads the three lists the animation
//! player uses (`docs/notes/monster-animation.md`):
//!
//! - the **animation list** (`+0x40`): `numAnims` 16-byte records holding the
//!   play speed, interpolation frames, start frame, alpha curve and one clip per
//!   animation section;
//! - the **idle list** (`+0x44`): `numIdles` 4-byte records, `anim` and weight;
//! - the first **sub-attribute**'s enum map (`+0x30` -> sub-attribute -> its
//!   first pointer): one signed animation index per `MON_PlayAnim` enum.
//!
//! The same sub-attribute holds the animation sections at `+0x2A`: a count,
//! then the last bone of each section (`0` = the model's last bone).
//!
//! Clip indices address the model's own animation list (object header `+0x0A`),
//! which is the `.SRA` clip index.
use crate::object;

const SIGNATURE: u32 = 0xACE0_0065;
const BLOCK_POINTER: usize = 0x1C;
const OBJECT_ANIM_COUNT: usize = 0x0A;
const COUNTS: usize = 0x18;
const NUM_ANIMS: usize = COUNTS + 20;
const NUM_IDLES: usize = COUNTS + 21;
const NUM_BEHAVIOURS: usize = COUNTS + 22;
const BEHAVIOUR_LIST: usize = 0x48;
const BEHAVIOUR_STRIDE: usize = 8;
const SUB_ATTRIBUTES: usize = 0x30;
const ANIM_LIST: usize = 0x40;
const IDLE_LIST: usize = 0x44;
const SECTION_COUNT: usize = 0x2A;
const ANIM_STRIDE: usize = 0x10;
const IDLE_STRIDE: usize = 4;
/// Enum entries read from the map; the largest enum the binary plays is `0x2D`.
const ENUM_SPAN: usize = 0x30;

/// The `MON_PlayAnim` enum the moving (wander) state plays in its looping
/// branch. The idle state's entry plays the first idle-list record instead.
pub const ANIM_WALK: usize = 2;

/// One 16-byte animation record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonsterAnim {
    /// Play speed, `0x1000` = authored rate.
    pub speed: u16,
    pub interp_frames: u8,
    pub start_frame: u8,
    pub alpha: u8,
    /// Interpolation frames and alpha curve used when switching **away** from
    /// this record (`+8`, `+10`); `0` frames means the next record's own.
    pub out_interp: u8,
    pub out_alpha: u8,
    /// Clip per animation section; `-1` reuses the section-0 clip.
    pub clips: [i8; 3],
}

/// One 4-byte idle record: the animation it plays and its random weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonsterIdle {
    pub anim: i8,
    pub weight: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterAnimTable {
    /// The model's own animation count (object header `+0x0A`).
    pub object_anims: usize,
    pub anims: Vec<MonsterAnim>,
    pub idles: Vec<MonsterIdle>,
    /// `MON_PlayAnim` enum -> animation index (negative = none).
    pub enum_map: Vec<i8>,
    /// Last bone of each animation section (`0` = the model's last bone).
    pub section_ends: Vec<u8>,
    /// Behaviour records: the idle-list indices each one rotates through.
    pub behaviours: Vec<Vec<usize>>,
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
}

impl MonsterAnimTable {
    /// `None` for a container that is not a monster or whose lists do not fit.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (data, _) = object::object_view(bytes)?;
        let block = u32_at(data, BLOCK_POINTER)?;
        if block == 0 || u32_at(data, block)? != SIGNATURE as usize {
            return None;
        }
        let object_anims =
            usize::from(u16::from_le_bytes([*data.get(OBJECT_ANIM_COUNT)?, data[OBJECT_ANIM_COUNT + 1]]));
        let count_anims = usize::from(*data.get(block + NUM_ANIMS)?);
        let count_idles = usize::from(*data.get(block + NUM_IDLES)?);
        let list = u32_at(data, block + ANIM_LIST)?;
        let anims = (0..count_anims)
            .map(|index| {
                let at = list + index * ANIM_STRIDE;
                let record = data.get(at..at + ANIM_STRIDE)?;
                Some(MonsterAnim {
                    speed: u16::from_le_bytes([record[4], record[5]]),
                    interp_frames: record[6],
                    start_frame: record[7],
                    alpha: record[9],
                    out_interp: record[8],
                    out_alpha: record[10],
                    clips: [record[12] as i8, record[13] as i8, record[14] as i8],
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let idles = if count_idles == 0 {
            Vec::new()
        } else {
            let list = u32_at(data, block + IDLE_LIST)?;
            (0..count_idles)
                .map(|index| {
                    let record = data.get(list + index * IDLE_STRIDE..)?.get(..IDLE_STRIDE)?;
                    Some(MonsterIdle { anim: record[0] as i8, weight: record[2] })
                })
                .collect::<Option<Vec<_>>>()?
        };
        let count_behaviours = usize::from(*data.get(block + NUM_BEHAVIOURS)?);
        let behaviours = match u32_at(data, block + BEHAVIOUR_LIST) {
            Some(list) if list != 0 => (0..count_behaviours)
                .filter_map(|index| {
                    let at = list + index * BEHAVIOUR_STRIDE;
                    let record = data.get(at..at + BEHAVIOUR_STRIDE)?;
                    let count = usize::from(record[2]).min(BEHAVIOUR_STRIDE - 3);
                    Some(
                        record[3..3 + count]
                            .iter()
                            .take_while(|&&index| (index as i8) >= 0)
                            .map(|&index| usize::from(index))
                            .collect(),
                    )
                })
                .collect(),
            _ => Vec::new(),
        };
        let sub_attribute = u32_at(data, u32_at(data, block + SUB_ATTRIBUTES)?)?;
        let map = u32_at(data, sub_attribute)?;
        let end = (map + ENUM_SPAN).min(data.len());
        let enum_map = data.get(map..end)?.iter().map(|&byte| byte as i8).collect();
        let sections = usize::from(*data.get(sub_attribute + SECTION_COUNT)?).min(3);
        let first = sub_attribute + SECTION_COUNT + 1;
        let section_ends = data.get(first..first + sections)?.to_vec();
        Some(Self { object_anims, anims, idles, enum_map, section_ends, behaviours })
    }

    /// Clip per section for animation `anim`, as the original's play routine
    /// resolves it: the section-0 clip falls back to `0` when it is negative or
    /// past the model's animation count, and a `-1` section reuses it.
    pub fn clips(&self, anim: usize) -> Option<[usize; 3]> {
        let record = self.anims.get(anim)?;
        let first = usize::try_from(record.clips[0])
            .ok()
            .filter(|&clip| clip < self.object_anims)
            .unwrap_or(0);
        Some(record.clips.map(|clip| if clip == -1 { first } else { clip.max(0) as usize }))
    }

    /// Bone range of each section for a model with `bones` bones, as the
    /// original's section setup builds them: a section ends at its stored bone
    /// (or the last bone for `0`) and the next one starts right after it.
    pub fn section_ranges(&self, bones: usize) -> Vec<std::ops::RangeInclusive<usize>> {
        let last = bones.saturating_sub(1);
        let mut start = 0;
        let mut ranges = Vec::new();
        for &end in &self.section_ends {
            let end = if end == 0 { last } else { usize::from(end).min(last) };
            ranges.push(start..=end);
            start = end + 1;
        }
        ranges
    }

    /// The idle state's entry animation record.
    /// The weighted idles of one behaviour record: per-section clips, the
    /// animation record and the weight (percent) of each.
    pub fn idle_rotation(&self, behaviour: usize) -> Vec<([usize; 3], MonsterAnim, u8)> {
        let Some(indices) = self.behaviours.get(behaviour) else {
            return Vec::new();
        };
        indices
            .iter()
            .filter_map(|&index| {
                let idle = self.idles.get(index)?;
                let anim = usize::try_from(idle.anim).ok()?;
                Some((self.clips(anim)?, *self.anims.get(anim)?, idle.weight))
            })
            .collect()
    }

    /// The animations of one list of rests and the weight of each.
    pub fn idles_of(&self, list: usize) -> Vec<(usize, u8)> {
        let rests = self.behaviours.get(list).into_iter().flatten().filter_map(|&index| self.idles.get(index));
        rests.filter_map(|idle| Some((usize::try_from(idle.anim).ok()?, idle.weight))).collect()
    }

    pub fn idle_record(&self) -> Option<MonsterAnim> {
        self.anims.get(self.idle_anim()?).copied()
    }

    /// The walking loop's animation record.
    pub fn walk_record(&self) -> Option<MonsterAnim> {
        self.anims.get(self.enum_anim(ANIM_WALK)?).copied()
    }

    /// Per-section clips of the idle state's entry animation.
    pub fn idle_clips(&self) -> Option<[usize; 3]> {
        self.clips(self.idle_anim()?)
    }

    /// Per-section clips of the walking loop.
    pub fn walk_clips(&self) -> Option<[usize; 3]> {
        self.clips(self.enum_anim(ANIM_WALK)?)
    }

    /// The animation a `MON_PlayAnim` enum plays.
    pub fn enum_anim(&self, value: usize) -> Option<usize> {
        usize::try_from(*self.enum_map.get(value)?).ok()
    }

    /// The idle state's entry animation: the first idle-list record.
    pub fn idle_anim(&self) -> Option<usize> {
        usize::try_from(self.idles.first()?.anim).ok()
    }

    /// Section-0 clip the idle state starts with.
    pub fn idle_clip(&self) -> Option<usize> {
        self.clips(self.idle_anim()?).map(|clips| clips[0])
    }

    /// Section-0 clip of the walking loop.
    pub fn walk_clip(&self) -> Option<usize> {
        self.clips(self.enum_anim(ANIM_WALK)?).map(|clips| clips[0])
    }
}

#[cfg(test)]
pub(crate) fn synthetic_monster(anims: &[[i8; 3]], idles: &[i8], enum_map: &[i8]) -> Vec<u8> {
    let mut bytes = object::synthetic_model();
    let base = crate::level::data_base(1);
    bytes.resize(base + 0x800, 0);
    let data = &mut bytes[base..];
    data[OBJECT_ANIM_COUNT..OBJECT_ANIM_COUNT + 2].copy_from_slice(&8u16.to_le_bytes());
    let block = 0x100;
    let put = |data: &mut [u8], at: usize, value: usize| {
        data[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    };
    put(data, BLOCK_POINTER, block);
    put(data, block, SIGNATURE as usize);
    data[block + NUM_ANIMS] = anims.len() as u8;
    data[block + NUM_IDLES] = idles.len() as u8;
    let (list, idle_list, subs, sub, map) = (0x200, 0x400, 0x480, 0x490, 0x500);
    put(data, block + ANIM_LIST, list);
    put(data, block + IDLE_LIST, idle_list);
    put(data, block + SUB_ATTRIBUTES, subs);
    put(data, subs, sub);
    put(data, sub, map);
    data[sub + SECTION_COUNT] = 2;
    data[sub + SECTION_COUNT + 1] = 3;
    for (index, clips) in anims.iter().enumerate() {
        let at = list + index * ANIM_STRIDE;
        data[at + 4..at + 6].copy_from_slice(&0x1000u16.to_le_bytes());
        data[at + 6] = 3;
        for (section, &clip) in clips.iter().enumerate() {
            data[at + 12 + section] = clip as u8;
        }
    }
    for (index, &anim) in idles.iter().enumerate() {
        data[idle_list + index * IDLE_STRIDE] = anim as u8;
        data[idle_list + index * IDLE_STRIDE + 2] = 100;
    }
    for (index, &anim) in enum_map.iter().enumerate() {
        data[map + index] = anim as u8;
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_and_walk_follow_the_idle_list_and_the_enum_map() {
        let bytes = synthetic_monster(&[[0, -1, -1], [5, 2, -1], [7, -1, -1]], &[2, 1], &[1, 0, 1]);
        let table = MonsterAnimTable::parse(&bytes).expect("monster");
        assert_eq!((table.anims.len(), table.idles.len(), table.object_anims), (3, 2, 8));
        assert_eq!(table.anims[0].speed, 0x1000);
        assert_eq!(table.idle_clip(), Some(7), "idle list record 0 plays anim 2");
        assert_eq!(table.walk_clip(), Some(5), "enum 2 plays anim 1");
        assert_eq!(table.clips(1), Some([5, 2, 5]), "-1 reuses the section-0 clip");
        assert_eq!(table.clips(3), None);
        assert_eq!(table.section_ranges(10), vec![0..=3, 4..=9], "0 ends at the last bone");
        assert_eq!(table.idle_clips(), Some([7, 7, 7]));
    }

    #[test]
    fn an_out_of_range_first_clip_falls_back_to_zero() {
        let bytes = synthetic_monster(&[[9, -1, 4], [-1, -1, -1]], &[], &[]);
        let table = MonsterAnimTable::parse(&bytes).expect("monster");
        assert_eq!(table.clips(0), Some([9, 0, 4]), "9 is past the 8 model animations");
        assert_eq!(table.clips(1), Some([0, 0, 0]));
        assert_eq!(table.idle_clip(), None, "no idle list");
    }

    #[test]
    fn a_non_monster_container_has_no_table() {
        assert_eq!(MonsterAnimTable::parse(&object::synthetic_model()), None);
    }
}

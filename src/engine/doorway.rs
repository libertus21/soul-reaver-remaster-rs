//! The doorways between level units and the test that says the player walked
//! through one (`docs/notes/unit-doorways.md`).

use crate::level::{self, LevelError};

/// Room record `+0x30`: the list of doorways (`0` = none).
const ROOM_PORTALS: usize = 0x30;
/// Room record `+0x50`: the signal table trigger faces index by byte offset.
const ROOM_SIGNALS: usize = 0x50;
const PORTAL_STRIDE: usize = 0x5C;
const PORTAL_NAME: usize = 16;
/// The signal that changes the level unit.
const CHANGE_UNIT: u32 = 18;

/// The target of a doorway whose warp gate shows no room.
pub const WARP_GATE: &str = "warpgate";

/// One way out of a unit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doorway {
    /// The unit behind it and that unit's number for the same doorway.
    pub target: String,
    pub target_number: i32,
    /// This unit's own number for it.
    pub number: i32,
    pub target_id: i32,
    /// The low corner of the opening. The same corner of the twin doorway gives
    /// the shift between the two units' coordinates.
    pub corner: [i32; 3],
    /// The way through a warp gate: its target is the room chosen there.
    pub warp: bool,
    /// No doorway: death takes him to where a game begins in the unit.
    pub home: bool,
    /// The invisible faces across the opening; their front is inside the unit.
    pub faces: Vec<[[i32; 3]; 3]>,
}

impl Doorway {
    /// A warp gate that shows no room: its faces do nothing.
    pub fn is_shut(&self) -> bool {
        self.warp && self.target == WARP_GATE
    }

    /// `point` moved straight to `ahead` units before the opening. `None` when
    /// `seen_from` is not on the inner side.
    pub fn before(&self, point: [i32; 3], seen_from: [i32; 3], ahead: f64) -> Option<[i32; 3]> {
        let [a, b, c] = self.faces.first()?.map(|corner| corner.map(f64::from));
        let normal = cross(sub(b, a), sub(c, a));
        let long = dot(normal, normal).sqrt();
        let far = |point: [i32; 3]| dot(normal, sub(point.map(f64::from), a)) / long;
        (far(seen_from) > 0.0).then(|| {
            let step = (ahead - far(point)) / long;
            std::array::from_fn(|axis| (f64::from(point[axis]) + normal[axis] * step).round() as i32)
        })
    }

    /// Whether going `from`..`to` leaves the unit here: in front of a face
    /// before, behind it after, and through the triangle.
    pub fn crossed(&self, from: [i32; 3], to: [i32; 3]) -> bool {
        !self.is_shut() && self.faces.iter().any(|face| crosses(face, from, to))
    }
}

/// The doorways of a unit's data region, in file order.
pub fn doorways(data: &[u8]) -> Result<Vec<Doorway>, LevelError> {
    let bad = LevelError::GeometryRecordOutOfRange;
    let word = |at: usize| level::read_u32(data, at);
    let long = |at: usize| word(at).map(|value| value as i32);
    let Some(room) = word(0).filter(|&room| room != 0) else {
        return Ok(Vec::new());
    };
    let room = room as usize;
    let list = word(room + ROOM_PORTALS).ok_or(bad)? as usize;
    if list == 0 {
        return Ok(Vec::new());
    }
    let mut doors = Vec::new();
    for index in 0..word(list).unwrap_or(0) as usize {
        let at = list + 4 + index * PORTAL_STRIDE;
        let Some(record) = data.get(at..at + PORTAL_STRIDE) else { break };
        let Some((target, target_number)) = doorway_name(&record[..PORTAL_NAME]) else { continue };
        let corner = [24, 26, 28].map(|axis| i32::from(level::read_i16(data, at + axis).unwrap_or(0)));
        doors.push(Doorway {
            warp: target == WARP_GATE,
            home: false,
            target,
            target_number,
            number: long(at + 16).unwrap_or(0),
            target_id: long(at + 20).unwrap_or(0),
            corner,
            faces: Vec::new(),
        });
    }
    let signals = word(room + ROOM_SIGNALS).unwrap_or(0) as usize;
    for (offset, points) in level::trigger_faces(data)? {
        // `count, unused, signal, own number, target unit`.
        let at = signals + usize::from(offset);
        if word(at + 8) != Some(CHANGE_UNIT) {
            continue;
        }
        let (number, target_id) = (long(at + 12), long(at + 16));
        if let Some(door) = doors
            .iter_mut()
            .find(|door| Some(door.number) == number && Some(door.target_id) == target_id)
        {
            door.faces.push(points);
        }
    }
    Ok(doors)
}

/// `unit,number` in a NUL-padded field.
fn doorway_name(field: &[u8]) -> Option<(String, i32)> {
    let end = field.iter().position(|&byte| byte == 0).unwrap_or(field.len());
    let (target, number) = std::str::from_utf8(&field[..end]).ok()?.split_once(',')?;
    Some((target.to_ascii_lowercase(), number.trim().parse().ok()?))
}

fn crosses(face: &[[i32; 3]; 3], from: [i32; 3], to: [i32; 3]) -> bool {
    let point = |p: [i32; 3]| p.map(f64::from);
    let [a, b, c] = face.map(point);
    let (from, to) = (point(from), point(to));
    let normal = cross(sub(b, a), sub(c, a));
    let (before, after) = (dot(normal, sub(from, a)), dot(normal, sub(to, a)));
    if before < 0.0 || after >= 0.0 {
        return false;
    }
    let part = before / (before - after);
    let hit: [f64; 3] = std::array::from_fn(|axis| from[axis] + (to[axis] - from[axis]) * part);
    [(a, b), (b, c), (c, a)]
        .into_iter()
        .all(|(p, q)| dot(normal, cross(sub(q, p), sub(hit, p))) >= 0.0)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
mod tests {
    use super::{Doorway, doorway_name, doorways};

    /// A doorway at x = 100 whose inside is at lower x.
    fn door() -> Doorway {
        Doorway {
            faces: vec![[[100, 0, 0], [100, 0, 100], [100, 100, 0]], [[100, 100, 100], [100, 100, 0], [100, 0, 100]]],
            ..Doorway::default()
        }
    }

    #[test]
    fn only_leaving_through_the_opening_crosses() {
        let door = door();
        assert!(door.crossed([90, 50, 20], [110, 50, 20]));
        assert!(door.crossed([90, 80, 90], [110, 80, 90]), "the second face");
        assert!(door.crossed([100, 50, 20], [101, 50, 20]), "starting on the face");
        assert!(!door.crossed([110, 50, 20], [90, 50, 20]), "coming in");
        assert!(!door.crossed([90, 150, 20], [110, 150, 20]), "beside the opening");
        assert!(!door.crossed([80, 50, 20], [100, 50, 20]), "not past it yet");
        assert!(!door.crossed([90, 50, 20], [90, 50, 20]), "standing still");
    }

    #[test]
    fn what_stands_in_an_opening_moves_before_it() {
        assert_eq!(door().before([103, 50, 20], [40, 0, 0], 8.0), Some([92, 50, 20]));
        assert_eq!(door().before([103, 50, 20], [140, 0, 0], 8.0), None, "seen from outside");
    }

    #[test]
    fn a_unit_lists_its_doorways_with_their_faces() {
        let mut data = vec![0u8; 0x400];
        let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
        let room = 0x100usize;
        put(0, &(room as u32).to_le_bytes());
        for (at, value) in [(0x10, 3u32), (0x14, 2), (0x1C, 0x180), (0x20, 0x1B0), (0x30, 0x200), (0x50, 0x300)] {
            put(room + at, &value.to_le_bytes());
        }
        for (index, vertex) in [[5i16, 0, 0], [5, 0, 9], [5, 9, 0]].iter().enumerate() {
            for (axis, value) in vertex.iter().enumerate() {
                put(0x180 + 12 * index + 2 * axis, &value.to_le_bytes());
            }
        }
        // One plain face and one trigger face for the record at offset 12.
        for (index, (attribute, offset)) in [(0u8, 12u16), (0x44, 12)].into_iter().enumerate() {
            let at = 0x1B0 + 12 * index;
            for (corner, vertex) in [0u16, 1, 2].iter().enumerate() {
                put(at + 2 * corner, &vertex.to_le_bytes());
            }
            put(at + 6, &[attribute]);
            put(at + 10, &offset.to_le_bytes());
        }
        put(0x200, &1u32.to_le_bytes());
        put(0x204, b"Under2,7");
        put(0x214, &3i32.to_le_bytes());
        put(0x218, &(-9i32).to_le_bytes());
        for (axis, value) in [5i16, 0, -4].iter().enumerate() {
            put(0x21C + 2 * axis, &value.to_le_bytes());
        }
        for (index, value) in [1i32, 3, 18, 3, -9].iter().enumerate() {
            put(0x30C + 4 * index, &value.to_le_bytes());
        }
        let doors = doorways(&data).expect("must decode");
        assert_eq!(
            doors,
            [Doorway {
                warp: false,
                home: false,
                target: "under2".to_string(),
                target_number: 7,
                number: 3,
                target_id: -9,
                corner: [5, 0, -4],
                faces: vec![[[5, 0, 0], [5, 0, 9], [5, 9, 0]]],
            }]
        );
        assert_eq!(doorways(&[0; 64]), Ok(Vec::new()), "no room");
    }

    #[test]
    fn a_gate_that_shows_no_room_leads_nowhere() {
        let faces = vec![[[5, 0, 0], [5, 0, 9], [5, 9, 0]]];
        let mut door = Doorway { warp: true, target: super::WARP_GATE.into(), faces, ..Doorway::default() };
        let through = |door: &Doorway| door.crossed([9, 2, 2], [1, 2, 2]) || door.crossed([1, 2, 2], [9, 2, 2]);
        assert!(!through(&door));
        door.target = "huba8".into();
        assert!(through(&door));
    }

    #[test]
    fn a_doorway_name_needs_a_unit_and_a_number() {
        assert_eq!(doorway_name(b"hubb1,02\0\0"), Some(("hubb1".to_string(), 2)));
        assert_eq!(doorway_name(b"hubb1\0\0\0"), None);
        assert_eq!(doorway_name(&[0x17, 0xFF, 0]), None);
    }
}

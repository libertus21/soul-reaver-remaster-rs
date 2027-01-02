//! The path a placed object moves along (`docs/notes/object-paths.md`).

/// Time is counted in 4096ths of a frame of 1/30 s.
pub const FRAME: i64 = 0x1000;
const POSITION_KEY: usize = 0x20;
const ROTATION_KEY: usize = 0x0A;
/// Far more than any shipped path has.
const MOST_KEYS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
struct PositionKey {
    frames: i64,
    at: [i64; 3],
    out: [i64; 3],
    into: [i64; 3],
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RotationKey {
    frames: i64,
    /// x, y, z, w, 4096 for one.
    turn: [i16; 4],
}

/// The position, rotation and size keys of one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectPath {
    position: Vec<PositionKey>,
    rotation: Vec<RotationKey>,
    /// How big it is along each of its axes, 4096 for one.
    size: Vec<PositionKey>,
    /// How it goes on at its end: bits 2 and 4 start it again.
    pub repeats: u8,
}

impl ObjectPath {
    /// Read the path at `offset` of a unit's data, where a placed record points.
    pub fn parse(data: &[u8], offset: u32) -> Option<Self> {
        let at = usize::try_from(offset).ok().filter(|at| *at != 0)?;
        let position = channel(data, at, 0, POSITION_KEY)?;
        let rotation = channel(data, at + 4, 1, ROTATION_KEY)?;
        let size = channel(data, at + 8, 0, POSITION_KEY)?;
        let repeats = position.0.or(rotation.0).or(size.0)?;
        let places = |keys: Vec<&[u8]>| -> Vec<PositionKey> {
            let read = |key: &&[u8]| PositionKey {
                frames: i64::from(half(key, 0)),
                at: [2, 4, 6].map(|at| i64::from(half(key, at))),
                out: [8, 12, 16].map(|at| i64::from(word(key, at))),
                into: [20, 24, 28].map(|at| i64::from(word(key, at))),
            };
            keys.iter().map(read).collect()
        };
        let rotation = rotation.1.iter().map(|key| RotationKey {
            frames: i64::from(half(key, 0)),
            turn: [2, 4, 6, 8].map(|at| half(key, at)),
        });
        Some(Self { position: places(position.1), rotation: rotation.collect(), size: places(size.1), repeats })
    }

    /// How many frames it lasts: those of its positions, or of its turns when it
    /// only turns, or else of its sizes.
    pub fn frames(&self) -> i64 {
        let keys = if self.position.is_empty() { &self.size } else { &self.position };
        if self.position.is_empty() && !self.rotation.is_empty() { self.rotation.iter().map(|key| key.frames).sum() } else { keys.iter().map(|key| key.frames).sum() }
    }

    /// Where it is at `time`, in the unit's own coordinates.
    pub fn position(&self, time: i64) -> Option<[i32; 3]> {
        along(&self.position, time)
    }

    /// How big it is at `time` along each of its own axes, 4096 for one.
    pub fn size(&self, time: i64) -> Option<[i32; 3]> {
        along(&self.size, time)
    }

    /// How it is turned at `time`, on top of its record's rotation.
    pub fn rotation(&self, time: i64) -> Option<[[f32; 3]; 3]> {
        let (index, part) = find(self.rotation.iter().map(|key| key.frames), time)?;
        let key = &self.rotation[index];
        let from = key.turn.map(f32::from);
        let turn = match self.rotation.get(index + 1).filter(|_| part > 0) {
            Some(next) => between(from, next.turn.map(f32::from), part as f32 / (key.frames * FRAME) as f32),
            None => from,
        };
        Some(matrix(turn))
    }
}

/// What a curve through `keys` has at `time`.
fn along(keys: &[PositionKey], time: i64) -> Option<[i32; 3]> {
    let (index, part) = find(keys.iter().map(|key| key.frames), time)?;
    let key = &keys[index];
    let Some(next) = keys.get(index + 1).filter(|_| part > 0) else {
        return Some(key.at.map(|axis| axis as i32));
    };
    let s = part * 8 / key.frames;
    let s2 = s * s >> 15;
    let s3 = s2 * s >> 15;
    let (leaves, comes) = (s3 - 2 * s2 + s, s3 - s2);
    let (to, from) = (3 * s2 - 2 * s3, 2 * s3 - 3 * s2 + 0x8000);
    Some([0, 1, 2].map(|axis| {
        (next.at[axis] * to + key.at[axis] * from + next.into[axis] * comes + key.out[axis] * leaves >> 15) as i32
    }))
}

/// The repeat bits and the keys of one kind; `None` in the first when there are
/// none. The whole is `None` when what is there makes no sense.
fn channel(data: &[u8], slot: usize, turns: u8, size: usize) -> Option<(Option<u8>, Vec<&[u8]>)> {
    let at = u32::from_le_bytes(data.get(slot..slot.checked_add(4)?)?.try_into().ok()?) as usize;
    if at == 0 {
        return Some((None, Vec::new()));
    }
    let head = data.get(at..at.checked_add(8)?)?;
    let keys = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let count = usize::from(u16::from_le_bytes([head[4], head[5]]));
    if count == 0 || count > MOST_KEYS || head[6] != turns {
        return (count == 0).then(|| (None, Vec::new()));
    }
    let keys = data.get(keys..keys.checked_add(count * size)?)?;
    Some((Some(head[7]), keys.chunks_exact(size).collect()))
}

fn half(key: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([key[at], key[at + 1]])
}

fn word(key: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([key[at], key[at + 1], key[at + 2], key[at + 3]])
}

/// The key that is going on at `time`, and for how long it has been.
fn find(frames: impl ExactSizeIterator<Item = i64>, time: i64) -> Option<(usize, i64)> {
    let last = frames.len().checked_sub(1)?;
    let mut left = time.max(0);
    for (index, frames) in frames.enumerate() {
        if index == last {
            return Some((last, 0));
        }
        if left < frames * FRAME {
            return Some((index, left));
        }
        left -= frames * FRAME;
    }
    None
}

/// The shortest way between two turns.
fn between(from: [f32; 4], to: [f32; 4], part: f32) -> [f32; 4] {
    let dot: f32 = from.iter().zip(to).map(|(a, b)| a * b).sum::<f32>() / (FRAME * FRAME) as f32;
    let angle = dot.abs().min(1.0).acos();
    let (keeps, takes) = if angle < 0.001 {
        (1.0 - part, part)
    } else {
        (((1.0 - part) * angle).sin() / angle.sin(), (part * angle).sin() / angle.sin())
    };
    let takes = if dot < 0.0 { -takes } else { takes };
    std::array::from_fn(|axis| from[axis] * keeps + to[axis] * takes)
}

fn matrix(turn: [f32; 4]) -> [[f32; 3]; 3] {
    let length = turn.iter().map(|axis| axis * axis).sum::<f32>().sqrt().max(f32::MIN_POSITIVE);
    let [x, y, z, w] = turn.map(|axis| axis / length);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A path of `frames` that goes straight up by `rise` and turns by `turn`
    /// (x, y, z, w), as a unit stores it, and its place in it.
    pub(crate) fn lift(frames: i16, rise: i16, turn: [i16; 4], repeats: u8) -> (Vec<u8>, u32) {
        let mut data = vec![0; 0x10];
        let at = data.len() as u32;
        for offset in [at + 0x10, at + 0x18, 0, 0, at + 0x20, 0x0002 | u32::from(repeats) << 24, at + 0x60, 0x0001_0002 | u32::from(repeats) << 24] {
            data.extend(offset.to_le_bytes());
        }
        for (frames, height) in [(frames, 100), (0, 100 + rise)] {
            data.extend([frames, 7, 8, height].into_iter().flat_map(i16::to_le_bytes));
            data.extend([0, 0, i32::from(rise), 0, 0, i32::from(rise)].into_iter().flat_map(i32::to_le_bytes));
        }
        for (frames, turn) in [(frames, [0, 0, 0, 0x1000]), (0, turn)] {
            data.extend(std::iter::once(frames).chain(turn).flat_map(i16::to_le_bytes));
        }
        (data, at)
    }

    #[test]
    fn a_path_goes_from_key_to_key_and_stays_on_the_last() {
        let (data, at) = lift(10, 200, [0, 0, 2896, 2896], 1);
        let path = ObjectPath::parse(&data, at).unwrap();
        assert_eq!((path.frames(), path.repeats), (10, 1));
        let height = |frame| path.position(frame * FRAME).unwrap();
        assert_eq!([height(0), height(5), height(10), height(99)], [[7, 8, 100], [7, 8, 200], [7, 8, 300], [7, 8, 300]]);
        // A quarter turn about z carries x to y; half way it is half of that.
        let x = |frame| path.rotation(frame * FRAME).unwrap().map(|row| (row[0] * 100.0).round());
        assert_eq!([x(0), x(5), x(10)], [[100.0, 0.0, 0.0], [71.0, 71.0, 0.0], [0.0, 100.0, 0.0]]);
    }

    #[test]
    fn a_path_changes_how_big_it_is() {
        let (mut data, at) = lift(10, 200, [0, 0, 2896, 2896], 1);
        assert_eq!(ObjectPath::parse(&data, at).unwrap().size(0), None);
        // The keys of its place, read as sizes.
        data.copy_within(at as usize..at as usize + 4, at as usize + 8);
        let path = ObjectPath::parse(&data, at).unwrap();
        assert_eq!([0, 5, 10].map(|frame| path.size(frame * FRAME)), [Some([7, 8, 100]), Some([7, 8, 200]), Some([7, 8, 300])]);
    }

    #[test]
    fn what_is_no_path_is_refused() {
        let (data, at) = lift(10, 200, [0, 0, 0, 0x1000], 1);
        assert_eq!(ObjectPath::parse(&data, 0), None);
        assert_eq!(ObjectPath::parse(&data[..data.len() - 1], at), None, "keys past the end");
        assert_eq!(ObjectPath::parse(&data, data.len() as u32), None);
    }
}

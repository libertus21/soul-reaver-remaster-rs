//! A weapon that leaves a hand: thrown, laid down or let go (`docs/notes/weapons.md`
//! §4 and §7).

use super::FrameState;
use crate::engine::input::InputButton;
use crate::engine::live::LiveId;
use crate::engine::player_physics::angle_diff;
use crate::engine::realm::Plane;
use crate::engine::weapons::{self, grasped, hand_matrix, turned_point, Missile, Weapon, STEEP, THROWN};
use crate::player_moves::TossMoves;
use crate::sfx::Happening;

const UP: usize = 2;
/// A line from the middle of it, this many times as long as to its end, finds a wall
/// that he stands at.
const NEAR: i32 = 3;
/// A surface with this flag does not count for that line; with the other one no staff
/// stays in it.
const OPEN: u16 = 0x1000;
const SMOOTH: u16 = 1;
/// A staff stays in a wall that it would reach in this many frames.
const SINKS: i32 = 4;
/// Ticks in a frame.
const FRAME: i32 = 2;
/// It lands on a floor nearer than this below it, or as far as it falls in a frame.
const LANDS: i32 = 158;
/// A hand lays it on a floor nearer than this below it.
const LAID: i32 = 900;
/// Its ends look for the floor from this far above them.
const ABOVE: i32 = 300;
/// From so far above it to this part of the way to it, of 4096, nothing may be between
/// the one who lets go and the weapon, or it stands at their feet, this far over them.
const CLEAR: (i32, i32) = (100, 6000);
const FLOOR: i64 = 0xED9;
const AT_FEET: i32 = 20;
/// Ends nearer than this to each other, seen from above, look for the floor farther apart.
const TOGETHER: i32 = 100;

/// What the throw button does when he presses it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Special {
    /// He aims, finishes one or tries to.
    #[default]
    Own,
    /// The same as the action button: he strikes.
    Strikes,
    Nothing,
}

/// His body turns to what he aims at by this part of the way in a tick (INFERRED).
const EYES: f32 = 0.18;
/// From here over his feet he looks at it.
const EYE_HEIGHT: i32 = 0x200;

/// What a line meets first.
struct Met {
    at: [i32; 3],
    /// How much the face looks up, of 4096, on the side that the line comes from.
    up: i64,
    /// The level, not an object.
    level: bool,
    flags: u16,
}

fn add(at: [i32; 3], by: [i32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|axis| at[axis] + by[axis])
}

fn less(at: [i32; 3], by: [i32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|axis| at[axis] - by[axis])
}

impl FrameState {
    /// What the throw button does now: with a human right before him he strikes, as he
    /// does with any monster there in the spectral realm.
    pub(super) fn special_button(&self) -> Special {
        let Some(feet) = self.player_position().filter(|_| self.current_input.is_pressed(InputButton::Throw) && !self.is_low()) else { return Special::Own };
        let Some((_, nearest)) = self.monster_ahead(feet, |open| open.tries || open.human) else { return Special::Own };
        if self.realm.player_plane() == Plane::Spectral {
            return Special::Strikes;
        }
        let heavy = self.held_weapon().is_some_and(|weapon| weapon.class == weapons::HEAVY);
        match (nearest.human, heavy) {
            (true, _) if self.blade().is_some() => Special::Own,
            (true, true) => Special::Nothing,
            (true, false) | (false, true) => Special::Strikes,
            (false, false) => Special::Own,
        }
    }

    /// He turns his body to what he aims at by himself, and back.
    pub(super) fn tick_eyes(&mut self) {
        let aims = self.player_toss.is_some() && self.player_look.is_none();
        let there = self.player_position().zip(self.throw_target().filter(|_| aims)).map_or([0.0; 2], |([x, y, z], at)| {
            let gap = [at[0] - x, at[1] - y, at[UP] - z - EYE_HEIGHT].map(f64::from);
            let turn = |up: f64, across: f64| (up.atan2(across) / std::f64::consts::TAU * 4096.0) as i64;
            let left = angle_diff(self.player_facing.unwrap_or(1024), turn(gap[1], gap[0]));
            [left as f32, turn(gap[2], gap[0].hypot(gap[1])) as f32]
        });
        for (now, there) in self.player_eyes.iter_mut().zip(there) {
            *now += (there - *now) * EYES;
            if there == 0.0 && now.abs() < 1.0 {
                *now = 0.0;
            }
        }
    }

    /// How far to the left and up he looks at what he aims at, 4096 per turn.
    pub fn eyes(&self) -> [f32; 2] {
        self.player_eyes
    }

    /// The first face of the level or of a solid object between two points, without
    /// those that have a flag of `skips`.
    fn meets(&self, from: [i32; 3], to: [i32; 3], skips: u16) -> Option<Met> {
        let solids = self.solids.iter().filter(|(id, _)| !self.cast.away(**id)).map(|(_, solid)| (solid.as_ref(), false));
        let hits = std::iter::once((&self.world.collision, true)).chain(solids);
        let hits = hits.filter_map(|(mesh, level)| mesh.line_face_but(from, to, skips).map(|hit| (hit, level)));
        let ((part, normal, flags), level) = hits.min_by(|((one, ..), _), ((other, ..), _)| one.total_cmp(other))?;
        let size = normal.iter().map(|&axis| (axis as f64).powi(2)).sum::<f64>().sqrt().max(1.0);
        let way: f64 = (0..3).map(|axis| normal[axis] as f64 * f64::from(to[axis] - from[axis])).sum();
        let up = normal[UP] as f64 * 4096.0 / size * if way > 0.0 { -1.0 } else { 1.0 };
        let at = [0, 1, 2].map(|axis| from[axis] + (f64::from(to[axis] - from[axis]) * part).round() as i32);
        Some(Met { at, up: up as i64, level, flags })
    }

    /// The highest floor under a point, of the level or of a solid object.
    fn floor_under(&self, [x, y, top]: [i32; 3]) -> Option<i32> {
        let solids = self.solids.iter().filter(|(id, _)| !self.cast.away(**id)).map(|(_, solid)| solid.as_ref());
        std::iter::once(&self.world.collision).chain(solids).filter_map(|mesh| mesh.ground_height(x, y, top)).max()
    }

    /// The weapon leaves his hand and flies.
    pub(super) fn throw_weapon(&mut self, feet: [i32; 3], moves: &TossMoves) {
        let Some(held) = self.player_held.take() else { return };
        let hand = self.lean().then(&hand_matrix(&moves.hand));
        let facing = self.player_facing.unwrap_or(1024);
        let shape = self.weapons.get(&held).cloned();
        let (grip, shape) = shape.map_or(Default::default(), |weapon| (weapon.grip, weapon.shape));
        let (at, rotation) = grasped(feet, ((facing + 0x400) & 0xfff) as f32, &hand, grip);
        self.happens(held, Happening::Thrown);
        let place = |frame: &mut Self, at| {
            if let Ok(object) = frame.live.get_mut(held) {
                (object.position, object.rotation) = (at, rotation);
            }
        };
        place(self, at);
        // At a wall that he stands near it is there at once.
        let end = turned_point(at, rotation, shape.end);
        let middle = self.level_with_him(feet, facing, turned_point(at, rotation, shape.middle), end);
        let far = |times: i32| [0, 1, 2].map(|axis| if axis == UP { end[UP] } else { middle[axis] + (end[axis] - middle[axis]) * times });
        if let Some(met) = self.meets(middle, far(NEAR), OPEN) {
            let sticks = self.weapons.get(&held).is_some_and(Weapon::sticks);
            let mut at = add(at, less(met.at, if sticks { end } else { far(NEAR - 1) }));
            let stays = sticks && met.level && met.flags & SMOOTH == 0;
            if stays {
                let middle = turned_point(at, rotation, shape.middle);
                let blocked = self.world.collision.line_face([feet[0], feet[1], middle[UP]], middle);
                if let Some((part, _)) = blocked {
                    let met = [0, 1].map(|axis| feet[axis] + (f64::from(middle[axis] - feet[axis]) * part).round() as i32);
                    at = add(at, [met[0] - middle[0], met[1] - middle[1], 0]);
                }
            }
            place(self, at);
            if self.brittle(held) {
                self.shatter(held);
                return;
            }
            if !stays {
                self.missiles.insert(held, Missile::dropped());
            }
            self.happens(held, Happening::Hit);
            return;
        }
        let missile = match self.look_way() {
            Some(way) => Missile::aimed(way, moves.speed),
            None => Missile::thrown(at, facing, self.throw_target(), moves.speed),
        };
        self.missiles.insert(held, missile);
    }

    /// The middle of a weapon, moved along it until it is not behind him.
    fn level_with_him(&self, feet: [i32; 3], facing: i64, middle: [i32; 3], end: [i32; 3]) -> [i32; 3] {
        let (sin, cos) = (facing as f64 * std::f64::consts::TAU / 4096.0).sin_cos();
        let ahead = |at: [i32; 3]| f64::from(at[0] - feet[0]) * cos + f64::from(at[1] - feet[1]) * sin;
        let (from, to) = (ahead(middle), ahead(end));
        if from >= 0.0 || to <= from {
            return middle;
        }
        let part = (-from / (to - from)).min(1.0);
        [0, 1, 2].map(|axis| middle[axis] + (f64::from(end[axis] - middle[axis]) * part).round() as i32)
    }

    pub(super) fn fly_missile(&mut self, id: LiveId, travel: [i32; 3]) {
        /// Its sphere is checked this often in a tick, so it passes nothing.
        const PARTS: i32 = 4;
        let (Some(weapon), Ok(object)) = (self.weapons.get(&id).cloned(), self.live.get(id)) else { return };
        let (start, rotation) = (object.position, object.rotation);
        let edge = weapon.edges.iter().find(|edge| edge.hands & THROWN != 0);
        let (centre, radius) = edge.map_or((weapon.grip, 0), |edge| (add(edge.centre, weapon.grip), edge.radius));
        let length = travel.iter().map(|&part| f64::from(part).powi(2)).sum::<f64>().sqrt().max(1.0);
        let reach = travel.map(|part| (f64::from(part) / length * f64::from(radius)) as i32);
        let back = travel.map(|part| -part * FRAME);
        let mut at = start;
        let (mut met, mut stays) = (false, false);
        for part in 1..=PARTS {
            let next = [0, 1, 2].map(|axis| start[axis] + travel[axis] * part / PARTS);
            let (here, there) = (turned_point(at, rotation, centre), turned_point(next, rotation, centre));
            let front = add(there, reach);
            if let Some(hit) = self.meets(here, front, 0) {
                // It touches the face.
                at = add(next, less(hit.at, front));
                let ahead = self.meets(here, add(here, travel.map(|part| part * SINKS * FRAME)), 0).unwrap_or(hit);
                stays = weapon.sticks() && ahead.level && ahead.up < STEEP;
                if stays {
                    self.missiles.remove(&id);
                }
                met = true;
                break;
            }
            at = next;
            if let Some((monster, ..)) = self.touched(&[(there, radius)]) {
                if let Ok(object) = self.live.get_mut(id) {
                    object.position = at;
                }
                if self.egg_hits(id, monster) {
                    return;
                }
                self.monsters.get_mut(&monster).into_iter().for_each(crate::engine::monster::MonsterBrain::hit_from_afar);
                self.missile_hits(id, &weapon, monster, start);
                stays = self.skewers.contains_key(&id);
                met = true;
                break;
            }
        }
        if met && !stays {
            at = add(at, back);
            self.missiles.insert(id, Missile::dropped());
        }
        if let Ok(object) = self.live.get_mut(id) {
            object.position = at;
        }
        if met && self.brittle(id) {
            self.shatter(id);
        } else if met {
            if !stays {
                self.touches_floor(id, 0);
            }
            self.happens(id, Happening::Hit);
        }
    }

    pub(super) fn drop_missile(&mut self, id: LiveId, travel: [i32; 3]) {
        let over = self.turns_as_it_falls(id);
        let tossed = self.missiles.get(&id).is_some_and(|missile| missile.turns);
        let Ok(object) = self.live.get(id) else { return };
        let at = object.position;
        // It slides down a wall that leans, as he does: behind it is no floor.
        // What was tossed also goes ahead, up to a wall.
        let ahead = [at[0] + travel[0], at[1] + travel[1], at[UP]];
        let [x, y, _] = if ahead == at || self.world.collision.line_clear(at, ahead) { ahead } else { at };
        let through = [x, y, at[UP] + travel[UP]];
        let (mut to, stands) = self.world.collision.slid_off(at, through, false).unwrap_or((through, false));
        let near = if tossed { 0 } else { LANDS.max(-travel[UP] * FRAME) };
        let floor = self.floor_under([to[0], to[1], at[UP]]).map(|floor| floor + over).filter(|&floor| floor >= to[UP] - near);
        let floor = floor.or(stands.then_some(to[UP]));
        to[UP] = floor.unwrap_or(to[UP]);
        if let Ok(object) = self.live.get_mut(id) {
            object.position = to;
        }
        if floor.is_some() {
            self.lands(id);
            if tossed {
                self.missiles.remove(&id);
            }
        }
    }

    /// It is on the floor, and turns to lie on it.
    fn lands(&mut self, id: LiveId) {
        self.missiles.insert(id, Missile::landed());
        self.happens(id, Happening::Hit);
    }

    /// One tick of a weapon that turns to lie on the floor. It can be taken meanwhile.
    pub(super) fn settle_missile(&mut self, id: LiveId) {
        let over = self.touches_floor(id, LAID) != Some(false);
        if self.missiles.get_mut(&id).is_none_or(|missile| missile.settled() || over) {
            self.missiles.remove(&id);
            self.touches_floor(id, LAID);
        }
    }

    /// The lowest of its ends goes on the floor, which may be this far below it, and it
    /// turns a little to lie along that. Returns whether it lies, or `None` without a floor.
    fn touches_floor(&mut self, id: LiveId, below: i32) -> Option<bool> {
        let (weapon, object) = (self.weapons.get(&id)?, self.live.get(id).ok()?);
        let (at, rotation) = (object.position, object.rotation);
        let feet = weapon.shape.feet.clone();
        let places: Vec<_> = std::iter::once([0; 3]).chain(feet.iter().copied()).map(|foot| turned_point(at, rotation, foot)).collect();
        // Where each end is, where it looked for the floor, and that floor.
        let mut found: Vec<([i32; 3], [i32; 3])> = Vec::new();
        for &[x, y, z] in &places {
            let aside = found.first().map_or([0; 2], |&([first_x, first_y, _], _)| apart([x - first_x, y - first_y]));
            let [x_there, y_there] = [x + aside[0], y + aside[1]];
            if let Some(floor) = self.floor_under([x_there, y_there, z + ABOVE]).filter(|&floor| floor >= z - below) {
                found.push(([x, y, z], [x_there, y_there, floor]));
            }
        }
        let rise = found.iter().map(|([.., z], [.., floor])| floor - z).max()?;
        let (first, last) = (found.first()?, found.last()?);
        let (lies, slope) = (less(last.0, first.0), less(last.1, first.1));
        let to = add(at, [0, 0, rise]);
        self.live.get_mut(id).ok()?.position = to;
        if lies == slope {
            return Some(rise == 0);
        }
        let turned = weapons::turned_toward(rotation, lies, slope);
        let free = feet.iter().all(|&foot| self.meets(turned_point(to, rotation, foot), turned_point(to, turned, foot), 0).is_none());
        if !free {
            return Some(true);
        }
        self.live.get_mut(id).ok()?.rotation = turned;
        Some(false)
    }

    /// A hand opens, of someone who stands at `feet` if anyone does: the weapon goes to
    /// the floor below it, or to their feet if something is in between.
    pub(super) fn open_hand(&mut self, id: LiveId, feet: Option<[i32; 3]>) {
        let (Some(weapon), Ok(object)) = (self.weapons.get(&id), self.live.get(id)) else { return };
        let (mut at, mut rotation) = (object.position, object.rotation);
        let middle = weapon.shape.middle;
        if let Some(feet) = feet {
            let blocked = [[0; 3], middle].into_iter().any(|point| {
                let there = turned_point(at, rotation, point);
                let from = [feet[0], feet[1], there[UP] + CLEAR.0];
                let to = [0, 1, 2].map(|axis| from[axis] + (there[axis] - from[axis]) * CLEAR.1 / 4096);
                self.meets(from, to, 0).is_some_and(|met| met.up < FLOOR)
            });
            if blocked {
                rotation = weapons::stood_up(rotation, middle);
                at = feet;
            }
            at[UP] += AT_FEET;
        }
        if let Ok(object) = self.live.get_mut(id) {
            (object.position, object.rotation) = (at, rotation);
        }
        if self.touches_floor(id, LAID).is_some() {
            self.lands(id);
        } else {
            self.missiles.insert(id, Missile::dropped());
        }
    }

    /// His hand opens, as his clip has it if it is known.
    pub(super) fn drop_weapon(&mut self, hand: Option<[[i32; 4]; 3]>) {
        let Some(held) = self.player_held.take() else { return };
        let feet = self.player_position();
        let grip = self.weapons.get(&held).map_or([0; 3], |weapon| weapon.grip);
        let yaw = ((self.player_facing.unwrap_or(1024) + 0x400) & 0xfff) as f32;
        let place = feet.zip(hand).map(|(feet, hand)| grasped(feet, yaw, &hand_matrix(&hand), grip));
        if let Ok(object) = self.live.get_mut(held) {
            (object.position, object.rotation) = place.unwrap_or_else(|| weapons::hung(object.position, object.rotation, grip));
        }
        self.open_hand(held, feet);
    }

    /// The body that had it is gone.
    pub(super) fn rest_weapon(&mut self, id: LiveId) {
        let grip = self.weapons.get(&id).map_or([0; 3], |weapon| weapon.grip);
        if let Ok(object) = self.live.get_mut(id) {
            (object.position, object.rotation) = weapons::hung(object.position, object.rotation, grip);
        }
        self.open_hand(id, None);
    }
}

/// How much farther from the first end another one looks for the floor.
fn apart([x, y]: [i32; 2]) -> [i32; 2] {
    match (x.abs(), y.abs()) {
        (0, 0) => [64, 0],
        (x_far, y_far) if x_far >= TOGETHER || y_far >= TOGETHER => [0; 2],
        (..20, ..20) => [x * 16, y * 16],
        _ => [x * 4, y * 4],
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{run, throw_at};
    use super::*;
    use crate::engine::collision::CollisionMesh;

    /// A floor, and a wall across his way at `wall`, seen from his side.
    fn walled(frame: &mut FrameState, wall: i32) {
        let vertices = [[-5000, -5000, 0], [5000, -5000, 0], [5000, wall, 0], [-5000, wall, 0], [5000, wall, 5000], [-5000, wall, 5000]];
        frame.world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [3, 2, 4], [3, 4, 5]]);
    }

    fn staff(frame: &mut FrameState, id: LiveId) {
        let weapon = frame.weapons.get_mut(&id).expect("staff");
        weapon.shape = crate::engine::weapons::Shape { middle: [0, 0, 400], end: [0; 3], feet: vec![[0, 0, 400]] };
    }

    #[test]
    fn a_staff_thrown_at_a_wall_he_stands_at_is_in_it_at_once() {
        let (mut frame, id, _) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.spectral = true);
        staff(&mut frame, id);
        // Its foot goes first.
        frame.weapons.get_mut(&id).expect("staff").shape.middle = [0, 0, -400];
        walled(&mut frame, 500);
        run(&mut frame, 31, 30);
        assert!(frame.player_held.is_none() && frame.missiles.is_empty());
        let end = frame.live.get(id).expect("staff").position;
        assert!((495..=505).contains(&end[1]) && end[2] > 100, "{end:?}");
    }

    #[test]
    fn what_does_not_stay_in_a_wall_goes_back_a_frame_and_falls_beside_it() {
        let (mut frame, id, _) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.spectral = true);
        staff(&mut frame, id);
        frame.weapons.get_mut(&id).expect("staff").kind = 1;
        walled(&mut frame, 3000);
        run(&mut frame, 31, 250);
        let object = frame.live.get(id).expect("staff");
        assert!(frame.missiles.is_empty() && object.position[1] < 3000 && object.position[2] < 30, "{:?}", object.position);
        let head = turned_point(object.position, object.rotation, [0, 0, 400]);
        assert!((head[2] - object.position[2]).abs() < 12, "it lies: {head:?} {:?}", object.position);
    }

    #[test]
    fn a_staff_he_lets_go_of_tips_over_and_lies() {
        let (mut frame, id, _) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.spectral = true);
        staff(&mut frame, id);
        let feet = frame.player_position().expect("he stands");
        let up = [[4096, 0, 0, 0], [0, 4096, 0, -100], [0, 0, 4096, 500]];
        frame.player_toss = None;
        frame.drop_weapon(Some(up));
        let object = frame.live.get(id).expect("staff").clone();
        assert_eq!(object.position[2], feet[2], "its foot is on the floor at once");
        run(&mut frame, 31, 30);
        let object = frame.live.get(id).expect("staff");
        let head = turned_point(object.position, object.rotation, [0, 0, 400]);
        assert!(frame.missiles.is_empty() && head[2] < 12 && head[0] > object.position[0] + 390, "{head:?}");
    }

    #[test]
    fn by_a_human_the_throw_button_strikes() {
        let (mut frame, id, human) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.model_flags = crate::monster_moves::HUNTER);
        (frame.player_toss, frame.player_held) = (None, Some(id));
        frame.missiles.clear();
        let [x, y, z] = frame.player_position().expect("he stands");
        frame.player_facing = Some(1024);
        frame.live.get_mut(human).expect("human").position = [x, y + 500, z];
        assert_eq!(frame.special_button(), Special::Own, "nothing is pressed");
        frame.queue_input(crate::engine::input::InputEvent::press(InputButton::Throw));
        run(&mut frame, 31, 1);
        assert!(frame.special == Special::Strikes && frame.player_toss.is_none());
        frame.weapons.get_mut(&id).expect("staff").class = weapons::HEAVY;
        assert_eq!(frame.special_button(), Special::Nothing);
    }

    #[test]
    fn behind_a_wall_it_stands_at_his_feet() {
        let (mut frame, id, _) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.spectral = true);
        staff(&mut frame, id);
        let feet = frame.player_position().expect("he stands");
        walled(&mut frame, feet[1] + 60);
        frame.player_toss = None;
        frame.drop_weapon(Some([[4096, 0, 0, 0], [0, 4096, 0, -100], [0, 0, 4096, 500]]));
        let at = frame.live.get(id).expect("staff").position;
        assert_eq!([at[0], at[1]], [feet[0], feet[1]]);
    }
}

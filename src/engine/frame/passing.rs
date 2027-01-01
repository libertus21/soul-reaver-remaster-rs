//! What is thrown through a doorway flies on in the next unit
//! (`docs/notes/unit-doorways.md`).

use super::FrameState;
use super::strays::Moved;
use crate::engine::collision::CollisionMesh;
use crate::engine::doorway::Doorway;
use crate::engine::force::Bolt;
use crate::engine::live::{LiveId, LiveObject};
use crate::engine::weapons::{Missile, Weapon};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Weapon(LiveId),
    /// By its number.
    Bolt(u32),
    Monster(LiveId),
}

/// Something that has just gone through a doorway of this unit.
#[derive(Debug, Clone)]
pub struct Passing {
    pub(super) what: What,
    /// Where it was a tick ago, still on this side.
    from: [i32; 3],
    /// What a monster goes on by, from there. It is still on this side.
    step: [i32; 3],
    pub door: Doorway,
}

impl Passing {
    /// It is already on the other side.
    pub(super) fn there(self) -> Self {
        Self { step: [0; 3], ..self }
    }

    /// The monster that goes through.
    pub fn monster(&self) -> Option<LiveId> {
        if let What::Monster(id) = self.what { Some(id) } else { None }
    }
}

/// A monster this near a doorway is told the terrain behind it.
const NEAR: i32 = 1024;
/// That is told again after it has gone so far, or so many ticks.
const STALE: i32 = 64;
const LASTS: u64 = 16;

/// The terrain of the units around, near a monster, in the coordinates of its unit.
#[derive(Debug, Clone, Default)]
pub struct Ground {
    at: [i32; 3],
    until: u64,
    pub(super) mesh: CollisionMesh,
    /// The doorways that lead somewhere.
    pub(super) open: Vec<i32>,
}

/// It, out of its unit.
pub enum Thrown {
    Weapon { object: Box<LiveObject>, weapon: Box<Weapon>, missile: Missile, shining: bool },
    Bolt(Bolt),
    Monster(Moved, [i32; 3]),
}

impl FrameState {
    /// Note that something flew `from`..`to`, if that is through a doorway.
    pub(super) fn flies_out(&mut self, what: What, from: [i32; 3], to: [i32; 3]) {
        let door = self.world.doorways.iter().find(|door| !door.warp && door.crossed(from, to));
        self.passing.extend(door.map(|door| Passing { what, from, step: [0; 3], door: door.clone() }));
    }

    /// A monster would go `from`..`to`, with its bone 1 `up` from there. If that
    /// is through a doorway the unit behind it takes it. Without that unit it stays
    /// on this side.
    pub(super) fn walks_out(doorways: &[Doorway], id: LiveId, from: [i32; 3], to: [i32; 3], up: i32) -> Option<Passing> {
        let high = |at: [i32; 3]| [at[0], at[1], at[2] + up];
        let door = doorways.iter().find(|door| !door.warp && door.crossed(high(from), high(to)))?;
        Some(Passing { what: What::Monster(id), from, step: [0, 1, 2].map(|axis| to[axis] - from[axis]), door: door.clone() })
    }

    #[cfg(test)]
    pub fn roamer_at(&self) -> Option<[i32; 3]> {
        let (id, _) = self.monsters.iter().find(|(_, brain)| brain.is_free())?;
        self.live.get(*id).ok().map(|object| object.position)
    }

    /// The monsters that may soon stand on the terrain of another unit: those near a
    /// doorway or of another unit, whose last [`Ground`] is no longer right.
    pub fn roamers(&self) -> Vec<(LiveId, [i32; 3])> {
        let doorways: Vec<_> = self.world.doorways.iter().filter(|door| !door.warp).collect();
        if doorways.is_empty() {
            return Vec::new();
        }
        let near = |at: [i32; 3]| {
            doorways.iter().flat_map(|door| &door.faces).any(|face| {
                (0..3).all(|axis| face.iter().any(|corner| corner[axis] <= at[axis] + NEAR) && face.iter().any(|corner| corner[axis] >= at[axis] - NEAR))
            })
        };
        let known = |id: &LiveId, at: [i32; 3]| self.grounds.get(id).is_some_and(|ground| ground.until > self.tick_index && (0..3).all(|axis| (ground.at[axis] - at[axis]).abs() < STALE));
        let roams = self.monsters.iter().filter(|(id, brain)| brain.goes_anywhere() && !self.cast.away(**id));
        let places = roams.filter_map(|(id, brain)| Some((*id, brain.is_free(), self.live.get(*id).ok()?.position)));
        places.filter(|(id, free, at)| !known(id, *at) && (*free || self.strays.contains_key(id) || near(*at))).map(|(id, _, at)| (id, at)).collect()
    }

    /// The terrain around a monster of the units behind the doorways numbered
    /// `open`, those that are loaded.
    pub fn set_ground(&mut self, id: LiveId, at: [i32; 3], mesh: CollisionMesh, open: Vec<i32>) {
        self.grounds.retain(|id, _| self.live.get(*id).is_ok());
        self.grounds.insert(id, Ground { at, until: self.tick_index + LASTS, mesh, open });
    }

    /// The closed doors of this unit, for the monsters of others.
    pub fn closed_doors(&self) -> impl Iterator<Item = &CollisionMesh> {
        self.interaction.closed().map(AsRef::as_ref)
    }

    /// Whom he brought through the doorway: who it was in the unit he left, and who it is.
    pub fn take_brought(&mut self) -> Option<(LiveId, LiveId)> {
        self.brought.take()
    }

    /// What has gone through a doorway since the last call.
    pub fn take_passing(&mut self) -> Vec<Passing> {
        std::mem::take(&mut self.passing)
    }

    /// Take it out of this unit, at the place where it was before the doorway:
    /// what stands right behind it there is still to be met.
    /// Scripts know a monster by `number`.
    pub fn take_thrown(&mut self, passing: &Passing, number: Option<u32>) -> Option<Thrown> {
        match passing.what {
            What::Monster(id) => Some(Thrown::Monster(self.take_monster(id, number)?, passing.step)),
            What::Weapon(id) => {
                let missile = self.missiles.remove(&id)?;
                let weapon = Box::new(self.weapons.remove(&id)?);
                self.anchors.remove(&id);
                self.cast.leave(id);
                let shining = self.shining.take_if(|torch| *torch == id).is_some();
                let object = Box::new(LiveObject { position: passing.from, ..self.live.despawn(id).ok()? });
                Some(Thrown::Weapon { object, weapon, missile, shining })
            }
            What::Bolt(number) => {
                let at = self.bolts.iter().position(|bolt| bolt.number == number)?;
                Some(Thrown::Bolt(Bolt { at: passing.from, ..self.bolts.remove(at) }))
            }
        }
    }

    /// It goes on in this unit, `shift` from where it was. Returns who a monster
    /// is there.
    pub fn put_thrown(&mut self, thrown: Thrown, shift: [i32; 3]) -> Option<LiveId> {
        let moved = |at: [i32; 3]| [0, 1, 2].map(|axis| at[axis] + shift[axis]);
        match thrown {
            Thrown::Monster(monster, step) => return Some(self.put(monster, moved(step))),
            Thrown::Weapon { object, weapon, missile, shining } => {
                let id = self.live.spawn(LiveObject { position: moved(object.position), slot: None, ..*object });
                self.weapons.insert(id, *weapon);
                self.missiles.insert(id, missile);
                if shining {
                    self.shining = Some(id);
                }
            }
            Thrown::Bolt(bolt) => self.bolts.push(Bolt { at: moved(bolt.at), ..bolt }),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{run, throw_at};
    use super::*;

    #[test]
    fn a_weapon_leaves_its_unit_from_before_the_doorway() {
        let floor = [(0, -5000, 5000, -5000, 5000)];
        let (mut frame, thing, _) = throw_at(&floor, |brain| brain.setup.spectral = true);
        let face = [[-5000, 1000, -5000], [15000, 1000, -5000], [-5000, 1000, 15000]];
        frame.world.doorways = vec![Doorway { target: "b".into(), faces: vec![face], ..Doorway::default() }];
        let mut index = 31;
        let passing = loop {
            run(&mut frame, index, 1);
            if let Some(passing) = frame.take_passing().pop() {
                break passing;
            }
            index += 1;
            assert!(index < 100, "it comes to the doorway");
        };
        frame.shining = Some(thing);
        let thrown = frame.take_thrown(&passing, None).expect("the weapon");
        assert!(frame.live.get(thing).is_err() && frame.missiles.is_empty() && frame.shining.is_none());
        let (mut next, _, _) = throw_at(&floor, |brain| brain.setup.spectral = true);
        (next.missiles, next.weapons, next.player_held, next.player_toss) = Default::default();
        next.put_thrown(thrown, [7, -3000, 0]);
        let (&id, _) = next.weapons.first_key_value().expect("it is there");
        let at = next.live.get(id).expect("live").position;
        assert!(at[0].abs() < 40 && (-2200..=-2000).contains(&at[1]), "{at:?}");
        assert_eq!(next.shining, Some(id));
        run(&mut next, 31, 5);
        assert!(next.live.get(id).expect("live").position[1] > at[1] + 500, "it flies on");
    }
}

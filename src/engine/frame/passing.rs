//! What is thrown through a doorway flies on in the next unit
//! (`docs/notes/unit-doorways.md`).

use super::FrameState;
use crate::engine::doorway::Doorway;
use crate::engine::force::Bolt;
use crate::engine::live::{LiveId, LiveObject};
use crate::engine::weapons::{Missile, Weapon};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Weapon(LiveId),
    /// By its number.
    Bolt(u32),
}

/// Something that has just gone through a doorway of this unit.
#[derive(Debug, Clone)]
pub struct Passing {
    pub(super) what: What,
    /// Where it was a tick ago, still on this side.
    from: [i32; 3],
    pub door: Doorway,
}

/// It, out of its unit.
pub enum Thrown {
    Weapon { object: Box<LiveObject>, weapon: Box<Weapon>, missile: Missile, shining: bool },
    Bolt(Bolt),
}

impl FrameState {
    /// Note that something flew `from`..`to`, if that is through a doorway.
    pub(super) fn flies_out(&mut self, what: What, from: [i32; 3], to: [i32; 3]) {
        let door = self.world.doorways.iter().find(|door| !door.warp && door.crossed(from, to));
        self.passing.extend(door.map(|door| Passing { what, from, door: door.clone() }));
    }

    /// What has gone through a doorway since the last call.
    pub fn take_passing(&mut self) -> Vec<Passing> {
        std::mem::take(&mut self.passing)
    }

    /// Take it out of this unit, at the place where it was before the doorway:
    /// what stands right behind it there is still to be met.
    pub fn take_thrown(&mut self, passing: &Passing) -> Option<Thrown> {
        match passing.what {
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

    /// It goes on in this unit, `shift` from where it was.
    pub fn put_thrown(&mut self, thrown: Thrown, shift: [i32; 3]) {
        let moved = |at: [i32; 3]| [0, 1, 2].map(|axis| at[axis] + shift[axis]);
        match thrown {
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
        let thrown = frame.take_thrown(&passing).expect("the weapon");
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

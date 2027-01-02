//! What leaves its unit through a doorway: blocks (`docs/notes/push-blocks.md`)
//! and Dumah (`docs/notes/dumah.md`).

use super::FrameState;
use crate::engine::blocks::{self, Block, Ground, Way};
use crate::engine::cast::Part;
use crate::engine::collision::CollisionMesh;
use crate::engine::event_runtime::EventRuntime;
use crate::engine::grip::Flight;
use crate::engine::live::{LiveId, LiveObject};
use crate::engine::memory::Thing;
use crate::engine::monster::MonsterBrain;
use crate::engine::weapons::Weapon;
use crate::level::Who;

/// Among the records of a unit, the first number for blocks and monsters of other units.
pub(super) const GUESTS: usize = 1 << 24;

/// Where what is in another unit belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// The name of its unit, in small letters, and its record there.
    pub unit: String,
    pub slot: usize,
    /// The number that the scripts of every unit know it by.
    pub number: Option<u32>,
    /// What to add to the coordinates of its unit to get those where it is.
    pub shift: [i32; 3],
    /// The record that a monster has in the unit where it is.
    pub seat: Option<usize>,
}

impl Home {
    /// The record that the scripts of the unit where it is know it by. A block
    /// has one too, but is kept with its own unit.
    pub fn place(&self) -> Option<usize> {
        self.seat.or_else(|| Some(GUESTS + usize::try_from(self.number?).ok()?))
    }
}

#[derive(Clone)]
enum What {
    Block(Block),
    Monster(Box<MonsterBrain>),
}

/// A block or a monster on its way from one unit to another.
#[derive(Clone)]
pub struct Moved {
    object: LiveObject,
    what: What,
    part: Part,
    home: Option<Home>,
    /// What a monster has in its hands, and how it flies.
    arms: Vec<(LiveObject, Weapon, usize)>,
    flight: Option<Flight>,
}

/// The unit behind a doorway, for a block that he holds.
#[derive(Debug, Clone)]
pub struct Side {
    shift: [i32; 3],
    /// What stops a block, and what stops him while he moves one.
    block: Vec<CollisionMesh>,
    him: Vec<CollisionMesh>,
}

fn moved(at: [i32; 3], by: [i32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|axis| at[axis] + by[axis])
}

impl Side {
    /// The floor ahead there, when nothing there is in the way.
    fn ahead(&self, at: [i32; 3], axis: [i32; 2], meshes: &[CollisionMesh]) -> Option<Ground> {
        let at = moved(at, self.shift.map(|part| -part));
        let clear = meshes.iter().all(|mesh| blocks::clear_ahead(at, axis, mesh));
        let ground = meshes.iter().filter_map(|mesh| blocks::ground_ahead(at, axis, mesh)).max();
        ground.filter(|_| clear).map(|ground| Ground { height: ground.height + self.shift[2], ..ground })
    }
}

impl FrameState {
    fn unit_key(&self) -> String {
        self.world.level.name.to_ascii_lowercase()
    }

    /// The blocks and monsters here that belong to other units.
    pub fn strays(&self) -> impl Iterator<Item = (LiveId, &Home)> {
        self.strays.iter().map(|(id, home)| (*id, home))
    }

    /// How each of them is, for its own unit.
    pub fn strays_things(&self) -> impl Iterator<Item = (&Home, Thing)> {
        self.strays().filter_map(|(id, home)| {
            let thing = self.thing(id)?;
            if home.seat.is_some() {
                // It is not brought home by itself.
                return Some((home, Thing { unit: Some(self.unit_key()), ..thing }));
            }
            Some((home, Thing { at: moved(thing.at, home.shift.map(|part| -part)), ..thing }))
        })
    }

    /// The blocks that stand where this unit has no floor and `main` has one.
    /// This unit is `shift` away from it.
    pub fn strayed(&self, main: &Self, shift: [i32; 3]) -> Vec<LiveId> {
        let floor = |unit: &Self, at: [i32; 3]| unit.world.collision.highest_floor(at[0], at[1], at[2] + blocks::SQUARE / 4).is_some();
        let away = |block: &Block| !block.moving() && !floor(self, block.base()) && floor(main, moved(block.base(), shift));
        self.blocks.iter().filter(|(_, block)| away(block)).map(|(id, _)| *id).collect()
    }

    /// The number that the scripts know the object of a record by. `scripts` are
    /// those of this unit.
    pub fn number_of(&self, id: LiveId, scripts: Option<&EventRuntime>) -> Option<u32> {
        let (slot, _) = self.cast.roles().find(|(_, who)| *who == id)?;
        scripts?.number_of(slot)
    }

    /// Take a block out of this unit. `number` is its own, unless it is a stray.
    pub fn take_block(&mut self, id: LiveId, number: Option<u32>) -> Option<Moved> {
        let block = self.blocks.remove(&id)?;
        self.solids.remove(&id);
        self.anchors.remove(&id);
        self.take_out(id, number, What::Block(block))
    }

    /// Take a monster out of this unit.
    pub fn take_monster(&mut self, id: LiveId, number: Option<u32>) -> Option<Moved> {
        let brain = Box::new(self.monsters.remove(&id)?);
        self.anchors.remove(&id);
        self.touches.remove(&id);
        self.grounds.remove(&id);
        self.sense_turn.take_if(|turn| *turn == id);
        self.take_out(id, number, What::Monster(brain))
    }

    fn take_out(&mut self, id: LiveId, number: Option<u32>, what: What) -> Option<Moved> {
        let own = self.cast.roles().find(|(_, who)| *who == id).map(|(slot, _)| Home {
            unit: self.unit_key(),
            slot,
            number,
            shift: [0; 3],
            seat: None,
        });
        let home = self.strays.remove(&id).or(own);
        let part = self.cast.part(id).cloned().unwrap_or_default();
        self.cast.leave(id);
        let (arms, flight) = (self.disarm(id), self.flights.remove(&id));
        Some(Moved { object: self.live.despawn(id).ok()?, what, part, home, arms, flight })
    }

    /// Put a block of another unit in this one, `shift` from where it was.
    pub fn put_block(&mut self, moving: Moved, shift: [i32; 3]) -> LiveId {
        self.put(moving, shift)
    }

    /// Put something of another unit in this one, `shift` from where it was.
    pub fn put(&mut self, moving: Moved, shift: [i32; 3]) -> LiveId {
        let Moved { mut object, what, mut part, home, arms, flight } = moving;
        let back = home.as_ref().filter(|home| home.unit == self.unit_key()).map(|home| home.slot);
        object.slot = None;
        let (id, (place, seat)) = match what {
            What::Block(mut block) => {
                block.shift(shift);
                (object.position, object.rotation) = block.drawn();
                let id = self.live.spawn(object);
                self.solids.insert(id, std::sync::Arc::new(block.solid()));
                self.blocks.insert(id, block);
                let place = home.as_ref().filter(|_| back.is_none()).and_then(Home::place);
                (id, (place, None))
            }
            What::Monster(mut brain) => {
                object.position = moved(object.position, shift);
                brain.travels(shift, object.position, self.world.ways.marks());
                part.visits = None;
                let id = self.live.spawn(object);
                self.monsters.insert(id, *brain);
                let number = home.as_ref().and_then(|home| home.number).map_or(id.index as usize, |number| number as usize);
                let seat = back.is_none().then_some(GUESTS + number);
                (id, (seat, seat))
            }
        };
        self.rearm(id, arms);
        self.flights.extend(flight.map(|flight| (id, flight)));
        self.cast.join(back.or(place), id, part);
        if let Some(home) = home.filter(|_| back.is_none()) {
            self.strays.insert(id, Home { shift: moved(home.shift, shift), seat, ..home });
        }
        id
    }

    /// The monsters that a script put in another unit, with the number of that one.
    pub fn sent(&self) -> Vec<(LiveId, i16)> {
        self.cast.visitors().filter(|(id, _)| self.monsters.get(id).is_some_and(MonsterBrain::is_free)).collect()
    }

    /// The monsters of other units that are no more, since the last call.
    pub fn take_lost(&mut self) -> Vec<Home> {
        let gone = |id: &LiveId, home: &Home| home.seat.is_some() && self.live.get(*id).is_err();
        let gone: Vec<LiveId> = self.strays.iter().filter(|(id, home)| gone(id, home)).map(|(id, _)| *id).collect();
        let lost: Vec<Home> = gone.into_iter().filter_map(|id| self.strays.remove(&id)).collect();
        lost.iter().filter_map(|home| home.seat).for_each(|seat| self.cast.forgive(seat));
        lost
    }

    /// It is no more, wherever it was.
    pub fn lose(&mut self, slot: usize) {
        self.cast.lose(&[slot].into());
    }

    /// This unit as a side of the player's, `shift` away from it.
    pub fn side(&self, shift: [i32; 3]) -> Side {
        let vertices = self.room_vertices();
        let of = |who: Who| self.solids.iter().filter(|(id, _)| !self.cast.away(**id)).map(|(_, solid)| CollisionMesh::clone(solid)).chain([self.world.walls_by_a_block(who, &vertices).into_owned()]).collect();
        Side { shift, block: of(Who::Block), him: of(Who::Mover) }
    }

    /// Where the block that he holds stands, when the sides have to be told again.
    pub fn asks_for_sides(&self) -> Option<[i32; 3]> {
        let at = self.player_hold.and_then(|hold| self.blocks.get(&hold.block)).filter(|block| !block.moving())?.base();
        (self.sides.as_ref().is_none_or(|(told, _)| *told != at)).then_some(at)
    }

    pub fn tell_sides(&mut self, at: [i32; 3], sides: Vec<Side>) {
        self.sides = Some((at, sides));
    }

    /// Where a block at `at` can go when the floor ahead is of another unit.
    pub(super) fn way_beyond(&self, at: [i32; 3], axis: [i32; 2]) -> Way {
        let sides = self.sides.iter().flat_map(|(_, sides)| sides);
        Way::of(at, sides.filter_map(|side| side.ahead(at, axis, &side.block)).max())
    }

    /// Whether he can step on from `at` with it when the floor ahead is of another unit.
    pub(super) fn steps_beyond(&self, at: [i32; 3], axis: [i32; 2]) -> bool {
        let mut sides = self.sides.iter().flat_map(|(_, sides)| sides);
        sides.any(|side| blocks::he_goes(moved(at, side.shift.map(|part| -part)), axis, side.him.iter()) == (true, true))
    }
}

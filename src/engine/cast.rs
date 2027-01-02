//! What the scripts ask of the placed objects and monsters of a unit
//! (`docs/notes/live-scenes.md`).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::engine::lighting::Shine;
use crate::engine::live::LiveId;
use crate::engine::scenes::SceneClip;
use crate::object;

/// The flag of a placed record that hides it until a script shows it.
pub const HIDDEN: u32 = 0x80;
/// The flag of one that is not there until a script makes it.
pub const WAITS: u32 = 8;

/// What a script asks of an object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastOrder {
    /// Draw it, and let it be in the way.
    Draw(bool),
    Solid(bool),
    /// Put it there, or turn it about x, y and z, at once.
    Place([i32; 3]),
    /// That place is of the unit with this number, not of its own: it is there now.
    Visit(i16),
    Face([i16; 3]),
    /// Make a monster walk somewhere, or turn to an angle.
    Walk([i32; 3]),
    Turn(i16),
    /// A monster looks at a place, or wherever it likes.
    Look(Option<[i32; 3]>),
    /// Keep a monster from acting by itself, or let it.
    Take(bool),
    Clip(SceneClip),
    /// Stay at the frame it is at.
    Stop,
    /// Light it with another group of the level's lights, in the material or
    /// the spectral realm, or let the floor under it colour it or not.
    Light(u8),
    SpectralLight(u8),
    Floor(bool),
    /// Start this one of its own list of effects.
    Effect(u8),
    /// Push a block a square: 0 to +y, 1 to +x, 2 to -y, 3 to -x.
    Shove(u8),
    /// Make a monster twice as strong, or as it was.
    Strengthen(bool),
    /// Something that only one kind of monster understands.
    Tell(i32),
    /// Fire at the object of this record.
    FireAt(usize),
    /// Be gone: 2 and 5 in pieces, 1 as its header says, 6 at once.
    End(u8),
    /// A monster dies as if of this: 0 fire, 1 the sun, 2 water, 3 sound.
    Perish(u8),
    /// It may come back: that it is gone is forgotten.
    Forgive,
    /// Appear, if it is not there and may.
    Appear,
}

/// A clip an object plays by order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    pub clip: SceneClip,
    /// Ticks into it.
    pub ticks: u64,
    /// Tells a repeat of the same clip apart.
    pub serial: u64,
    stopped: bool,
}

/// An object as its scripts have it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    /// Not drawn, and in nobody's way.
    pub undrawn: bool,
    pub away: bool,
    /// It is not there yet: a script makes it.
    pub waits: bool,
    pub circled: bool,
    /// The realm it is of, `true` for the spectral one. Others are in both.
    pub realm: Option<bool>,
    pub taken: bool,
    /// The unit it is in, when a script put it in another one.
    pub visits: Option<i16>,
    pub playing: Option<Playing>,
    pub shine: Shine,
}

/// What the model says about an object before any script does: whether it is
/// drawn, and the clip it shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Manner {
    pub undrawn: bool,
    /// It feels Raziel run in circles around it.
    pub circled: bool,
    /// The realm it is of, `true` for the spectral one.
    pub realm: Option<bool>,
    pub shows: Shows,
    /// Its groups of the level's lights, in each realm.
    pub light: [u8; 2],
}

/// The clip of an object that no script has touched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Shows {
    /// What its state, or its monster's mind, says.
    #[default]
    Own,
    /// The first frame of its first clip.
    Still,
    Loop(usize),
}

impl Manner {
    /// Of the container `bytes` of a placed object.
    pub fn of(bytes: &[u8], acts: bool) -> Self {
        let flags = object::class_flags(bytes);
        let shows = match object::loops(bytes) {
            _ if acts || flags & object::UNANIMATED != 0 => Shows::Own,
            Some(clip) => Shows::Loop(clip),
            None => Shows::Still,
        };
        let realm = (flags & object::ONE_REALM != 0).then(|| object::header_flags(bytes) & object::SPECTRAL != 0);
        Self { undrawn: flags & object::UNDRAWN != 0, circled: flags & object::CIRCLED != 0, realm, shows, light: [0; 2] }
    }
}

/// The placed objects of a unit: who plays which record, and how it is.
#[derive(Debug, Clone, Default)]
pub struct Cast {
    roles: HashMap<usize, LiveId>,
    parts: BTreeMap<LiveId, Part>,
    /// The records whose object is dead, broken or taken.
    lost: BTreeSet<usize>,
    serial: u64,
}

impl Cast {
    /// The object of record `slot` is there now.
    pub fn enter(&mut self, slot: usize, id: LiveId, flags: u32, manner: Manner) {
        let hidden = flags & HIDDEN != 0;
        self.roles.insert(slot, id);
        self.takes_part(id, hidden, manner);
        if let Some(part) = self.parts.get_mut(&id).filter(|_| flags & WAITS != 0) {
            (part.waits, part.undrawn, part.away) = (true, true, true);
        }
    }

    /// One that no record places.
    pub fn born(&mut self, id: LiveId, manner: Manner) {
        self.takes_part(id, false, manner);
    }

    fn takes_part(&mut self, id: LiveId, hidden: bool, manner: Manner) {
        let shine = Shine { groups: manner.light, ..Shine::default() };
        let part = Part { undrawn: hidden || manner.undrawn, away: hidden, circled: manner.circled, realm: manner.realm, shine, ..Part::default() };
        self.parts.insert(id, part);
        let clip = match manner.shows {
            Shows::Own => return,
            Shows::Still => SceneClip { still: true, ..SceneClip::default() },
            Shows::Loop(clip) => SceneClip { clip, looping: true, ..SceneClip::default() },
        };
        self.play(id, clip);
    }

    /// The object of another unit's record comes here, or that of one of this
    /// unit, `slot`, comes back.
    pub fn join(&mut self, slot: Option<usize>, id: LiveId, part: Part) {
        self.roles.extend(slot.map(|slot| (slot, id)));
        self.parts.insert(id, part);
    }

    /// It is no more, here or anywhere.
    pub fn lose_one(&mut self, id: LiveId) {
        self.lost.extend(self.roles.iter().filter(|(_, role)| **role == id).map(|(slot, _)| *slot));
        self.leave(id);
    }

    pub fn lose(&mut self, slots: &BTreeSet<usize>) {
        self.lost.extend(slots);
    }

    pub fn forgive(&mut self, slot: usize) {
        self.lost.remove(&slot);
    }

    pub fn lost(&self) -> &BTreeSet<usize> {
        &self.lost
    }

    /// The records whose object is there.
    pub fn roles(&self) -> impl Iterator<Item = (usize, LiveId)> + '_ {
        self.roles.iter().map(|(slot, id)| (*slot, *id))
    }

    pub fn leave(&mut self, id: LiveId) {
        self.roles.retain(|_, role| *role != id);
        self.parts.remove(&id);
    }

    /// The object of a record.
    pub fn who(&self, slot: usize) -> Option<LiveId> {
        self.roles.get(&slot).copied()
    }

    /// Whether it is the object of some record.
    pub fn placed(&self, id: LiveId) -> bool {
        self.roles.values().any(|role| *role == id)
    }

    pub fn part(&self, id: LiveId) -> Option<&Part> {
        self.parts.get(&id)
    }

    pub fn undrawn(&self, id: LiveId) -> bool {
        self.parts.get(&id).is_some_and(|part| part.undrawn)
    }

    /// The record's object is gone for good, or no script has made it yet.
    pub fn absent(&self, slot: usize) -> bool {
        self.who(slot).map_or_else(|| self.lost.contains(&slot), |id| self.parts.get(&id).is_some_and(|part| part.waits))
    }

    pub fn away(&self, id: LiveId) -> bool {
        self.parts.get(&id).is_some_and(|part| part.away)
    }

    /// What feels him run in circles around it.
    pub fn circled(&self) -> impl Iterator<Item = LiveId> + '_ {
        self.parts.iter().filter(|(_, part)| part.circled && !part.away).map(|(id, _)| *id)
    }

    /// Whether a monster may act by itself.
    pub fn free(&self, id: LiveId) -> bool {
        self.parts.get(&id).is_none_or(|part| !part.taken && !part.away)
    }

    fn play(&mut self, id: LiveId, clip: SceneClip) {
        self.serial += 1;
        if let Some(part) = self.parts.get_mut(&id) {
            let stopped = clip.still;
            part.playing = Some(Playing { clip, ticks: 0, serial: self.serial, stopped });
        }
    }

    /// What is in another unit, and the number of that one.
    pub fn visitors(&self) -> impl Iterator<Item = (LiveId, i16)> + '_ {
        self.parts.iter().filter_map(|(id, part)| Some((*id, part.visits?)))
    }

    /// Do what an order says, but for the places.
    pub fn obey(&mut self, id: LiveId, order: CastOrder) {
        if let CastOrder::Clip(clip) = order {
            return self.play(id, clip);
        }
        let Some(part) = self.parts.get_mut(&id) else { return };
        if part.waits {
            // Nothing reaches what is not there but the order to be.
            if order == CastOrder::Appear {
                (part.waits, part.undrawn, part.away) = (false, false, false);
            }
            return;
        }
        match order {
            CastOrder::Draw(on) => part.undrawn = !on,
            CastOrder::Solid(on) => part.away = !on,
            CastOrder::Take(on) => part.taken = on,
            CastOrder::Place(_) => part.visits = None,
            CastOrder::Visit(unit) => part.visits = Some(unit),
            CastOrder::Light(group) => part.shine.groups[0] = group,
            CastOrder::SpectralLight(group) => part.shine.groups[1] = group,
            CastOrder::Floor(on) => part.shine.floor = on,
            CastOrder::Stop => {
                if let Some(playing) = &mut part.playing {
                    playing.stopped = true;
                }
            }
            _ => {}
        }
    }

    /// A monster goes back to what it does by itself.
    pub fn release(&mut self, id: LiveId) {
        if let Some(part) = self.parts.get_mut(&id) {
            part.playing = None;
        }
    }

    pub fn tick(&mut self) {
        for playing in self.parts.values_mut().filter_map(|part| part.playing.as_mut()) {
            playing.ticks += u64::from(!playing.stopped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTOR: LiveId = LiveId { index: 3, generation: 0 };

    fn cast(flags: u32, manner: Manner) -> Cast {
        let mut cast = Cast::default();
        cast.enter(7, ACTOR, flags, manner);
        cast
    }

    fn shown(cast: &Cast) -> (usize, u64) {
        let playing = cast.part(ACTOR).and_then(|part| part.playing.as_ref()).expect("a clip");
        (playing.clip.clip, playing.ticks)
    }

    #[test]
    fn an_object_stands_at_its_first_frame_until_a_script_moves_it() {
        let mut cast = cast(0, Manner { shows: Shows::Still, ..Manner::default() });
        cast.tick();
        assert_eq!(shown(&cast), (0, 0));
        cast.obey(ACTOR, CastOrder::Clip(SceneClip { clip: 2, looping: true, ..SceneClip::default() }));
        cast.tick();
        cast.tick();
        assert_eq!(shown(&cast), (2, 2));
        cast.obey(ACTOR, CastOrder::Stop);
        cast.tick();
        assert_eq!(shown(&cast), (2, 2), "it stays at that frame");
    }

    #[test]
    fn an_object_starts_with_the_light_of_its_record_and_scripts_change_it() {
        let mut lit = cast(0, Manner { light: [2, 1], ..Manner::default() });
        assert_eq!(lit.part(ACTOR).map(|part| part.shine), Some(Shine { groups: [2, 1], floor: true, ..Default::default() }));
        lit.obey(ACTOR, CastOrder::Light(4));
        lit.obey(ACTOR, CastOrder::SpectralLight(0));
        lit.obey(ACTOR, CastOrder::Floor(false));
        assert_eq!(lit.part(ACTOR).map(|part| part.shine), Some(Shine { groups: [4, 0], floor: false, ..Default::default() }));
    }

    #[test]
    fn one_that_waits_is_not_there_until_a_script_makes_it() {
        let mut waits = cast(WAITS, Manner::default());
        assert!(waits.absent(7) && waits.undrawn(ACTOR) && waits.away(ACTOR) && !waits.free(ACTOR));
        waits.obey(ACTOR, CastOrder::Draw(true));
        assert!(waits.undrawn(ACTOR), "nobody shows what is not there");
        waits.obey(ACTOR, CastOrder::Appear);
        assert!(!waits.absent(7) && !waits.undrawn(ACTOR) && !waits.away(ACTOR) && waits.free(ACTOR));
        waits.obey(ACTOR, CastOrder::Draw(false));
        waits.obey(ACTOR, CastOrder::Appear);
        assert!(waits.undrawn(ACTOR), "it is there already");
        waits.lose_one(ACTOR);
        assert!(waits.absent(7));
        waits.forgive(7);
        assert!(!waits.absent(7));
    }

    #[test]
    fn some_objects_move_by_themselves_and_monsters_do_as_they_think() {
        let mut waving = cast(0, Manner { shows: Shows::Loop(1), ..Manner::default() });
        waving.tick();
        assert_eq!(shown(&waving), (1, 1));
        assert_eq!(cast(0, Manner::default()).part(ACTOR).expect("there").playing, None);
    }

    #[test]
    fn a_record_can_hide_an_object_and_a_model_only_its_picture() {
        let hidden = cast(HIDDEN, Manner::default());
        assert_eq!((hidden.undrawn(ACTOR), hidden.away(ACTOR), hidden.free(ACTOR)), (true, true, false));
        let host = cast(0, Manner { undrawn: true, ..Manner::default() });
        assert_eq!((host.undrawn(ACTOR), host.away(ACTOR), host.free(ACTOR)), (true, false, true));
    }

    #[test]
    fn a_taken_monster_is_not_free_and_a_record_without_an_object_is_nobody() {
        let mut cast = cast(0, Manner::default());
        cast.obey(ACTOR, CastOrder::Take(true));
        assert!(!cast.free(ACTOR));
        cast.obey(ACTOR, CastOrder::Take(false));
        assert!(cast.free(ACTOR));
        assert_eq!((cast.who(7), cast.who(8)), (Some(ACTOR), None));
        cast.leave(ACTOR);
        assert_eq!(cast.who(7), None);
    }
}

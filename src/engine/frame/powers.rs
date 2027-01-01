//! Raziel uses the powers of the glyphs, and what their waves do
//! (`docs/notes/glyphs.md`).

use std::sync::Arc;

use super::{FrameState, Paced, PlayerClip, Stride};
use crate::engine::axis::UP;
use crate::engine::glows::Shape;
use crate::engine::glyphs::{self, Ring, Rite, Touched, Wave};
use crate::engine::hum;
use crate::engine::input::InputButton;
use crate::engine::live::LiveId;
use crate::engine::monster_hurt::Spell;
use crate::engine::perception;
use crate::engine::realm::Plane;
use crate::engine::scenes::PlayerOrder;
use crate::engine::shatter::Splinters;
use crate::engine::soundscape::Cue;
use crate::engine::swim::Swim;

/// The wave of force lifts a monster this much and throws it: across, and up.
const LIFTED: i32 = 0x78;
const THROWN: [i64; 2] = [100, 0x46];
/// The clip after the last one comes in over this many frames.
const LEAVES: u8 = 3;
/// The power of each button while that of the glyphs is held. The first one counts.
const SHORTCUTS: [(InputButton, usize); 7] = [
    (InputButton::Throw, glyphs::FIRE),
    (InputButton::Action, glyphs::STONE),
    (InputButton::Devour, glyphs::SOUND),
    (InputButton::Jump, glyphs::FORCE),
    (InputButton::Crouch, glyphs::WATER),
    (InputButton::Map, glyphs::SHIFT),
    (InputButton::Look, glyphs::SUNLIGHT),
];

impl FrameState {
    /// The ring he chooses a power from, while it is open.
    pub fn ring(&self) -> Option<&Ring> {
        self.ring.as_ref()
    }

    /// Whether he has a power. Everybody can shift.
    pub fn has_power(&self, slot: usize) -> bool {
        slot == glyphs::SHIFT || self.player_abilities & glyphs::ability(slot) != 0
    }

    /// Whether he has a power, it works here and he has its energy.
    pub fn is_ready(&self, slot: usize) -> bool {
        let here = slot == glyphs::SHIFT || self.realm.player_plane() == Plane::Material && self.player_swim.is_none();
        here && self.has_power(slot) && self.energy.now >= glyphs::cost(slot)
    }

    /// All buttons are let go because the game waits, not by the player.
    pub fn forgets_ring(&mut self) {
        self.ring_armed = false;
    }

    /// Nothing but his own hands keeps him from a power.
    fn can_use_powers(&self) -> bool {
        let free = self.player_rite.is_none() && self.gate().is_none() && self.puppet.is_none() && !self.frozen;
        free && self.realm.settled().is_some() && !self.player_health.dying()
    }

    /// While he holds the button of the glyphs, each of these uses a power at once, whatever
    /// he does, unless his hands hold something.
    fn shortcut(&self) -> Option<(InputButton, usize)> {
        let input = self.current_input;
        if !input.is_held(InputButton::Glyphs) || self.wave.is_some() || !self.can_use_powers() {
            return None;
        }
        let hands = self.player_use.is_none()
            && self.player_hold.is_none()
            && self.player_lift.is_none()
            && self.player_grip.is_none()
            && self.player_stab.is_none()
            && self.player_shove.is_none()
            && self.player_swim.as_ref().is_none_or(Swim::is_free);
        SHORTCUTS.into_iter().find(|(button, _)| input.is_pressed(*button)).filter(|(_, slot)| hands && self.is_ready(*slot))
    }

    /// The ring: while it is open the world stands still. Returns whether it does.
    pub(super) fn tick_ring(&mut self) -> bool {
        let Some(at) = self.player_position().filter(|_| self.guest_view.is_none()) else { return false };
        // The button opens and closes it when he lets it go.
        self.ring_armed |= self.current_input.is_pressed(InputButton::Glyphs);
        let asked = self.current_input.is_released(InputButton::Glyphs) && std::mem::take(&mut self.ring_armed);
        let Some(mut ring) = self.ring.take() else {
            if let Some((button, slot)) = self.shortcut() {
                self.current_input = self.current_input.without_press(button);
                (self.player_swing, self.told) = (None, None);
                self.drops_his_hands();
                // He lets go of what he hangs on, and off the ground he falls on meanwhile.
                self.let_go_of_wall |= self.player_climb.take().is_some() | self.player_ledge.take().is_some();
                (self.player_jump, self.player_drops, self.player_air_clip, self.player_glided) = (None, None, None, None);
                (self.player_flinch, self.blow_waits, self.player_slide) = (None, None, None);
                self.use_power(slot);
                return false;
            }
            let still = self.player_toss.is_none() && (self.free() || self.player_devour.is_none() && self.player_swim.as_ref().is_some_and(Swim::is_free));
            let ready = still && self.can_use_powers();
            if asked && ready && self.hears_hands() {
                self.told = Some(InputButton::Glyphs);
            }
            // On his way he comes to a stop first.
            if self.told == Some(InputButton::Glyphs) && (!ready || self.player_swim.is_some() || matches!(self.stride, Stride::Still)) {
                self.told = None;
                if !ready {
                    return false;
                }
                self.ring = Some(Ring::open());
                // In the water he floats then, also from its surface.
                if let (Some(swim), Some(swims)) = (&mut self.player_swim, self.player_moves.swims.as_ref()) {
                    swim.start_under(swims);
                }
                self.cue([Cue::ring_opens(at)]);
            }
            return self.ring.is_some();
        };
        if asked || self.puppet.is_some() {
            self.cue([Cue::ring_closes(at)]);
            return false;
        }
        ring.tick();
        if self.current_input.is_pressed(InputButton::Action) {
            if self.is_ready(ring.slot) && self.wave.is_none() {
                self.use_power(ring.slot);
                return false;
            }
            self.cue([Cue::ring_refuses(at)]);
        }
        let way = i64::from(self.current_input.stick()[0].signum());
        if way != 0 && ring.go(way, |slot| self.has_power(slot)) {
            self.cue([Cue::ring_turns(at)]);
        }
        self.ring = Some(ring);
        true
    }

    fn use_power(&mut self, slot: usize) {
        if slot == glyphs::SHIFT {
            self.shift_realm();
        }
        // Swimming, he has no clip for it.
        if self.player_swim.is_some() {
            return;
        }
        let moves = Arc::clone(&self.player_moves);
        let steps = moves.rites.get(slot - 1).map_or(&[][..], Vec::as_slice);
        self.climb_plays += steps.len() as u64;
        self.player_rite = Rite::start(slot, steps, self.climb_plays);
        self.hum = self.player_rite.as_ref().map(|rite| hum::Start::Power(rite.slot));
        (self.player_crouching, self.player_moving) = (false, false);
        self.hide_weapon(self.player_rite.is_some());
    }

    /// What he holds is not seen while he uses a power.
    fn hide_weapon(&mut self, hidden: bool) {
        if let Some(object) = self.player_held.and_then(|held| self.live.get_mut(held).ok()) {
            object.visible = !hidden;
        }
    }

    /// He uses a power. Returns whether he is doing it.
    pub(super) fn tick_rite(&mut self) -> bool {
        let Some(mut rite) = self.player_rite.take() else { return false };
        let moves = Arc::clone(&self.player_moves);
        let steps = moves.rites.get(rite.slot - 1).map_or(&[][..], Vec::as_slice);
        let (goes, over) = rite.tick(steps);
        if goes && let Some(at) = self.player_position() {
            self.wave = Wave::of(rite.slot, at);
            self.energy.pay(glyphs::cost(rite.slot));
            if rite.slot == glyphs::STONE {
                let (frames, percent) = glyphs::STONE_SHAKE;
                self.obey_scene(PlayerOrder::Shake(frames, percent));
            }
        }
        if over || self.player_health.dying() {
            self.hide_weapon(false);
        } else {
            self.player_rite = Some(rite);
        }
        true
    }

    pub(super) fn rite_clip(&self) -> Option<PlayerClip> {
        let rite = self.player_rite.as_ref()?;
        let gait = rite.gait(self.player_moves.rites.get(rite.slot - 1)?)?;
        let clip = if gait.looping { PlayerClip::looped(gait.clips[0], gait.blend) } else { PlayerClip::once(gait.clips[0], gait.blend) };
        let paced = Some(Paced { first: 0, clock: rite.clock(gait) });
        Some(PlayerClip { serial: rite.serial(), paced, sections: Some(gait.clips), leave_frames: LEAVES, ..clip })
    }

    /// The light of the wave.
    pub fn wave_light(&self) -> Option<Shape> {
        self.wave.as_ref()?.shape()
    }

    /// Whom the wave lit up since the last call.
    pub fn take_touched(&mut self) -> Vec<Touched> {
        std::mem::take(&mut self.touched)
    }

    /// Force lifts a monster that is `at` a place and throws it away from `from`.
    fn fling(&mut self, id: LiveId, at: [i32; 3], from: [i32; 3]) {
        if let Ok(object) = self.live.get_mut(id) {
            object.position[UP] += LIFTED;
        }
        self.throw_monster(id, perception::facing_toward(from, at) - 0x400, THROWN);
    }

    /// A bolt of Raziel, who is at `from`, has hit it: it is thrown as by the wave.
    pub(super) fn bolt_flings(&mut self, id: LiveId, at: [i32; 3], from: [i32; 3]) {
        let material = self.realm.player_plane() == Plane::Material;
        let Some(brain) = self.monsters.get_mut(&id).filter(|_| material) else { return };
        if brain.enchant(glyphs::FORCE, at, from) == Spell::Thrown {
            self.fling(id, at, from);
        }
    }

    /// The wave goes on, and does its work on what it comes to.
    pub(super) fn tick_wave(&mut self) {
        let Some(mut wave) = self.wave.take_if(|_| !self.frozen) else { return };
        // Its last tick still goes over the units around.
        if wave.over() {
            return;
        }
        wave.tick();
        self.meets_wave(&mut wave);
        self.wave = Some(wave);
    }

    /// His wave also goes over a unit beside his, which is `shift` away.
    pub(super) fn wave_beside(&mut self, unit: &mut Self, shift: [i32; 3]) {
        let Some(wave) = self.wave.as_mut().filter(|_| !self.frozen && self.ring.is_none()) else { return };
        wave.travels(shift);
        unit.meets_wave(wave);
        wave.travels(shift.map(|axis| -axis));
    }

    /// The wave does its work on what it comes to in this unit.
    fn meets_wave(&mut self, wave: &mut Wave) {
        let there = self.monsters.iter().filter(|(id, brain)| (self.reachable(brain) || self.awake(brain) && brain.lurk.is_hidden()) && !self.cast.away(**id));
        let there: Vec<_> = there.filter_map(|(&id, _)| Some((id, self.live.get(id).ok()?.position))).collect();
        let reached: Vec<_> = there.into_iter().filter(|&(id, at)| wave.reaches(self.who(id), at)).collect();
        for (id, at) in reached {
            let Some(brain) = self.monsters.get_mut(&id) else { continue };
            let spell = brain.enchant(wave.slot, at, wave.at);
            let lit = glyphs::light_on(wave.slot).zip(brain.light_bones()).filter(|_| matches!(spell, Spell::Burns | Spell::Writhes | Spell::Dazzled));
            // Without a window nobody takes them.
            if let Some((colour, along)) = lit.filter(|_| self.touched.len() < super::MAX_SOUND_ORDERS) {
                self.touched.push(Touched { id, along, colour });
            }
            match spell {
                Spell::Nothing | Spell::Writhes | Spell::Dazzled => {}
                Spell::Burns => {
                    let wound = brain.own_wound(id, super::WORLD_DROPS);
                    self.wound(wound);
                }
                Spell::Thrown => self.fling(id, at, wave.at),
            }
        }
        if wave.slot == glyphs::FIRE {
            let burn = self.touches.iter().filter(|(id, touch)| touch.burns && !self.cast.away(**id));
            let burn: Vec<_> = burn.filter_map(|(&id, _)| Some((id, self.live.get(id).ok().filter(|object| object.visible)?.position))).collect();
            for (id, _) in burn.into_iter().filter(|&(id, at)| wave.reaches(self.who(id), at)).collect::<Vec<_>>() {
                self.break_up(id, Splinters::PLAIN);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::frame::PlayerMoves;
    use crate::engine::frame::tests::{clip_of, run, tick, world_with_floor};
    use crate::engine::glyphs::{ability, FIRE, FORCE, SHIFT, SOUND, STONE, SUNLIGHT, WATER};
    use crate::engine::input::InputEvent;
    use crate::engine::live::LiveId;
    use crate::engine::monster_hurt::{Blow, DYING, PETRIFIED, STUNNED, THROWN as FLYING};
    use crate::engine::pickups::Energy;

    /// He has the powers of `slots`, with a monster 2000 ahead whose model has `flags`.
    fn with_powers(slots: &[usize], flags: u32) -> (FrameState, LiveId) {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.set_player_moves(PlayerMoves { rites: vec![glyphs::tests::rite(); 7], ..Default::default() });
        frame.player_abilities = slots.iter().map(|&slot| ability(slot)).sum();
        frame.energy = Energy { now: 20, most: 20 };
        tick(&mut frame, 0);
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position, object.class) = ("skinner".to_string(), [0, 2000, 0], crate::engine::class::RenderClass::Monster);
        let id = frame.live.spawn(object);
        let mut brain = crate::engine::monster_hurt::tests::wounded(flags);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].vulns = crate::monster_moves::Vulns { fire: 2, water: 3, sound: 1, ..Default::default() };
        frame.monsters.insert(id, brain);
        (frame, id)
    }

    fn press(frame: &mut FrameState, button: InputButton, at: u64) {
        frame.queue_input(InputEvent::press(button));
        tick(frame, at);
        frame.queue_input(InputEvent::release(button));
        tick(frame, at + 1);
    }

    /// The monster's state once the wave of `slot` has come to it.
    fn after(slot: usize, flags: u32) -> (FrameState, LiveId, i32) {
        let (mut frame, id) = with_powers(&[slot], flags);
        press(&mut frame, InputButton::Glyphs, 1);
        press(&mut frame, InputButton::Right, 3);
        assert_eq!(frame.ring().map(|ring| ring.slot), Some(slot));
        press(&mut frame, InputButton::Action, 5);
        assert_eq!((frame.ring(), clip_of(&frame)), (None, Some(112)));
        assert_eq!((frame.take_hum(), frame.take_hum()), (Some(hum::Start::Power(slot)), None));
        let mut at = 7;
        while frame.wave.is_none() {
            assert!(at < 60, "the wave goes out");
            tick(&mut frame, at);
            at += 1;
        }
        assert_eq!((frame.energy.now, clip_of(&frame)), (20 - glyphs::cost(slot), Some(195)));
        while frame.wave.is_some() && ![FLYING, PETRIFIED, STUNNED, DYING].contains(&frame.monsters[&id].state()) {
            tick(&mut frame, at);
            at += 1;
        }
        let state = frame.monsters[&id].state();
        (frame, id, state)
    }

    #[test]
    fn each_wave_does_its_own_to_a_vampire_and_a_human() {
        let states = [FORCE, STONE, SOUND, WATER, FIRE, SUNLIGHT].map(|slot| after(slot, 0x42).2);
        assert_eq!(states, [FLYING, PETRIFIED, STUNNED, STUNNED, DYING, DYING]);
        assert_eq!(after(FIRE, 8).2, DYING);
        assert!(![DYING, STUNNED].contains(&after(SUNLIGHT, 8).2), "the sun does nothing to a human");
        assert!(![DYING, STUNNED].contains(&after(WATER, 8).2));
    }

    #[test]
    fn water_and_sunlight_leave_a_light_on_what_they_hurt() {
        let light = |slot, flags| {
            let (mut frame, id, _) = after(slot, flags);
            let touched = frame.take_touched();
            assert!(touched.iter().all(|touched| touched.id == id) && frame.take_touched().is_empty());
            touched.iter().map(|touched| touched.colour).collect::<Vec<_>>()
        };
        assert_eq!((light(WATER, 0x42), light(SUNLIGHT, 0x42)), (vec![[0, 0, 0xFF]], vec![[0xFF; 3]]));
        assert!([FORCE, STONE, SOUND, FIRE].iter().all(|&slot| light(slot, 0x42).is_empty()), "fire has that of any fire");
        assert!(light(WATER, 8).is_empty() && light(SUNLIGHT, 8).is_empty(), "a human feels neither");
    }

    #[test]
    fn a_weapon_breaks_what_is_stone_and_a_hand_does_not() {
        let (mut frame, id, _) = after(STONE, 0x42);
        let at = frame.live.get(id).expect("it stands").position;
        let blow = Blow { from: [0; 3], damage: 0x9000, push_distance: 0, push_frames: 1, fire: false };
        assert!(!frame.struck(id, at, blow));
        assert_eq!(frame.monsters[&id].state(), PETRIFIED);
        assert!(frame.monsters.get_mut(&id).expect("it").smash());
        assert_eq!(frame.monsters[&id].state(), DYING);
    }

    #[test]
    fn the_world_stands_still_while_he_chooses() {
        let (mut frame, _) = with_powers(&[], 0x42);
        press(&mut frame, InputButton::Glyphs, 1);
        let before = frame.player_position();
        frame.queue_input(InputEvent::press(InputButton::Forward));
        run(&mut frame, 3, 30);
        assert_eq!((frame.player_position(), frame.ring().map(|ring| ring.slot)), (before, Some(SHIFT)));
        press(&mut frame, InputButton::Glyphs, 40);
        assert!(frame.ring().is_none());
        run(&mut frame, 42, 30);
        assert_ne!(frame.player_position(), before);
    }

    /// He holds the button of the glyphs and presses `button`.
    fn with_held(frame: &mut FrameState, button: InputButton) {
        frame.queue_input(InputEvent::press(InputButton::Glyphs));
        tick(frame, 1);
        assert!(frame.ring().is_none(), "only letting it go opens the ring");
        frame.queue_input(InputEvent::press(button));
        tick(frame, 2);
    }

    #[test]
    fn with_the_button_held_each_other_button_uses_a_power_at_once() {
        for (button, slot) in SHORTCUTS.into_iter().filter(|(_, slot)| *slot != SHIFT) {
            let (mut frame, _) = with_powers(&[FORCE, STONE, SOUND, WATER, FIRE, SUNLIGHT], 0x42);
            with_held(&mut frame, button);
            assert_eq!(frame.player_rite.as_ref().map(|rite| rite.slot), Some(slot), "{button:?}");
            assert!(frame.player_toss.is_none() && frame.player_jump.is_none() && frame.player_swing.is_none() && !frame.player_crouching);
            frame.queue_input(InputEvent::release(InputButton::Glyphs));
            run(&mut frame, 3, 4);
            assert!(frame.ring().is_none(), "he is still at it");
        }
        let (mut frame, _) = with_powers(&[], 0x42);
        with_held(&mut frame, InputButton::Map);
        assert!(frame.player_rite.is_some() && frame.realm.player_plane() == Plane::Spectral);
    }

    #[test]
    fn a_shortcut_ends_his_attack_and_without_the_power_the_button_does_its_own() {
        let (mut frame, _) = with_powers(&[STONE], 0x42);
        press(&mut frame, InputButton::Action, 1);
        frame.queue_input(InputEvent::press(InputButton::Glyphs));
        tick(&mut frame, 3);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 4);
        assert!(frame.player_rite.is_some() && frame.player_swing.is_none());

        let (mut frame, _) = with_powers(&[STONE], 0x42);
        with_held(&mut frame, InputButton::Jump);
        assert!(frame.player_rite.is_none() && frame.player_jump.is_some());
    }

    #[test]
    fn in_the_air_a_shortcut_works_as_he_falls() {
        let (mut frame, _) = with_powers(&[SOUND], 0x42);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        run(&mut frame, 1, 20);
        let height = |frame: &FrameState| frame.player_position().expect("player")[UP];
        let high = height(&frame);
        assert!(high > 0);
        frame.queue_input(InputEvent::press(InputButton::Glyphs));
        frame.queue_input(InputEvent::press(InputButton::Devour));
        frame.queue_input(InputEvent::press(InputButton::Forward));
        run(&mut frame, 21, 1);
        assert!(frame.player_rite.is_some() && frame.player_jump.is_none());
        let at = frame.player_position().expect("player");
        run(&mut frame, 22, 30);
        let now = frame.player_position().expect("player");
        assert!(now[UP] < high && now[..2] == at[..2] && frame.player_rite.is_some(), "{high} {now:?}");
        frame.queue_input(InputEvent::release(InputButton::Forward));
        run(&mut frame, 52, 60);
        assert_eq!(frame.player_position().map(|[.., z]| z), Some(0), "{now:?}");
        assert_eq!((frame.player_rite.is_none(), frame.player_grounded, frame.energy.now), (true, true, 16));
    }

    #[test]
    fn a_pause_does_not_open_the_ring() {
        let (mut frame, _) = with_powers(&[], 0x42);
        frame.queue_input(InputEvent::press(InputButton::Glyphs));
        tick(&mut frame, 1);
        frame.forgets_ring();
        frame.queue_input(InputEvent::release(InputButton::Glyphs));
        run(&mut frame, 2, 4);
        assert!(frame.ring().is_none());
    }

    #[test]
    fn without_energy_he_uses_none() {
        let (mut frame, _) = with_powers(&[SUNLIGHT], 0x42);
        frame.energy.now = 9;
        press(&mut frame, InputButton::Glyphs, 1);
        press(&mut frame, InputButton::Left, 3);
        press(&mut frame, InputButton::Action, 5);
        assert_eq!(frame.ring().map(|ring| ring.slot), Some(SUNLIGHT), "it stays open");
        assert!(frame.player_rite.is_none());
    }
}

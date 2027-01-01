//! He faces an enemy: his stance, the steps around it, the dodges and the lunge
//! (`docs/notes/facing-an-enemy.md`).

use super::afar::Who;
use super::*;
use crate::player_moves::{LUNGE, STANCE};

/// An enemy counts this near along the floor, and this far over or under him.
const NEAR: i64 = 0x780;
const LEVEL: i32 = 0x200;
/// So many ticks after the button is let go he turns away from it: 6 frames.
const LETS_GO: u8 = 12;
/// How far he turns to it in a tick, and to the stick while he steps.
const TURN: i64 = 0x40;
const STEP_TURN: i64 = 0x20;
/// The stick goes ahead or back up to these angles from the enemy.
const AHEAD: i64 = 0x180;
const BACK: i64 = 0x600;
/// What he steps toward: the enemy, to his right, back, to his left. How far
/// his body is turned from the way he goes, so that it looks at the enemy.
const TURNED: [i64; 4] = [0, 0x400, 0x800, -0x400];
/// The first blow on the run turns him to an enemy for 4 frames, if it is no
/// farther than this from his front.
const HOMES: u8 = 8;
const IN_FRONT: i64 = 0x2AB;

/// The enemy that he faces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Foe {
    pub(super) target: Option<Who>,
    /// The one he faced before: another press of the button takes another one.
    last: Option<Who>,
    /// Ticks since the button was let go.
    free: u8,
    /// Ticks left in which a blow on the run takes him to the enemy.
    homes: u8,
}

impl Foe {
    /// Who was `was` is `is` now.
    pub(super) fn goes(&mut self, was: Who, is: Who) {
        for one in [&mut self.target, &mut self.last] {
            if *one == Some(was) {
                *one = Some(is);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Stand,
    Walk(usize),
    Dodge(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stance {
    step: Step,
    play: Play,
}

/// Which way the stick goes, `aside` from the enemy.
fn way(aside: i64) -> usize {
    match aside {
        _ if aside.abs() < AHEAD => 0,
        _ if aside.abs() >= BACK => 2,
        _ if aside < 0 => 1,
        _ => 3,
    }
}

impl FrameState {
    /// Look for the enemy to face: the nearest one, and then the same one while the
    /// button is held.
    pub(super) fn tick_foe(&mut self) {
        let held = self.current_input.is_held(InputButton::Sneak);
        let before = self.foe;
        if held {
            self.foe.free = 0;
        } else {
            if before.free == 0 {
                self.foe.last = before.target;
            }
            self.foe.free = before.free.saturating_add(1).min(LETS_GO);
            if self.foe.free == LETS_GO {
                (self.foe.target, self.foe.last) = (None, None);
                return;
            }
        }
        let near = self.near_foes();
        let pressed = held && before.free > 0;
        let stays = self.foe.target.filter(|target| !pressed && near.iter().any(|(_, id)| id == target));
        let other = |(_, id): &&(i64, Who)| Some(*id) != self.foe.last || !pressed;
        self.foe.target = stays.or_else(|| near.iter().find(other).map(|(_, id)| *id));
    }

    /// The enemies that are near enough, the nearest one first.
    fn near_foes(&self) -> Vec<(i64, Who)> {
        let Some(at) = self.player_position() else { return Vec::new() };
        let mut near: Vec<_> = self
            .foes()
            .filter_map(|(who, there, _)| {
                let [x, y, z] = [0, 1, 2].map(|axis| i64::from(there[axis]) - i64::from(at[axis]));
                let along = crate::engine::player_health::approx_distance(x, y);
                (along < NEAR && z.abs() < i64::from(LEVEL)).then_some((x * x + y * y + z * z, who))
            })
            .collect();
        near.sort_unstable();
        near
    }

    /// Where the enemy is that he faces.
    pub(super) fn foe_at(&self) -> Option<[i32; 3]> {
        self.place_of(self.foe.target?)
    }

    fn place_of(&self, who: Who) -> Option<[i32; 3]> {
        let there = self.afar.iter().find(|afar| afar.who == who).map(|afar| afar.at);
        let own = || {
            let at = self.live.get(who.id).ok()?.position;
            self.monsters.get(&who.id).map_or(Some(at), |brain| brain.faced(at))
        };
        there.or_else(|| own().filter(|_| who == self.who(who.id)))
    }

    /// The angle to the enemy he faces.
    fn toward_foe(&self) -> Option<i64> {
        self.toward(self.foe.target?)
    }

    fn toward(&self, who: Who) -> Option<i64> {
        let there = self.place_of(who)?;
        Some((perception::facing_toward(self.player_position()?, there) - 0x400) & 0xfff)
    }

    /// A blow on the run begins: with an enemy near, the stick lets go of him.
    pub(super) fn begin_homing(&mut self) {
        self.foe.homes = if self.near_foes().is_empty() { 0 } else { HOMES };
    }

    /// Where he runs in this tick with the stick at `stick`: a blow on the run
    /// takes him to the nearest enemy, if that one is before him.
    pub(super) fn homing(&mut self, stick: Option<i64>) -> Option<i64> {
        let running = self.player_swing.as_ref().is_some_and(|swing| swing.running());
        let (Some(facing), Some(_)) = (self.player_facing.filter(|_| running && self.foe.homes > 0), stick) else {
            self.foe.homes = 0;
            return stick;
        };
        self.foe.homes -= 1;
        let toward = self.near_foes().first().and_then(|(_, id)| self.toward(*id));
        let toward = toward.filter(|toward| angle_diff(facing, *toward).abs() < IN_FRONT);
        self.player_facing = Some(toward.map_or(facing, |toward| approach(facing, toward, TURN)));
        self.player_facing
    }

    /// While the button is held a blow turns him to the enemy. Returns whether
    /// there is one.
    pub(super) fn turn_to_foe(&mut self) -> bool {
        let Some(toward) = self.toward_foe().filter(|_| self.current_input.is_held(InputButton::Sneak)) else { return false };
        self.player_facing = Some(approach(self.player_facing.unwrap_or(toward), toward, TURN));
        true
    }

    /// Where his body looks. Stepping around an enemy it is not where he goes.
    pub(super) fn body_facing(&self) -> Option<i64> {
        let turned = match self.player_stance.map(|stance| stance.step) {
            Some(Step::Walk(way)) => TURNED[way],
            _ => 0,
        };
        self.player_facing.map(|facing| (facing + turned) & 0xfff)
    }

    /// How far his chest turns to the left on his hips, to look at the enemy.
    pub fn chest_turn(&self) -> i64 {
        let steps = self.player_stance.is_some_and(|stance| matches!(stance.step, Step::Walk(_)));
        let toward = self.toward_foe().filter(|_| steps);
        toward.zip(self.body_facing()).map_or(0, |(toward, body)| angle_diff(body, toward))
    }

    /// Whether he faces an enemy in this tick, if he is not `busy`.
    pub(super) fn takes_stance(&mut self, busy: bool) -> bool {
        self.tick_foe();
        let button = self.current_input.is_held(InputButton::Sneak) || self.player_stance.is_some();
        let can = !busy && button && self.free() && !self.is_low() && self.puppet.is_none() && !self.player_health.dying();
        let moves = Arc::clone(&self.player_moves);
        let Some(clips) = moves.stances.as_ref().filter(|_| can && self.foe.target.is_some()) else {
            self.leave_stance();
            return false;
        };
        let strikes = self.current_input.is_pressed(InputButton::Action) && !self.action_taken;
        if strikes || self.current_input.is_pressed(InputButton::Crouch) {
            self.leave_stance();
            if !strikes {
                self.sink();
            }
            return false;
        }
        if self.player_stance.is_none() {
            self.player_carry = [0; 2];
            let play = self.stance_play(&clips.stand);
            self.player_stance = Some(Stance { step: Step::Stand, play });
        }
        true
    }

    fn leave_stance(&mut self) {
        self.player_facing = self.body_facing();
        self.player_stance = None;
    }

    fn stance_play(&mut self, gait: &crate::player_moves::Gait) -> Play {
        self.climb_plays += 1;
        Play::new(gait.clips[0], &gait.motion, gait.looping, self.climb_plays)
    }

    /// One tick of it: the stick takes him around the enemy, and the jump button
    /// makes him jump away from it or at it. Returns his step.
    pub(super) fn tick_stance(&mut self, stick: Option<i64>) -> Option<[i32; 2]> {
        let moves = Arc::clone(&self.player_moves);
        let clips = moves.stances.as_ref()?;
        let toward = self.toward_foe()?;
        let mut stance = self.player_stance?;
        match (stance.step, stick) {
            (Step::Dodge(_), _) => self.player_facing = Some(toward),
            (step, None) => {
                if step != Step::Stand {
                    self.player_facing = self.body_facing();
                    stance = Stance { step: Step::Stand, play: self.stance_play(&clips.stand) };
                }
                self.turn_to_foe();
            }
            (step, Some(stick)) => {
                let way = way(angle_diff(toward, stick));
                if step != Step::Walk(way) {
                    stance = Stance { step: Step::Walk(way), play: self.stance_play(&clips.walks[way]) };
                    self.player_facing = Some(stick);
                } else if !self.current_input.is_pressed(InputButton::Jump) {
                    self.player_facing = self.player_facing.map(|facing| approach(facing, stick, STEP_TURN));
                } else if way == 0 {
                    self.leave_stance();
                    self.start_swing(LUNGE);
                    return Some([0; 2]);
                } else {
                    self.player_facing = Some(toward);
                    stance = Stance { step: Step::Dodge(way), play: self.stance_play(&clips.dodges[way - 1]) };
                }
            }
        }
        let gait = match stance.step {
            Step::Stand => &clips.stand,
            Step::Walk(way) => &clips.walks[way],
            Step::Dodge(way) => &clips.dodges[way - 1],
        };
        let travel = stance.play.advance(&gait.motion);
        let step = self.carry(travel);
        if stance.play.ended && matches!(stance.step, Step::Dodge(_)) {
            stance = Stance { step: Step::Stand, play: self.stance_play(&clips.stand) };
        }
        self.player_stance = Some(stance);
        Some(step)
    }

    pub(super) fn stance_clip(&self) -> Option<PlayerClip> {
        let stance = self.player_stance?;
        let clips = self.player_moves.stances.as_ref()?;
        let gait = match stance.step {
            Step::Stand => &clips.stand,
            Step::Walk(way) => &clips.walks[way],
            Step::Dodge(way) => &clips.dodges[way - 1],
        };
        // With something in hand his chest stays in the stance while he steps.
        let armed = self.in_hand().and_then(|armed| armed.get(&STANCE)).filter(|_| !matches!(stance.step, Step::Dodge(_)));
        let sections = armed.map(|&[chest, head]| [gait.clips[0], chest, head]);
        let clip = PlayerClip { looping: gait.looping, leave_frames: 3, ..PlayerClip::once(gait.clips[0], gait.blend) };
        Some(PlayerClip { serial: stance.play.serial(), sections, ..clip })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{tick, world_with_floor};
    use super::*;
    use crate::engine::player_attack::tests::moves;
    use crate::monster_moves::MonsterClip;
    use crate::player_moves::{Gait, Stances};

    /// He holds the button, with a monster 1000 ahead of him along `+Y`.
    pub fn facing() -> (FrameState, LiveId) {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        let gait = |clip: usize, looping: bool, [x, y]: [i32; 2]| Gait {
            clips: [clip; 3],
            blend: 0,
            looping,
            motion: MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: (0..=8).map(|key| [x * key, y * key, 0]).collect() },
        };
        let stances = Stances {
            stand: gait(55, true, [0, 0]),
            walks: [12, 15, 13, 14].map(|clip| gait(clip, true, [0, -30])),
            dodges: [gait(93, false, [-80, 0]), gait(91, false, [0, 80]), gait(92, false, [80, 0])],
        };
        let mut combos = moves();
        combos.combos[LUNGE] = combos.combos[0].clone();
        combos.stances = Some(stances);
        frame.set_player_moves(combos);
        tick(&mut frame, 0);
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position, object.class) = ("skinner".to_string(), [0, 1000, 0], crate::engine::class::RenderClass::Monster);
        let id = frame.live.spawn(object);
        frame.monsters.insert(id, crate::engine::monster_hurt::tests::wounded(0x42));
        frame.frozen = true;
        (frame.player_facing, frame.camera) = (Some(1024), None);
        frame.queue_input(InputEvent::press(InputButton::Sneak));
        tick(&mut frame, 1);
        (frame, id)
    }

    fn shown(frame: &FrameState) -> Option<usize> {
        frame.player_clip().map(|clip| clip.clip)
    }

    #[test]
    fn the_stick_takes_him_around_the_enemy_and_he_looks_at_it() {
        let (mut frame, _) = facing();
        assert_eq!((shown(&frame), frame.player_facing), (Some(55), Some(1024)));
        frame.queue_input(InputEvent::press(InputButton::Right));
        (2..6).for_each(|index| tick(&mut frame, index));
        assert_eq!((shown(&frame), frame.body_facing()), (Some(15), Some(1024)), "his hips look at it");
        assert!(frame.player_position().unwrap()[0] > 20 && frame.chest_turn() >= 0 && !frame.player_moving);
        frame.queue_input(InputEvent::release(InputButton::Right));
        tick(&mut frame, 6);
        assert_eq!(shown(&frame), Some(55));
        frame.queue_input(InputEvent::release(InputButton::Sneak));
        (7..18).for_each(|index| tick(&mut frame, index));
        assert_eq!(shown(&frame), Some(55), "for 6 frames");
        (18..20).for_each(|index| tick(&mut frame, index));
        assert_ne!(shown(&frame), Some(55));
    }

    #[test]
    fn the_jump_button_dodges_or_lunges() {
        for (stick, clip) in [(InputButton::Right, 93), (InputButton::Back, 91), (InputButton::Left, 92), (InputButton::Forward, 132)] {
            let (mut frame, _) = facing();
            frame.queue_input(InputEvent::press(stick));
            (2..5).for_each(|index| tick(&mut frame, index));
            frame.queue_input(InputEvent::press(InputButton::Jump));
            tick(&mut frame, 5);
            assert_eq!(shown(&frame), Some(clip));
            assert!(frame.player_jump.is_none());
            let was = frame.player_position().unwrap();
            (6..16).for_each(|index| tick(&mut frame, index));
            let at = frame.player_position().unwrap();
            let aside = [at[0] - was[0], at[1] - was[1]];
            match stick {
                InputButton::Right => assert!(aside[0] > 100, "{aside:?}"),
                InputButton::Left => assert!(aside[0] < -100, "{aside:?}"),
                InputButton::Back => assert!(aside[1] < -100, "{aside:?}"),
                _ => {}
            }
        }
    }

    #[test]
    fn a_blow_on_the_run_takes_him_to_the_enemy_before_him() {
        // He runs along +X and strikes with the enemy that far to his left.
        let turned = |at: [i32; 3], ticks: u64| {
            let (mut frame, id) = facing();
            frame.queue_input(InputEvent::release(InputButton::Sneak));
            tick(&mut frame, 2);
            frame.queue_input(InputEvent::press(InputButton::Right));
            (3..18).for_each(|index| tick(&mut frame, index));
            let here = frame.player_position().unwrap();
            frame.live.get_mut(id).unwrap().position = [here[0] + at[0], here[1] + at[1], 0];
            frame.player_facing = Some(0);
            assert!(frame.player_moving && frame.player_stance.is_none());
            frame.queue_input(InputEvent::press(InputButton::Action));
            (18..18 + ticks).for_each(|index| tick(&mut frame, index));
            assert!(frame.player_swing.as_ref().is_some_and(|swing| swing.running()));
            angle_diff(0, frame.player_facing.unwrap())
        };
        assert_eq!(turned([1500, 700, 0], 2), 0x80, "by 0x40 in a tick");
        let there = turned([1500, 700, 0], 8);
        // 25 degrees, and a little more for each step that he has gone.
        assert!((284..360).contains(&there), "{there}");
        assert_eq!(turned([0, 1000, 0], 8), 0, "it is not before him");
        assert_eq!(turned([3000, 700, 0], 8), 0, "it is too far");
    }

    #[test]
    fn a_blow_starts_from_the_stance_and_another_press_faces_another_enemy() {
        let (mut frame, first) = facing();
        let mut object = frame.live.get(first).expect("live").clone();
        object.position = [1500, 0, 0];
        let second = frame.live.spawn(object);
        frame.monsters.insert(second, crate::engine::monster_hurt::tests::wounded(0x42));
        tick(&mut frame, 2);
        assert_eq!(frame.foe.target, Some(frame.who(first)), "it keeps the one it has");
        frame.queue_input(InputEvent::release(InputButton::Sneak));
        tick(&mut frame, 3);
        frame.queue_input(InputEvent::press(InputButton::Sneak));
        tick(&mut frame, 4);
        assert_eq!(frame.foe.target, Some(frame.who(second)));
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 5);
        assert!(frame.player_swing.is_some() && frame.player_stance.is_none());
        (6..12).for_each(|index| tick(&mut frame, index));
        assert!(frame.player_facing.is_some_and(|facing| facing < 1024), "he turns to it while he strikes");
    }
}

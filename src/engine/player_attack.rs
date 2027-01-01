//! Raziel's attack state (`docs/notes/player-combat.md` section 2): which
//! record of a combo he plays, when the next one starts and how far the clip
//! carries him.

use crate::engine::weapons::{Weapon, BURNS};
use crate::engine::frame::PlayerClip;
use crate::engine::monster_fight::Play;
use crate::engine::monster_hurt::Blow;
use crate::player_moves::{AttackClip, PlayerAttack, PlayerMoves, TrailRecord, RUNNING};

/// One attack in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swing {
    combo: usize,
    step: usize,
    play: Play,
    /// A press came in time: the next attack of the combo follows.
    queued: bool,
    /// A jump was asked for: it starts when the hands are done.
    pub jump: bool,
    /// This record has hit something.
    landed: bool,
}

/// What one tick of an attack does.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SwingTick {
    /// The clip's travel in the model's frame.
    pub travel: [i32; 3],
    /// The attack is over.
    pub over: bool,
}

impl Swing {
    /// Start a combo. `None` without its data.
    pub fn start(moves: &PlayerMoves, combo: usize, serial: u64) -> Option<Self> {
        let play = play(moves, combo, 0, serial)?;
        Some(Self { combo, step: 0, play, queued: false, jump: false, landed: false })
    }

    fn record<'a>(&self, moves: &'a PlayerMoves) -> Option<(&'a PlayerAttack, &'a AttackClip)> {
        let attack = moves.step(self.combo, self.step)?;
        Some((attack, moves.clips.get(&attack.clip)?))
    }

    /// On the run only the torso attacks; the legs go on.
    pub fn running(&self) -> bool {
        self.combo >= RUNNING
    }

    /// Whether the hands are done, so that he can turn and jump again.
    pub fn spent(&self, moves: &PlayerMoves) -> bool {
        self.record(moves).is_some_and(|(_, clip)| clip.spent(self.play.time()))
    }

    /// One tick. `pressed` is the attack button, `stick` whether he is steered.
    pub fn tick(&mut self, moves: &PlayerMoves, pressed: bool, stick: bool) -> SwingTick {
        let Some((attack, clip)) = self.record(moves) else {
            return SwingTick { over: true, ..SwingTick::default() };
        };
        self.queued |= pressed && self.play.time() >= attack.accept * 100;
        let travel = self.play.advance(&clip.motion);
        let follows = self.queued && self.play.time() >= attack.follow * 100;
        let ended = self.play.ended;
        if !follows && !ended {
            return SwingTick { travel, over: false };
        }
        // A clip that ends with a press waiting goes on only when the combo has
        // another record, and on the run only while he is steered. Between the
        // clips a combo wraps to its second record.
        let last = moves.step(self.combo, self.step + 1).is_none();
        let goes_on = follows || (self.queued && !last && (!self.running() || stick));
        let next = if last { 1 } else { self.step + 1 };
        match play(moves, self.combo, next, self.play.serial() + 1).filter(|_| goes_on) {
            Some(play) => {
                (self.step, self.play, self.queued, self.landed) = (next, play, false, false);
                SwingTick { travel, over: false }
            }
            None => SwingTick { travel, over: true },
        }
    }

    pub fn serial(&self) -> u64 {
        self.play.serial()
    }

    /// The spheres of the hands that can hit now, in the model's frame, until
    /// one lands.
    pub fn hands(&self, moves: &PlayerMoves) -> Vec<([i32; 3], i32)> {
        let Some((_, clip)) = self.record(moves).filter(|_| !self.landed) else { return Vec::new() };
        let time = self.play.time();
        let open = clip.open_hands(time);
        (0..2)
            .filter(|hand| open & 1 << hand != 0)
            .filter_map(|hand| Some((clip.hand_at(hand, time)?, moves.hand_radius[hand])))
            .collect()
    }

    /// The spheres of a held weapon that can hit now, in the model's frame,
    /// until one lands: those of the segments the open hands turn on.
    pub fn edges(&self, moves: &PlayerMoves, weapon: &Weapon) -> Vec<([i32; 3], i32)> {
        let Some((_, clip)) = self.record(moves).filter(|_| !self.landed) else { return Vec::new() };
        let time = self.play.time();
        let open = clip.open_hands(time);
        weapon
            .edges
            .iter()
            .filter(|edge| edge.hands & open != 0)
            .filter_map(|edge| Some((clip.held_at(edge.centre, time)?, edge.radius)))
            .collect()
    }

    /// The same for the blade of the Soul Reaver, which any hand turns on.
    pub fn blade(&self, moves: &PlayerMoves) -> Vec<([i32; 3], i32)> {
        let Some((_, clip)) = self.record(moves).filter(|_| !self.landed) else { return Vec::new() };
        let time = self.play.time();
        let blade = moves.blade.as_ref().filter(|_| clip.open_hands(time) != 0);
        blade.into_iter().flat_map(|blade| &blade.spheres).filter_map(|&(centre, radius)| Some((clip.blade_at(centre, time)?, radius))).collect()
    }

    /// The bone of sphere `index` of [`Self::edges`].
    pub fn edge_bone(&self, moves: &PlayerMoves, weapon: &Weapon, index: usize) -> Option<usize> {
        let open = self.record(moves)?.1.open_hands(self.play.time());
        weapon.edges.iter().filter(|edge| edge.hands & open != 0).nth(index).map(|edge| edge.bone)
    }

    /// The bones of the bare hands that draw blood when the attack lands.
    pub fn bleeding_hands(&self, moves: &PlayerMoves) -> Vec<usize> {
        let hands = self.record(moves).map_or(0, |(attack, _)| attack.hands);
        (0..2).filter(|hand| hands & 1 << hand != 0).map(|hand| crate::player_moves::HAND_BONES[hand]).collect()
    }

    /// Which attack of its combo this is, from 0.
    pub fn step(&self) -> usize {
        self.step
    }

    /// What the attack does to the first body it meets. It hits no more.
    /// With a weapon in hand the damage is the weapon's, scaled by the
    /// attack's; the push stays the attack's.
    pub fn land(&mut self, moves: &PlayerMoves, from: [i32; 3], weapon: Option<&Weapon>) -> Option<Blow> {
        self.landed = true;
        let (attack, _) = self.record(moves)?;
        let damage = weapon.map_or(attack.damage, |weapon| weapon.damage(attack.damage));
        Some(Blow { from, damage, push_distance: attack.push_distance, push_frames: attack.push_frames, fire: false })
    }

    /// The light that this attack leaves. A weapon that burns gives it the
    /// colours of fire.
    pub fn trail(&self, moves: &PlayerMoves, weapon: Option<&Weapon>) -> Option<TrailRecord> {
        let mut trail = self.record(moves)?.0.trail;
        if weapon.is_some_and(|weapon| weapon.kind & BURNS != 0 && weapon.lit) {
            trail.colours = moves.fire_trail;
        }
        Some(trail)
    }

    /// The clip to show.
    pub fn clip(&self, moves: &PlayerMoves) -> Option<PlayerClip> {
        let (attack, _) = self.record(moves)?;
        Some(PlayerClip {
            clip: attack.clip,
            interp_frames: attack.blend,
            looping: false,
            leave_frames: attack.leave,
            serial: self.play.serial(),
            torso: self.running(),
            sections: None,
            kept: false,
            paced: None, chest: None,
        })
    }
}

fn play(moves: &PlayerMoves, combo: usize, step: usize, serial: u64) -> Option<Play> {
    let attack = moves.step(combo, step)?;
    Some(Play::new(attack.clip, &moves.clips.get(&attack.clip)?.motion, false, serial))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_burning_torch_leaves_a_trail_of_its_own_colours() {
        let moves = moves();
        let swing = Swing::start(&moves, STANDING, 1).unwrap();
        let bare = swing.trail(&moves, None).unwrap();
        assert_eq!((bare.bones, bare.colours), ([30, 33], [[0x10, 0x80, 0xFF]; 2]));
        let torch = |lit| Weapon {
            kind: 0x21, damage: 0, alt_damage: 0, class: 2, push: [0; 2], lit, light: None, glow: 0, segments: [0; 3], splinters: None, grip: [0; 3], shape: Default::default(), edges: Vec::new(),
        };
        assert_eq!(swing.trail(&moves, Some(&torch(false))), Some(bare));
        assert_eq!(swing.trail(&moves, Some(&torch(true))).unwrap().colours, [[0x32; 3]; 2]);
    }
    use crate::monster_moves::MonsterClip;
    use crate::player_moves::{TrailRecord, STANDING};

    /// Two combos of 10-frame clips: three standing records and, on the run,
    /// two that alternate. The second standing clip lunges 100 ahead.
    pub(crate) fn moves() -> PlayerMoves {
        let attack = |clip, accept, follow| PlayerAttack {
            clip, blend: 0, leave: 3, follow, accept, push_frames: 10, push_distance: 200, damage: 0x1000, hands: 1, trail: TrailRecord { bones: [30, 33], lasts: Some(7), stays: 4, gone: 0x800, colours: [[0x10, 0x80, 0xFF]; 2] },
        };
        let clip = |travel: i32| AttackClip {
            motion: MonsterClip {
                speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100,
                root: (0..=10).map(|key| [0, -travel * key / 10, 0]).collect(),
            },
            switches: vec![(100, 1, true), (500, 1, false)],
            hands: [vec![[0, -200, 300]; 10], vec![[0, 0, 300]; 10]],
            held: vec![[[0x1000, 0, 0, 0], [0, 0x1000, 0, -200], [0, 0, 0x1000, 300]]; 10],
            arm: vec![[[0x1000, 0, 0, 0], [0, 0, 0x1000, -50], [0, -0x1000, 0, 300]]; 10],
        };
        let mut combos = vec![Vec::new(); 11];
        combos[STANDING] = vec![attack(132, 1, 8), attack(133, 2, 8), attack(134, 20, 15)];
        combos[RUNNING] = vec![attack(139, 1, 8), attack(223, 1, 8)];
        let clips = [(132, 0), (133, 100), (134, 0), (139, 0), (223, 0)];
        PlayerMoves {
            combos,
            fire_trail: [[0x32; 3]; 2],
            clips: clips.map(|(index, travel)| (index, clip(travel))).into(),
            hand_radius: [47; 2],
            fidget_ticks: 0,
            grab_ticks: 0,
            lean_ticks: 0,
            shove_ticks: 0,
            flip_ticks: 0,
            tip_ticks: 0,
            gaits: None,
            climbs: None,
            ledges: None,
            shoves: None,
            swims: None,
            devours: None,
            grips: None,
            lifts: Vec::new(),
            drops: Vec::new(),
            lays: Vec::new(), opens: Default::default(),
            sinks: Vec::new(),
            stab: None,
            tosses: Vec::new(),
            force: None,
            rites: Vec::new(),
            shot: None,
            torch: None,
            missed: [None, None],
            flinches: [None, None],
            bodies: Vec::new(),
            stances: None,
            armed: Default::default(),
            reave: None,
            blade: None,
            hand: [0; 3],
            wrist: 0,
            pelvis: 0,
        }
    }

    /// The clips shown for `ticks` ticks while the button is tapped every tick
    /// (or only at the start), and whether it ended.
    fn run(combo: usize, mash: bool, ticks: usize) -> (Vec<usize>, bool) {
        let moves = moves();
        let mut swing = Swing::start(&moves, combo, 1).expect("swing");
        let mut shown = vec![132 + if combo == RUNNING { 7 } else { 0 }];
        for _ in 0..ticks {
            if swing.tick(&moves, mash, true).over {
                return (shown, true);
            }
            let clip = swing.clip(&moves).expect("clip").clip;
            if shown.last() != Some(&clip) {
                shown.push(clip);
            }
        }
        (shown, false)
    }

    #[test]
    fn a_combo_goes_on_only_while_the_button_is_pressed_in_time() {
        assert_eq!(run(STANDING, false, 100), (vec![132], true), "one press, one attack");
        assert_eq!(run(STANDING, true, 100), (vec![132, 133, 134], true), "the third accepts no press");
        let (shown, over) = run(RUNNING, true, 60);
        assert_eq!((shown, over), (vec![139, 223], false), "it wraps to the second record");
    }

    #[test]
    fn only_the_hand_the_clip_switches_on_hits_and_only_once() {
        let moves = moves();
        let mut swing = Swing::start(&moves, STANDING, 1).expect("swing");
        assert_eq!(swing.hands(&moves), [], "frame 0");
        for _ in 0..4 {
            swing.tick(&moves, false, false);
        }
        assert_eq!(swing.hands(&moves), [([0, -200, 300], 47)]);
        let blow = swing.land(&moves, [1, 2, 3], None).expect("blow");
        assert_eq!((blow.from, blow.damage, blow.push_distance), ([1, 2, 3], 0x1000, 200));
        assert_eq!(swing.hands(&moves), []);
    }

    #[test]
    fn the_next_attack_waits_for_its_frame() {
        let moves = moves();
        let mut swing = Swing::start(&moves, STANDING, 1).expect("swing");
        assert!(!swing.tick(&moves, true, false).over);
        for _ in 0..40 {
            swing.tick(&moves, false, false);
        }
        assert_eq!(swing.serial(), 1, "a press before its first frame is lost");
        let mut swing = Swing::start(&moves, STANDING, 1).expect("swing");
        for tick in 0..16 {
            assert_eq!(swing.serial(), 1, "tick {tick}");
            swing.tick(&moves, tick == 4, false);
        }
        assert_eq!(swing.clip(&moves).map(|clip| clip.clip), Some(133), "frame 8 is tick 16");
    }

    #[test]
    fn the_clip_carries_him_and_tells_when_the_hands_are_done() {
        let moves = moves();
        let mut swing = Swing::start(&moves, STANDING, 1).expect("swing");
        for _ in 0..9 {
            swing.tick(&moves, false, false);
        }
        assert!(!swing.spent(&moves));
        swing.tick(&moves, true, false);
        assert!(swing.spent(&moves), "the hands switch off at frame 5");
        let mut travel = 0;
        for _ in 0..40 {
            travel += swing.tick(&moves, false, false).travel[1];
        }
        assert_eq!(travel, -100, "the second clip lunges");
    }

    #[test]
    fn a_held_weapon_strikes_with_its_own_spheres_and_damage() {
        use crate::engine::weapons::{Edge, LEFT, RIGHT};
        let moves = moves();
        let edge = |hands, z| Edge { hands, bone: 0, centre: [0, 0, z], radius: 110 };
        let staff = Weapon {
            kind: 0x201, damage: 0x2000, alt_damage: 0x1000, class: 1, push: [200, 4], lit: false, light: None, glow: 0,
            segments: [0, 0, 2], splinters: None, grip: [0; 3], shape: Default::default(),
 edges: vec![edge(RIGHT, 400), edge(LEFT, 100)],
        };
        let mut swing = Swing::start(&moves, STANDING, 1).expect("swing");
        assert_eq!(swing.edges(&moves, &staff), [], "the hand is not on yet");
        while swing.hands(&moves).is_empty() {
            swing.tick(&moves, false, false);
        }
        assert_eq!(swing.edges(&moves, &staff), [([0, -200, 700], 110)], "only the segment of the open hand");
        let blow = swing.land(&moves, [0; 3], Some(&staff)).expect("blow");
        assert_eq!((blow.damage, blow.push_distance), (0x2000, 200));
        assert_eq!(swing.edges(&moves, &staff), [], "it hits once");
    }
}

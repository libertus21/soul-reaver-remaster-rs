//! Doors and switches (`docs/notes/physical-objects.md`): the state of each one,
//! and Raziel while he uses it.

use std::sync::Arc;

use crate::engine::live::LiveId;
use crate::engine::monster_fight::Play;
use crate::engine::perception;
use crate::engine::player_physics::angle_diff;
use crate::monster_moves::MonsterClip;
use crate::switch_data::{Fixture, Way, ENABLED, HELD, ON, SwitchModel, TURNING_OFF, TURNING_ON, TURNS};

/// What a script asks of a switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    On,
    Off,
    Enable,
    Disable,
}

/// One placed door or switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    model: Arc<SwitchModel>,
    state: u16,
    clip: u8,
    /// The clip while it plays. At rest it stays on its last pose.
    play: Option<Play>,
    time: i64,
    /// A door he went through closes after this many ticks.
    closes_in: Option<u32>,
    /// A door is open from its use until it has closed.
    open: bool,
    /// How many times it went on or off.
    worked: u32,
    /// How much it turned the last time.
    turned: i16,
}

impl Switch {
    pub fn new(model: Arc<SwitchModel>) -> Self {
        let (state, clip) = (model.record.state, model.record.rest);
        Self { model, state, clip, play: None, time: 0, closes_in: None, open: false, worked: 0, turned: 0 }
    }

    pub fn state(&self) -> u16 {
        self.state
    }

    /// How it will be once what it does is over.
    pub fn note(&self) -> [i64; 2] {
        [i64::from(self.state & !(TURNING_ON | TURNING_OFF)) | i64::from(self.turned) << 16, self.clip.into()]
    }

    pub fn recall(&mut self, [state, clip]: [i64; 2]) {
        (self.state, self.turned, self.clip) = (state as u16, (state >> 16) as i16, clip as u8);
        self.open = self.state & ON != 0;
        self.time = self.model.clips.get(&self.clip).map_or(0, |motion| motion.duration());
    }

    pub fn worked(&self) -> u32 {
        self.worked
    }

    /// The clip to show and its time.
    pub fn shown(&self) -> (usize, i64) {
        (usize::from(self.clip), self.time)
    }

    pub fn busy(&self) -> bool {
        self.play.is_some()
    }

    pub fn is_door(&self) -> bool {
        self.model.record.is_door()
    }

    /// Whether the way is free: a door while it is open, a hatch while it is on.
    pub fn passable(&self) -> bool {
        if self.model.record.is_door() { self.open } else { self.state & ON != 0 }
    }

    fn start(&mut self, clip: u8) {
        self.clip = clip;
        self.time = 0;
        self.play = self.model.clips.get(&clip).map(|motion| Play::new(usize::from(clip), motion, false, 0));
        if self.play.is_none() {
            self.state &= !(TURNING_ON | TURNING_OFF);
        }
    }

    /// Work it. Returns how much it turns about z.
    pub fn work(&mut self) -> i16 {
        let record = &self.model.record;
        let turn = if record.kind == TURNS { 0x400 } else { 0 };
        let (on, off, refuse) = (record.on, record.off, record.refuse);
        match (self.state & ON != 0, self.state & ENABLED != 0) {
            (false, true) => {
                self.state |= ON | TURNING_ON;
                self.open = true;
                self.worked += 1;
                self.start(on);
                self.turned = turn;
                turn
            }
            (true, true) => {
                self.state = self.state & !ON | TURNING_OFF;
                self.open = true;
                self.worked += 1;
                self.start(off);
                std::mem::replace(&mut self.turned, turn)
            }
            (is_on, false) => {
                if let Some(clip) = refuse[usize::from(is_on)] {
                    self.start(clip);
                    if is_on {
                        self.state |= ENABLED;
                    }
                }
                0
            }
        }
    }

    /// What a script asks. A switch that is already so stays as it is.
    pub fn obey(&mut self, order: Order) -> i16 {
        match order {
            Order::On if self.state & ON == 0 => return self.work(),
            Order::Off if self.state & ON != 0 => return self.work(),
            Order::On | Order::Off => {}
            Order::Enable => self.state |= ENABLED,
            Order::Disable => self.state &= !ENABLED,
        }
        0
    }

    /// He is through it, or done with it.
    pub fn close_after(&mut self, ticks: u32) {
        self.closes_in = Some(ticks);
    }

    /// One tick. `clear` says whether nobody stands in the way of closing.
    pub fn tick(&mut self, clear: bool) {
        match self.closes_in {
            Some(0) => {
                self.closes_in = None;
                if self.state & ENABLED != 0 && self.model.record.settle != 0 {
                    self.start(self.model.record.settle);
                }
            }
            Some(ticks) => self.closes_in = Some(ticks - 1),
            None => {}
        }
        if let Some(play) = self.play.as_mut() {
            if let Some(motion) = self.model.clips.get(&self.clip) {
                play.advance(motion);
            }
            self.time = play.time();
            if play.ended {
                self.play = None;
                self.state &= !(TURNING_ON | TURNING_OFF);
            }
        }
        if self.clip == self.model.record.settle && self.play.is_none() && clear {
            self.open = false;
        }
    }

    /// How far he is when he can use it, `None` when he cannot: near enough,
    /// about as high and in front of him.
    pub fn within_reach(&self, at: [i32; 3], player: [i32; 3], facing: i64) -> Option<i64> {
        let record = &self.model.record;
        let (distance, local) = perception::relative(player, facing, at);
        let [around, up] = record.cone;
        (distance < record.reach
            && (record.below + 1..record.above).contains(&local[2])
            && perception::in_cone(local, around, up))
        .then_some(distance)
    }
}

/// Raziel using a switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    target: LiveId,
    /// The object whose `.SRA` has his clip.
    pub lender: String,
    motion: Option<MonsterClip>,
    play: Play,
    walk: i64,
    walking: bool,
    /// He holds a lever for as long as the button.
    holds: bool,
    /// The time of his clip at which what he does happens.
    acts: Option<i64>,
    /// He has no clip of the object, and which way he uses a fixture.
    stands: bool,
    way: usize,
    /// The unit of what he uses, when that is not his.
    pub beyond: Option<String>,
}

/// What one tick of it does.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UseTick {
    /// His travel in the model's frame.
    pub travel: [i32; 3],
    pub over: bool,
    /// He lets go of a lever: it is worked again.
    pub lets_go: bool,
    /// What a fixture does happens now.
    pub acts: bool,
}

/// His clip while he walks on through a door, and its blend-in.
pub const WALK_CLIP: usize = 123;
pub const WALK_BLEND: u8 = 6;
/// Steps of 1/30 s he walks more than the record says.
const WALK_MORE: i64 = 6;
/// How far he walks in a tick: 16 in 1/30 s. The clip itself stays in place.
pub const WALK_SPEED: i32 = 8;

impl Use {
    /// Begin: where he stands and looks, and his gesture. The switch is worked.
    /// `None` when there is no gesture for its state.
    pub fn begin(target: LiveId, name: &str, at: [i32; 3], yaw: i16, switch: &mut Switch, player: [i32; 3], serial: u64) -> Option<(Self, [i32; 3], i64, i16)> {
        let record = switch.model.record.clone();
        let mut side = 0;
        if record.is_door() {
            // Which way it opens depends on the side he comes from.
            let from = angle_diff(i64::from(yaw), perception::facing_toward(at, player));
            let behind = from.abs() > 0x400;
            switch.state = switch.state & !ON | u16::from(behind);
            side = if behind { 0x800 } else { 0 };
        }
        let gesture = record.gestures[usize::from(switch.state & ON != 0) + if switch.state & ENABLED == 0 { 2 } else { 0 }]?;
        let motion = switch.model.gestures.get(&gesture).cloned();
        // One that turns is used from a quarter farther on after each time.
        let yaw = i64::from(yaw) + i64::from(switch.turned);
        let facing = (yaw + side + 0x800).rem_euclid(0x1000);
        let place = perception::body_point(at, [0, if side == 0 { record.stand } else { -record.stand }, 0], yaw);
        let turn = switch.work();
        let still = MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 0, tail: 0, root: Vec::new() };
        let play = Play::new(usize::from(gesture), motion.as_ref().unwrap_or(&still), false, serial);
        if record.is_door() {
            let ticks = motion.as_ref().map_or(0, |motion| motion.duration() * 2 / 100);
            switch.close_after(ticks as u32);
        }
        let walk = if switch.state & ON != 0 { record.walk_on } else { record.walk_off } + WALK_MORE;
        let use_ = Self {
            target,
            lender: name.to_owned(),
            motion,
            play,
            walk: if record.is_door() { walk * 2 } else { 0 },
            walking: false,
            holds: record.kind == HELD,
            acts: None,
            stands: false,
            way: 0,
            beyond: None,
        };
        Some((use_, [place[0], place[1], player[2]], facing, turn))
    }

    /// Use a fixture in one of its ways. Without a clip he stands still for as
    /// long as its frame says, and one more.
    pub fn work(target: LiveId, name: &str, fixture: &Fixture, way: usize, serial: u64) -> Self {
        let Way { clip, gesture, .. } = &fixture.ways[way];
        let still = MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; (fixture.acts / 100) as usize + 2] };
        let motion = gesture.clone().unwrap_or(still);
        Self {
            target,
            lender: name.to_owned(),
            play: Play::new(usize::from(clip.unwrap_or_default()), &motion, false, serial),
            motion: Some(motion),
            stands: clip.is_none(),
            way,
            beyond: None,
            walk: 0,
            walking: false,
            holds: false,
            // One fire lights it as his clip starts.
            acts: Some(fixture.acts.max(1)),
        }
    }

    /// Whether he only stands there meanwhile.
    pub fn stands(&self) -> bool {
        self.stands
    }

    pub fn way(&self) -> usize {
        self.way
    }

    pub fn target(&self) -> LiveId {
        self.target
    }

    /// Whether his clip is the object's, not his own.
    pub fn borrows(&self) -> bool {
        !self.walking && !self.stands && self.motion.is_some()
    }

    /// One tick. `held` is the action button.
    pub fn tick(&mut self, held: bool) -> UseTick {
        if self.walking {
            self.walk -= 1;
            return UseTick { travel: [0, -WALK_SPEED, 0], over: self.walk <= 0, ..UseTick::default() };
        }
        let before = self.play.time();
        let travel = self.motion.as_ref().map_or([0; 3], |motion| self.play.advance(motion));
        let acts = self.acts.is_some_and(|time| before < time && (self.play.time() >= time || self.play.ended));
        if self.motion.is_some() && !self.play.ended {
            return UseTick { travel, acts, ..UseTick::default() };
        }
        if self.holds && held {
            return UseTick { travel, ..UseTick::default() };
        }
        if self.walk > 0 {
            self.walking = true;
            return UseTick { travel, ..UseTick::default() };
        }
        UseTick { travel, over: true, lets_go: self.holds, acts }
    }

    /// The clip he shows, its blend-in and whether it loops.
    pub fn clip(&self) -> (usize, u8, bool) {
        if self.walking { (WALK_CLIP, WALK_BLEND, true) } else { (self.play.anim, 0, false) }
    }

    pub fn serial(&self) -> u64 {
        self.play.serial()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switch_data::tests::door;

    fn id() -> LiveId {
        LiveId { index: 3, generation: 0 }
    }

    fn switch() -> Switch {
        Switch::new(Arc::new(door()))
    }

    #[test]
    fn a_door_opens_away_from_the_side_he_comes_from() {
        // The model looks along -y, so its front is at -y.
        for (player, place, facing, gesture) in [([30, -250, 5], [0, -222, 5], 0x800, 3), ([-30, 250, 5], [0, 222, 5], 0, 4)] {
            let mut door = switch();
            let (used, at, looks, _) = Use::begin(id(), "sudoor", [0; 3], 0, &mut door, player, 1).expect("it opens");
            assert_eq!((at, looks, used.clip().0), (place, facing, gesture));
            assert!(door.passable() && door.busy());
        }
    }

    #[test]
    fn a_door_closes_behind_him_and_can_be_used_again() {
        let mut door = switch();
        let (mut used, ..) = Use::begin(id(), "sudoor", [0; 3], 0, &mut door, [0, -250, 0], 1).expect("it opens");
        assert_eq!(door.state() & (ON | TURNING_ON), ON | TURNING_ON);
        let (mut gone, mut ticks) = (0, 0);
        loop {
            door.tick(true);
            let tick = used.tick(false);
            gone += tick.travel[1];
            ticks += 1;
            if tick.over {
                break;
            }
        }
        assert!((-1200..-2 * 46 * 8).contains(&gone), "pushed and walked on: {gone}");
        assert_eq!(ticks, 16 + 2 * 46, "his clip, then 40 steps and 6 more");
        assert!(!door.passable() && !door.busy() && door.state() & (TURNING_ON | TURNING_OFF) == 0);
        assert!(Use::begin(id(), "sudoor", [0; 3], 0, &mut door, [0, -250, 0], 2).is_some());
    }

    #[test]
    fn a_door_does_not_close_on_him() {
        let mut door = switch();
        door.work();
        door.close_after(0);
        (0..200).for_each(|_| door.tick(false));
        assert!(door.passable());
        door.tick(true);
        assert!(!door.passable());
    }

    #[test]
    fn a_disabled_door_stays_shut_until_a_script_enables_it() {
        let mut door = switch();
        door.obey(Order::Disable);
        assert!(Use::begin(id(), "sudoor", [0; 3], 0, &mut door, [0, -250, 0], 1).is_none());
        assert!(!door.passable());
        door.obey(Order::Enable);
        door.obey(Order::On);
        assert!(door.passable());
        (0..200).for_each(|_| door.tick(true));
        assert!(door.passable(), "a script leaves it open");
        let state = door.state();
        door.obey(Order::On);
        assert_eq!(door.state(), state, "it is on already");
    }

    #[test]
    fn a_held_lever_goes_back_when_he_lets_go() {
        let mut model = door();
        model.record.kind = HELD;
        let mut lever = Switch::new(Arc::new(model));
        let (mut used, ..) = Use::begin(id(), "lngswch", [0; 3], 0, &mut lever, [0, -250, 0], 1).expect("it moves");
        assert!((0..500).all(|_| !used.tick(true).over));
        let end = used.tick(false);
        assert!(end.over && end.lets_go);
    }

    #[test]
    fn one_that_turns_is_used_a_quarter_farther_on_and_stays_so_in_a_saved_game() {
        let mut model = door();
        model.record.kind = TURNS;
        let mut crank = Switch::new(Arc::new(model));
        let begin = |crank: &mut Switch, yaw| {
            let (_, _, facing, turn) = Use::begin(id(), "flrswci", [0; 3], yaw, crank, [0, -250, 0], 1).expect("it turns");
            (facing, turn)
        };
        assert_eq!(begin(&mut crank, 0), (0x800, 0x400));
        let mut again = crank.clone();
        again.recall(crank.note());
        // While it still moves he can use it again.
        assert!(crank.busy());
        assert_eq!(begin(&mut crank, 0x400), (0, 0x400));
        assert_eq!(begin(&mut again, 0x400), (0, 0x400));
    }

    #[test]
    fn only_what_is_near_level_and_in_front_is_used() {
        let door = switch();
        let reach = |player, facing| door.within_reach([0; 3], player, facing);
        assert!(reach([0, -250, 0], 0x800).is_some());
        assert_eq!(reach([0, -250, 0], 0), None, "behind him");
        assert_eq!(reach([0, -400, 0], 0x800), None, "too far");
        assert_eq!(reach([0, -250, 60], 0x800), None, "on another floor");
    }
}

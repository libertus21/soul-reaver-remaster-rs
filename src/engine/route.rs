//! Find the way through the levels by trying moves (`--route`, headless only).
//!
//! A plan has legs, which are done one after another in ONE game. For each leg to a
//! place the search copies the game, tries a move in each copy and goes on from the
//! places that they reach, the nearest to the goal first. What it finds is a script for
//! `--input-script`, which plays the same game again. It is a tool to test the
//! levels: nothing of the game uses it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::doorway::Doorway;
use super::clock::ObjectTick;
use super::frame::FrameState;
use super::input::{InputButton, InputEvent};
use super::play::{InputScript, RunError, ScriptStep, steer};
use super::realm::Plane;
use super::region::Region;
use super::scene::SceneAssets;

/// How many moves a leg may try when its line does not say.
const TRIES: usize = 4000;
/// Places nearer than this are the same one.
const CELL: i32 = 320;
/// And parts of a level so large count as looked at when he went on from them.
const PART: i32 = 1280;
/// How many places wait to be gone on from. Each one is a whole game.
const WAITING: usize = 400;
/// How many places are gone on from at once.
const BATCH: usize = 3;
/// A scene that lasts longer is not waited for.
const LONGEST_SCENE: u32 = 6000;
const CLIMB: u32 = 0x2;

/// One line of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leg {
    /// `do SCRIPT`: input as in `--input-script`.
    Do(Vec<Hold>),
    /// `go x,y,z NEAR [TRIES] [stay]`: stand so near to a place of this unit.
    Go { place: [i32; 3], near: i64, how: How },
    /// `unit NAME x,y,z [TRIES] [stay]`: walk into a unit, whose doorway is about there.
    Unit { name: String, toward: [i32; 3], how: How },
}

/// How a way is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct How {
    tries: usize,
    /// He stays in the realm where he is: doors and lifts stand still in the other one.
    stay: bool,
}

/// One step of a script, and how it is written without its ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    text: String,
    step: ScriptStep,
    until: Until,
}

/// What ends a step before its ticks are over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Until {
    Ticks,
    /// He does not get on.
    Stuck,
    /// He stands again.
    Landed,
    /// He is in nobody's hands and stands.
    Free,
}

impl Hold {
    fn new(text: impl Into<String>, ticks: u32, until: Until) -> Option<Self> {
        let text = text.into();
        let step = InputScript::parse(&format!("{text}:{ticks}"))?.steps().first()?.clone();
        Some(Self { text, step, until })
    }
}

/// The legs of a plan: one a line, `#` begins a comment.
pub fn parse(plan: &str) -> Result<Vec<Leg>, String> {
    let lines = plan.lines().map(|line| line.split('#').next().unwrap_or_default().trim());
    lines.filter(|line| !line.is_empty()).map(|line| leg(line).ok_or_else(|| format!("'{line}' is no leg of a route"))).collect()
}

fn leg(line: &str) -> Option<Leg> {
    let mut words = line.split_whitespace();
    let kind = words.next()?;
    let stay = kind != "do" && line.ends_with(" stay");
    let mut words = words.filter(|word| !stay || *word != "stay");
    let how = |word: Option<&str>| Some(How { tries: word.map_or(Some(TRIES), |word| word.parse().ok())?, stay });
    let leg = match kind {
        "do" => {
            let holds = words.next()?.split(',').map(|step| {
                let (text, ticks) = step.rsplit_once(':')?;
                Hold::new(text, ticks.parse().ok()?, Until::Ticks)
            });
            Leg::Do(holds.collect::<Option<_>>()?)
        }
        "go" => Leg::Go { place: place(words.next()?)?, near: words.next()?.parse().ok()?, how: how(words.next())? },
        "unit" => Leg::Unit { name: words.next()?.to_string(), toward: place(words.next()?)?, how: how(words.next())? },
        _ => return None,
    };
    words.next().is_none().then_some(leg)
}

fn place(word: &str) -> Option<[i32; 3]> {
    let values: Option<Vec<i32>> = word.split(',').map(|value| value.parse().ok()).collect();
    values?.try_into().ok()
}

/// What goes on around him between two ticks: doorways and the units there.
pub trait Around: Sync {
    fn pass(&self, game: &mut Game, door: Option<&Doorway>) -> Result<(), RunError>;
}

/// The units of the archive, as in any headless run.
struct Archive<'a> {
    assets: Mutex<&'a mut SceneAssets>,
    bigfile: &'a Path,
}

impl Around for Archive<'_> {
    fn pass(&self, game: &mut Game, door: Option<&Doorway>) -> Result<(), RunError> {
        let mut assets = self.assets.lock().unwrap_or_else(|broken| broken.into_inner());
        super::play::pass_tick(&mut game.frame, &mut assets, &mut game.region, self.bigfile, door)?;
        drop(assets);
        game.region.tick(&mut game.frame).map_err(RunError::engine)
    }
}

/// A game under way, and the input that led to it.
#[derive(Clone)]
pub struct Game {
    pub frame: FrameState,
    pub region: Region,
    ticks: u64,
    held: Vec<InputButton>,
    script: Vec<String>,
    /// The scenes that he has seen on the way.
    scenes: u32,
}

/// How a step ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    Here,
    /// He went through the doorway that was looked for.
    Through,
    /// He is at another one, and the game was left there.
    Astray,
    /// A scene has him.
    Scene,
}

/// Which doorways he may take.
#[derive(Clone, Copy)]
enum Doors<'a> {
    Any,
    Only(Option<&'a str>),
}

impl Game {
    pub fn new(frame: FrameState, region: Region) -> Self {
        Self { frame, region, ticks: 0, held: Vec::new(), script: Vec::new(), scenes: 0 }
    }

    pub fn script(&self) -> String {
        self.script.join(",")
    }

    fn at(&self) -> [i32; 3] {
        self.frame.player_position().unwrap_or_default()
    }

    /// Do one step, and write down how long it took.
    fn hold(&mut self, hold: &Hold, doors: Doors, around: &dyn Around) -> Result<End, RunError> {
        let (mut last, mut still, mut end) = (self.at(), 0, End::Here);
        let mut done = 0;
        for tick in 0..hold.step.ticks {
            if tick == 0 {
                for button in std::mem::replace(&mut self.held, hold.step.buttons.clone()) {
                    self.frame.queue_input(InputEvent::release(button));
                }
                for &button in &hold.step.buttons {
                    self.frame.queue_input(InputEvent::press(button));
                }
            }
            steer(&mut self.frame, &hold.step);
            self.frame.cull_to_player();
            self.frame.run_tick(ObjectTick::step(self.ticks)).map_err(RunError::engine)?;
            self.ticks += 1;
            done = tick + 1;
            let door = self.frame.take_crossing();
            if let (Some(door), Doors::Only(wanted)) = (&door, doors) {
                if door.home || !wanted.is_some_and(|wanted| wanted.eq_ignore_ascii_case(&door.target)) {
                    return Ok(End::Astray);
                }
                end = End::Through;
            }
            around.pass(self, door.as_ref())?;
            if end == End::Through {
                break;
            }
            let at = self.at();
            still = if at == last { still + 1 } else { 0 };
            last = at;
            let (swims, held) = (self.frame.player_swims(), self.frame.player_held());
            let stands = self.frame.player_grounded() || swims;
            let over = match hold.until {
                Until::Ticks => false,
                Until::Stuck => still >= 16 && done > 24,
                Until::Landed => stands && done > 8,
                Until::Free => stands && (still >= 4 || swims) && !held,
            };
            if over {
                break;
            }
        }
        self.script.push(format!("{}:{done}", hold.text));
        Ok(end)
    }

    /// Try a move, and wait until he stands.
    fn go(&mut self, holds: &[Hold], wanted: Option<&str>, around: &dyn Around) -> Result<End, RunError> {
        for hold in holds {
            match self.hold(hold, Doors::Only(wanted), around)? {
                End::Here => {}
                end => return Ok(end),
            }
            if self.frame.player_held() {
                return Ok(End::Scene);
            }
        }
        let end = match Hold::new("wait", 200, Until::Free) {
            Some(hold) => self.hold(&hold, Doors::Only(wanted), around)?,
            None => End::Here,
        };
        Ok(if end == End::Here && self.frame.player_held() { End::Scene } else { end })
    }

    /// Wait until the scene that has him is over.
    fn watch(&mut self, wanted: Option<&str>, around: &dyn Around) -> Result<End, RunError> {
        self.scenes += 1;
        match Hold::new("wait", LONGEST_SCENE, Until::Free) {
            Some(hold) => self.hold(&hold, Doors::Only(wanted), around),
            None => Ok(End::Here),
        }
    }
}

/// What he tries in the water: to turn, to tilt, and to swim on; to dart, and to wade out.
/// There the stick turns him as he lies, whatever the camera does.
fn strokes(at: [i32; 3], goal: [i32; 3]) -> Vec<Vec<Hold>> {
    let mut out = vec![vec![(format!("{}/{}", goal[0], goal[1]), 150)]];
    for turn in [None, Some(("left", 32)), Some(("right", 32)), Some(("left", 64)), Some(("right", 64)), Some(("left", 128))] {
        for tilt in [None, Some(("back", 40)), Some(("forward", 40))] {
            let swim = [("jump", 150), ("wait", 20)];
            out.push(turn.into_iter().chain(tilt).chain(swim).map(|(text, ticks)| (text.to_string(), ticks)).collect());
        }
        let dart = [("back", 60), ("crouch", 40), ("crouch+jump", 60), ("wait", 30)];
        out.push(turn.into_iter().chain(dart).map(|(text, ticks)| (text.to_string(), ticks)).collect());
    }
    for part in 0..4 {
        let angle = f64::from(part) * std::f64::consts::FRAC_PI_2;
        out.push(vec![(format!("{}/{}+jump", at[0] + (9000.0 * angle.cos()) as i32, at[1] + (9000.0 * angle.sin()) as i32), 120)]);
    }
    let holds = |steps: Vec<(String, u32)>| steps.into_iter().filter_map(|(text, ticks)| Hold::new(text, ticks, Until::Ticks)).collect();
    out.into_iter().map(holds).collect()
}

/// What he tries from a place: to the goal, and in eight directions a walk, a jump,
/// a glide, both from the crouch, the action button, and a climb
/// if he can; and the other realm.
fn moves(at: [i32; 3], goal: [i32; 3], climbs: bool, stay: bool) -> Vec<Vec<Hold>> {
    use Until::{Free, Landed, Stuck, Ticks};
    let mut out: Vec<Vec<(String, u32, Until)>> = Vec::new();
    let straight = format!("{}/{}", goal[0], goal[1]);
    out.push(vec![(straight.clone(), 500, Stuck)]);
    if !stay {
        out.push(vec![("shift".to_string(), 6, Ticks), ("wait".to_string(), 120, Ticks)]);
    }
    let ahead = f64::from(goal[1] - at[1]).atan2(f64::from(goal[0] - at[0]));
    for part in [0, 1, -1, 2, -2, 3, -3, 4] {
        let angle = ahead + f64::from(part) * std::f64::consts::FRAC_PI_4;
        let to = format!("{}/{}", at[0] + (9000.0 * angle.cos()) as i32, at[1] + (9000.0 * angle.sin()) as i32);
        let step = |text: &str, ticks, until| (text.replace('T', &to), ticks, until);
        out.push(vec![step("T", 70, Stuck)]);
        out.push(vec![step("T", 26, Ticks), step("T+jump", 14, Ticks), step("T", 140, Landed)]);
        out.push(vec![step("T", 26, Ticks), step("T+jump", 14, Ticks), step("T", 10, Ticks), step("T+jump", 500, Landed)]);
        let low = [step("T", 10, Ticks), step("wait", 6, Ticks), step("crouch", 20, Ticks), step("crouch+jump", 14, Ticks)];
        out.push(low.iter().cloned().chain([step("T", 160, Landed)]).collect());
        out.push(low.iter().cloned().chain([step("T", 12, Ticks), step("T+jump", 500, Landed)]).collect());
        if part % 2 == 0 {
            out.push(vec![step("T", 60, Stuck), step("wait", 6, Ticks), step("action", 6, Ticks), step("wait", 90, Ticks), step("wait", 400, Free), step("T", 120, Stuck)]);
        }
        if climbs {
            out.push(vec![step("T", 40, Stuck), step("T+jump", 14, Ticks), step("forward", 400, Landed)]);
        }
    }
    let holds = |steps: Vec<(String, u32, Until)>| steps.into_iter().filter_map(|(text, ticks, until)| Hold::new(text, ticks, until)).collect();
    out.into_iter().map(holds).collect()
}

/// In the spectral realm he may lean on bars until they let him through. They want him
/// within 22 degrees of straight.
fn pushes(at: [i32; 3]) -> Vec<Vec<Hold>> {
    let ways = [[9000, 0], [-9000, 0], [0, 9000], [0, -9000], [9000, 9000], [9000, -9000], [-9000, 9000], [-9000, -9000]];
    ways.iter().map(|way| Hold::new(format!("{}/{}", at[0] + way[0], at[1] + way[1]), 220, Until::Ticks).into_iter().collect()).collect()
}

/// A place that he reached, to go on from.
struct Reached {
    game: Mutex<Game>,
    at: [i32; 3],
    spectral: bool,
    score: i64,
}

impl Reached {
    fn moves(&self, goal: [i32; 3], climbs: bool, stay: bool) -> Vec<Vec<Hold>> {
        let swims = self.game.lock().unwrap_or_else(|broken| broken.into_inner()).frame.player_swims();
        if swims {
            return strokes(self.at, goal);
        }
        let mut out = moves(self.at, goal, climbs, stay);
        if self.spectral {
            out.extend(pushes(self.at));
        }
        out
    }
}

fn across(a: [i32; 3], b: [i32; 3]) -> i64 {
    f64::from(a[0] - b[0]).hypot(f64::from(a[1] - b[1])) as i64
}

fn is_spectral(game: &Game) -> bool {
    game.frame.realm().player_plane() == Plane::Spectral
}

/// Far, or under the goal, is worse; so is the other realm.
fn score(game: &Game, goal: [i32; 3]) -> i64 {
    let at = game.at();
    let spectral = i64::from(is_spectral(game));
    across(at, goal) + 2 * i64::from((goal[2] - at[2]).max(0)) + 1500 * spectral
}

/// What came of a leg: the game that got there, or the one that came nearest.
struct Found {
    game: Game,
    there: bool,
    tries: usize,
    places: usize,
}

fn search(start: Game, goal: [i32; 3], near: Option<i64>, unit: Option<&str>, how: How, around: &dyn Around) -> Result<Found, RunError> {
    let home = start.frame.world().level.name.clone();
    let there = |game: &Game| {
        let at = game.at();
        near.is_some_and(|near| across(at, goal).max(i64::from((at[2] - goal[2]).abs())) < near)
    };
    if there(&start) {
        return Ok(Found { game: start, there: true, tries: 0, places: 1 });
    }
    let climbs = start.frame.abilities() & CLIMB != 0;
    // What he has used may have opened a way: it makes a place another one, up to twice.
    let (used, fell) = (start.frame.player_uses(), start.frame.player_rescues());
    let cell = |game: &Game| {
        let uses = (game.frame.player_uses().saturating_sub(used)).min(2);
        (game.at().map(|value| value.div_euclid(CELL)), is_spectral(game), uses, game.scenes)
    };
    let mut seen = BTreeSet::from([cell(&start)]);
    let mut best = (score(&start, goal), start.clone());
    let mut open = vec![Reached { at: start.at(), spectral: is_spectral(&start), score: best.0, game: Mutex::new(start) }];
    let (mut tried, mut round) = (0, 0usize);
    // A scene is long, so only one game goes on through it, and the rest without it.
    let mut watched = BTreeSet::new();
    let part = |reached: &Reached| (reached.at.map(|value| value.div_euclid(PART)), reached.spectral);
    let mut looked: BTreeMap<([i32; 3], bool), u32> = BTreeMap::new();
    let threads = std::thread::available_parallelism().map_or(1, |cores| (cores.get() / 2).max(1));
    while !open.is_empty() && tried < how.tries {
        open.sort_by_key(|reached| (reached.score, reached.at));
        open.truncate(WAITING);
        // The nearest one, then those in the part that he knows least, and at times the highest.
        let mut batch: Vec<Reached> = Vec::new();
        while batch.len() < BATCH && !open.is_empty() {
            round += 1;
            let index = match batch.len() {
                0 => Some(0),
                1 if round % 4 == 0 => (0..open.len()).max_by_key(|&index| open[index].at[2]),
                _ => (0..open.len()).min_by_key(|&index| looked.get(&part(&open[index])).copied().unwrap_or(0)),
            };
            let reached = open.remove(index.unwrap_or(0));
            *looked.entry(part(&reached)).or_insert(0) += 1;
            batch.push(reached);
        }
        let jobs: Vec<(usize, Vec<Hold>)> =
            batch.iter().enumerate().flat_map(|(from, reached)| reached.moves(goal, climbs, how.stay).into_iter().map(move |holds| (from, holds))).collect();
        tried += jobs.len();
        let (next, first) = (AtomicUsize::new(0), AtomicUsize::new(usize::MAX));
        let work = || -> Result<Vec<(usize, End, Game)>, RunError> {
            let mut out = Vec::new();
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                // What comes after a way that was found does not matter.
                let Some((from, holds)) = jobs.get(index).filter(|_| index < first.load(Ordering::Relaxed)) else { return Ok(out) };
                let mut game = batch[*from].game.lock().unwrap_or_else(|broken| broken.into_inner()).clone();
                let mut end = game.go(holds, unit, around)?;
                if end == End::Here && there(&game) {
                    end = End::Through;
                }
                if end == End::Through {
                    first.fetch_min(index, Ordering::Relaxed);
                }
                let stands = (game.frame.player_grounded() || game.frame.player_swims()) && game.frame.player_rescues() == fell;
                if matches!(end, End::Through | End::Scene) || (end == End::Here && stands && game.frame.world().level.name == home) {
                    out.push((index, end, game));
                }
            }
        };
        let mut results = Vec::new();
        std::thread::scope(|scope| -> Result<(), RunError> {
            let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            for worker in workers {
                results.extend(worker.join().map_err(|_| RunError::Invariant("a worker of the route failed".to_string()))??);
            }
            Ok(())
        })?;
        results.sort_by_key(|(index, ..)| *index);
        for (_, mut end, mut game) in results {
            if end == End::Scene {
                if !watched.insert(game.scenes) {
                    continue;
                }
                end = game.watch(unit, around)?;
                if end == End::Here && there(&game) {
                    end = End::Through;
                }
            }
            if end == End::Astray {
                continue;
            }
            if end == End::Through {
                return Ok(Found { game, there: true, tries: tried, places: seen.len() });
            }
            if !seen.insert(cell(&game)) {
                continue;
            }
            let score = score(&game, goal);
            if score < best.0 {
                best = (score, game.clone());
            }
            open.push(Reached { at: game.at(), spectral: is_spectral(&game), score, game: Mutex::new(game) });
        }
    }
    Ok(Found { game: best.1, there: false, tries: tried, places: seen.len() })
}

/// Do the legs one after another. Returns the game after the last one that was done
/// (or, of the one that was not, where he came nearest), and whether all were.
pub fn follow(mut game: Game, legs: &[Leg], around: &dyn Around, say: &mut dyn FnMut(String)) -> Result<(Game, bool), RunError> {
    for (index, leg) in legs.iter().enumerate() {
        let before = game.ticks;
        let found = match leg {
            Leg::Do(holds) => {
                for hold in holds {
                    game.hold(hold, Doors::Any, around)?;
                }
                Found { game, there: true, tries: 0, places: 0 }
            }
            Leg::Go { place, near, how } => search(game, *place, Some(*near), None, *how, around)?,
            Leg::Unit { name, toward, how } => search(game, *toward, None, Some(name), *how, around)?,
        };
        let there = found.there;
        game = found.game;
        if there && matches!(leg, Leg::Unit { .. }) {
            // He comes to a stop in the new unit.
            if let Some(hold) = Hold::new("wait", 240, Until::Free) {
                game.hold(&hold, Doors::Any, around)?;
            }
        }
        let [x, y, z] = game.at();
        let result = if there { "done" } else { "stuck" };
        let (unit, ticks) = (&game.frame.world().level.name, game.ticks - before);
        say(format!("leg={} {result} unit={unit} at={x},{y},{z} ticks={ticks} tries={} places={}", index + 1, found.tries, found.places));
        if !there {
            return Ok((game, false));
        }
    }
    Ok((game, true))
}

/// The same in the archive.
pub fn follow_in_archive(game: Game, legs: &[Leg], assets: &mut SceneAssets, bigfile: &Path, say: &mut dyn FnMut(String)) -> Result<(Game, bool), RunError> {
    follow(game, legs, &Archive { assets: Mutex::new(assets), bigfile }, say)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::frame::tests::{floor_mesh, world_with_floor};
    use crate::engine::memory::Memory;
    use crate::engine::play::run_script_ticks;

    /// Nothing around the unit.
    struct Alone;

    impl Around for Alone {
        fn pass(&self, _: &mut Game, _: Option<&Doorway>) -> Result<(), RunError> {
            Ok(())
        }
    }

    /// He stands on a floor, and there is another one across a gap.
    fn by_a_gap() -> FrameState {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -500, 500, -500, 500), (0, 560, 1500, -500, 500)]);
        FrameState::new(world)
    }

    fn run(plan: &str) -> (Game, bool, Vec<String>) {
        let mut said = Vec::new();
        let game = Game::new(by_a_gap(), Region::of(Memory::default()));
        let (game, whole) = follow(game, &parse(plan).expect("a plan"), &Alone, &mut |line| said.push(line)).expect("it runs");
        (game, whole, said)
    }

    #[test]
    fn a_plan_has_a_leg_a_line() {
        let legs = parse("# to the door\ndo wait:5,10/20+jump:30\n\ngo 1,-2,3 300 # near\nunit cathy3 1,2,3 50 stay").expect("a plan");
        assert_eq!(legs.len(), 3);
        assert!(matches!(&legs[0], Leg::Do(holds) if holds.len() == 2 && holds[1].text == "10/20+jump" && holds[1].step.ticks == 30));
        assert_eq!(legs[1], Leg::Go { place: [1, -2, 3], near: 300, how: How { tries: TRIES, stay: false } });
        assert_eq!(legs[2], Leg::Unit { name: "cathy3".to_string(), toward: [1, 2, 3], how: How { tries: 50, stay: true } });
        for wrong in ["walk 1,2,3", "go 1,2 300", "go 1,2,3", "do walk:4", "unit cathy3", "go 1,2,3 300 5 6"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_way_over_a_gap_is_found_and_its_script_plays_the_same_game() {
        let (game, whole, said) = run("do wait:10\ngo 1000,0,0 300");
        assert!(whole, "{said:?}");
        assert!(game.at()[0] > 560, "he is across: {:?}", game.at());
        assert_eq!(said.len(), 2);

        let script = InputScript::parse(&game.script()).expect("a script");
        assert_eq!(script.total_ticks(), game.ticks);
        let mut again = by_a_gap();
        run_script_ticks(&mut again, &script, script.total_ticks(), &mut |_, _| Ok(())).expect("it runs");
        assert_eq!(again.player_position(), game.frame.player_position());
        assert_eq!(again.production_digest(), game.frame.production_digest());
    }

    #[test]
    fn without_a_way_it_stops_at_the_place_that_is_nearest() {
        let (_, whole, said) = run("go 9000,0,0 300 200\ngo 0,0,0 300");
        assert!(!whole);
        assert_eq!(said.len(), 1, "the next leg is not begun");
        assert!(said[0].starts_with("leg=1 stuck"), "{said:?}");
    }
}

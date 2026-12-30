//! What comes after the last scene (`docs/notes/ending.md`): a verse, "to be
//! continued" and the credits with their music. Then comes the title. The names
//! are read from the user's program, never kept here.

use std::path::{Path, PathBuf};

use crate::engine::scenes::Voices;
use crate::engine::title::FRAMES;
use crate::voice_table::texts_between;

/// Seconds: the verse comes, its voice speaks, it goes; the next picture comes
/// and goes; all ends.
const VERSE_IN: f32 = 0.63;
const VOICE_AT: f32 = 1.5;
const VERSE_OUT: f32 = 19.49;
const NEXT_IN: f32 = 23.15;
const NEXT_OUT: f32 = 28.1;
const PICTURES_END: f32 = 31.0;
/// How much of 255 the light of each picture changes in a second.
const VERSE_FADE: f32 = 80.0;
const NEXT_FADE: f32 = 128.0;
const VOICE: i32 = 436;

/// The credits begin at the foot and go this much up in a frame, or this much
/// up or down with a key.
const FOOT: f32 = 240.0;
const STEP: f32 = 2.0;
const FAST: f32 = 16.0;
/// Between two lines, and where they are drawn.
const LINE: f32 = 18.0;
const TOP: f32 = -LINE;
const BOTTOM: f32 = FOOT + LINE;
/// Seconds that a song takes to come or go.
const SONG_FADE: f32 = 3.0;
/// The tracks that may open the credits.
const OPENING: [&str; 20] = [
    "1_07", "1_08", "1_09", "1_10", "1_11", "1_12", "1_13", "1_15", "1_18", "1_19", "2_02", "2_03", "2_04", "2_07", "2_08", "2_09", "2_10",
    "2_11", "2_12", "2_13",
];
const SONGS: [(&str, &str); 2] = [("?", "TRACKS/CREDITS_1.OGG"), ("@", "TRACKS/CREDITS_2.OGG")];
const SILENCE: &str = "&";

/// What is heard with it.
#[derive(Debug, Clone, PartialEq)]
pub enum Sound {
    Voice(PathBuf),
    /// A press, or the end of the pictures.
    Hush,
    /// Begin a song on one of two sides.
    Song(usize, PathBuf),
    Level(usize, f32),
}

/// A line of the credits and how it looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line<'a> {
    pub text: &'a str,
    pub y: f32,
    pub size: f32,
    pub heading: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Side {
    #[default]
    Free,
    Comes(f32),
    Plays,
    Goes(f32),
}

pub struct Ending {
    game: PathBuf,
    voice: Option<PathBuf>,
    lines: Vec<String>,
    opening: usize,
    seconds: f32,
    /// The top of the credits, once they roll.
    roll: Option<f32>,
    pressed: bool,
    spoken: bool,
    sides: [Side; 2],
    /// The marks among the lines that were seen.
    seen: [bool; 3],
}

impl Ending {
    /// `chance` chooses the song that opens the credits.
    pub fn open(bigfile: &Path, chance: usize) -> Self {
        let game = bigfile.parent().unwrap_or(Path::new(".")).to_path_buf();
        let voice = Voices::beside(bigfile).line(VOICE).map(|line| line.0);
        // The program is in the folder over the one of the game's files.
        let program = game.join("..").join("SRX.exe");
        let lines = std::fs::read(program).ok().and_then(|bytes| credits(&bytes)).unwrap_or_default();
        Self::new(game, voice, lines, chance)
    }

    fn new(game: PathBuf, voice: Option<PathBuf>, lines: Vec<String>, chance: usize) -> Self {
        let opening = chance % OPENING.len();
        Self { game, voice, lines, opening, seconds: 0.0, roll: None, pressed: false, spoken: false, sides: Default::default(), seen: [false; 3] }
    }

    /// The key that leaves the pictures for the credits, and these for the title.
    pub fn press(&mut self) {
        self.pressed = true;
    }

    /// `seconds` later, with the keys up and down held or not. What to hear, and
    /// whether all is over.
    pub fn tick(&mut self, seconds: f32, [up, down]: [bool; 2]) -> (Vec<Sound>, bool) {
        let mut heard = Vec::new();
        let pressed = std::mem::take(&mut self.pressed);
        let Some(top) = self.roll else {
            self.seconds += seconds;
            if self.seconds >= VOICE_AT && !std::mem::replace(&mut self.spoken, self.seconds >= VOICE_AT) {
                heard.extend(self.voice.clone().map(Sound::Voice));
            }
            if !pressed && self.seconds < PICTURES_END {
                return (heard, false);
            }
            self.roll = Some(FOOT);
            self.sides[0] = Side::Plays;
            let opening = self.game.join(format!("EXTRA/MUSIC/{}.OGG", OPENING[self.opening]));
            return (vec![Sound::Hush, Sound::Song(0, opening), Sound::Level(0, 1.0)], self.lines.is_empty());
        };
        let frames = seconds * FRAMES;
        let top = match (down, up) {
            (true, _) => top - FAST * frames,
            (_, true) => (top + FAST * frames).min(FOOT),
            _ => top - STEP * frames,
        };
        self.roll = Some(top);
        self.fade_songs(seconds, &mut heard);
        self.see_marks(&mut heard);
        (heard, pressed || self.credits().is_empty())
    }

    fn fade_songs(&mut self, seconds: f32, heard: &mut Vec<Sound>) {
        for (number, side) in self.sides.iter_mut().enumerate() {
            let step = seconds / SONG_FADE;
            let level = match *side {
                Side::Free | Side::Plays => continue,
                Side::Comes(level) => (level + step).min(1.0),
                Side::Goes(level) => (level - step).max(0.0),
            };
            *side = match *side {
                Side::Comes(_) if level < 1.0 => Side::Comes(level),
                Side::Comes(_) => Side::Plays,
                _ if level > 0.0 => Side::Goes(level),
                _ => Side::Free,
            };
            heard.push(Sound::Level(number, level * level));
        }
    }

    /// Some lines change the music as they come.
    fn see_marks(&mut self, heard: &mut Vec<Sound>) {
        let shown: Vec<usize> = self.visible().map(|(at, _)| at).collect();
        for at in shown {
            if self.lines[at].starts_with(SILENCE) && !std::mem::replace(&mut self.seen[2], true) {
                self.sides.iter_mut().for_each(leave);
            }
            for (number, (mark, song)) in SONGS.iter().enumerate() {
                if !self.lines[at].starts_with(mark) || std::mem::replace(&mut self.seen[number], true) {
                    continue;
                }
                if let Some(free) = self.sides.iter().position(|side| *side == Side::Free) {
                    leave(&mut self.sides[1 - free]);
                    self.sides[free] = Side::Comes(0.0);
                    heard.extend([Sound::Level(free, 0.0), Sound::Song(free, self.game.join(song))]);
                }
            }
        }
    }

    fn visible(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        let lines = self.roll.into_iter().flat_map(|top| (0..self.lines.len()).map(move |at| (at, top + at as f32 * LINE)));
        lines.filter(|(_, y)| *y > TOP && *y <= BOTTOM)
    }

    /// The picture, until the credits, and its light from 0 to 1.
    pub fn picture(&self, language: &str) -> Option<(String, f32)> {
        if self.roll.is_some() {
            return None;
        }
        let at = self.seconds;
        let (name, from, to, fade) = if at < NEXT_IN { ("VERSE", VERSE_IN, VERSE_OUT, VERSE_FADE) } else { ("TBC", NEXT_IN, NEXT_OUT, NEXT_FADE) };
        let comes = ((at - from) * fade).clamp(0.0, 255.0);
        let light = (comes - (at - to).max(0.0) * fade).max(0.0) / 255.0;
        // Its files name Chinese in another way than its texts.
        let language = if language == "CN" { "CH" } else { language };
        Some((format!("PIX/{name}_{language}_HD.DDS"), light))
    }

    /// The lines of the credits on the screen.
    pub fn credits(&self) -> Vec<Line<'_>> {
        self.visible().map(|(at, y)| look(&self.lines[at], y)).collect()
    }
}

fn leave(side: &mut Side) {
    if *side == Side::Plays {
        *side = Side::Goes(1.0);
    }
}

/// The first letter of a line says how it looks.
fn look(line: &str, y: f32) -> Line<'_> {
    let (size, heading) = match line.chars().next() {
        Some('#') => (0.65, true),
        Some('$') => (0.95, true),
        Some('%') => (0.85, true),
        Some('&' | '?' | '@') => (0.6, false),
        _ => return Line { text: line, y, size: 0.68, heading: false },
    };
    Line { text: &line[1..], y, size, heading }
}

/// The lines of the credits in the original's program: the list of texts that
/// has the marks of both songs.
fn credits(program: &[u8]) -> Option<Vec<String>> {
    texts_between(program, |list| SONGS.iter().all(|(mark, _)| list.iter().any(|line| line == mark)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ending(lines: &[&str]) -> Ending {
        Ending::new(PathBuf::from("game"), Some(PathBuf::from("voice")), lines.iter().map(|line| line.to_string()).collect(), 41)
    }

    fn light(seconds: f32) -> (String, f32) {
        let mut ending = ending(&["one"]);
        ending.tick(seconds, [false; 2]);
        ending.picture("CN").expect("a picture")
    }

    #[test]
    fn the_verse_comes_and_goes_and_then_the_other_picture() {
        assert_eq!(light(0.5), ("PIX/VERSE_CH_HD.DDS".to_string(), 0.0));
        assert!((light(0.63 + 1.0).1 - 80.0 / 255.0).abs() < 1e-3);
        assert_eq!(light(10.0).1, 1.0);
        assert_eq!(light(23.0).1, 0.0);
        assert_eq!(light(26.0), ("PIX/TBC_CH_HD.DDS".to_string(), 1.0));
        assert_eq!(light(30.5).1, 0.0);
    }

    #[test]
    fn its_voice_speaks_once_and_a_press_leaves_it_for_the_credits() {
        let mut ending = ending(&["one"]);
        assert_eq!(ending.tick(1.0, [false; 2]), (vec![], false));
        assert_eq!(ending.tick(1.0, [false; 2]).0, [Sound::Voice(PathBuf::from("voice"))]);
        assert!(ending.tick(1.0, [false; 2]).0.is_empty());
        ending.press();
        let (heard, over) = ending.tick(0.1, [false; 2]);
        assert_eq!(heard[0], Sound::Hush);
        assert_eq!(heard[1], Sound::Song(0, PathBuf::from("game/EXTRA/MUSIC/1_08.OGG")));
        assert!(!over && ending.picture("ES").is_none());
        ending.press();
        assert!(ending.tick(0.1, [false; 2]).1);
    }

    fn rolling(lines: &[&str]) -> Ending {
        let mut ending = ending(lines);
        ending.tick(PICTURES_END, [false; 2]);
        ending
    }

    #[test]
    fn the_lines_go_up_until_the_last_one_is_gone() {
        let mut ending = rolling(&["$Big", "one"]);
        assert!(!ending.tick(1.0, [false; 2]).1);
        let shown = ending.credits();
        assert_eq!(shown[0], Line { text: "Big", y: 180.0, size: 0.95, heading: true });
        assert_eq!(shown[1], Line { text: "one", y: 198.0, size: 0.68, heading: false });
        ending.tick(0.1, [false, true]);
        assert_eq!(ending.credits()[0].y, 132.0);
        ending.tick(1.0, [true, false]);
        assert_eq!(ending.credits()[0].y, FOOT, "no further back than the start");
        assert!(!ending.tick(4.5 - 0.1, [false; 2]).1);
        assert!(ending.tick(0.2, [false; 2]).1);
    }

    #[test]
    fn a_mark_changes_the_song_little_by_little() {
        let mut ending = rolling(&["one", "?", "%two"]);
        let (heard, _) = ending.tick(0.1, [false; 2]);
        assert_eq!(heard, [Sound::Level(1, 0.0), Sound::Song(1, PathBuf::from("game/TRACKS/CREDITS_1.OGG"))]);
        assert_eq!(ending.tick(1.5, [false; 2]).0, [Sound::Level(0, 0.25), Sound::Level(1, 0.25)]);
        assert_eq!(ending.tick(1.6, [false; 2]).0, [Sound::Level(0, 0.0), Sound::Level(1, 1.0)]);
        assert_eq!(ending.sides, [Side::Free, Side::Plays]);
    }

    #[test]
    fn without_the_names_it_ends_after_the_pictures() {
        assert!(ending(&[]).tick(PICTURES_END, [false; 2]).1);
    }
}

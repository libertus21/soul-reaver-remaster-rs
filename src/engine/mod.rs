//! Engine core: a headless simulation layer built on the read-only asset
//! layer. This slice wires the `--play` option facade, the fixed clock and the
//! game-state machine; the world model, tracker, hooks and renderer arrive in
//! later slices.

use std::fmt;

use crate::engine::state::{GameState, StateEvent};

#[allow(dead_code)]
pub mod actor;
#[allow(dead_code)]
pub mod actors;
#[allow(dead_code)]
pub mod assets;
#[allow(dead_code)]
pub mod axis;
#[allow(dead_code)]
pub mod backend_wgpu;
#[allow(dead_code)]
pub mod class;
#[allow(dead_code)]
pub mod clock;
#[allow(dead_code)]
pub mod collision;
// The shipped voice timeline behind `--cutscene` (`docs/notes/cutscene-player.md`).
#[allow(dead_code)]
pub mod compass;
pub mod memory;
pub mod daytime;
pub mod keys;
pub mod cutscene;
pub mod display;
pub mod dissolve;
pub mod fading;
pub mod flame_thrower;
pub mod thrown;
pub mod marks;
pub mod cast;
/// Automatic cutscene trigger for a unit's primary `control == -1` script.
#[allow(dead_code)]
/// Live area event monitors and armed-signal trigger runtime.
#[allow(dead_code)]
pub mod drinking;
pub mod dumah;
pub mod planner;
pub mod event_runtime;
/// Doors and switches, and Raziel while he uses one.
pub mod blocks;
pub mod blood;
pub mod climb;
pub mod constrict;
pub mod touch;
pub mod force;
pub mod glyphs;
pub mod glyph_display;
pub mod reaver;
pub mod rahab;
pub mod reaver_bolt;
pub mod ripples;
pub mod grip;
pub mod soul;
pub mod weapons;
pub mod swim;
pub mod swirl;
pub mod movers;
pub mod updraft;
pub mod switches;
#[allow(dead_code)]
pub mod determinism;
#[allow(dead_code)]
pub mod ending;
pub mod ending_view;
pub mod events;
#[allow(dead_code)]
pub mod kain;
pub mod zephon;
#[allow(dead_code)]
pub mod melchiah;
pub mod monster;
pub mod monster_allies;
pub mod monster_manners;
pub mod monster_rivals;
pub mod monster_sip;
pub mod monster_fight;
pub mod monster_ghost;
pub mod monster_head;
pub mod soul_eater;
pub mod swoop;
pub mod monster_hurt;
pub mod monster_ambush;
pub mod monster_burrow;
pub mod monster_cling;
pub mod monster_lurk;
pub mod monster_swim;
pub mod monster_vault;
pub mod monster_ground;
pub mod monster_wander;
pub mod player_attack;
/// How monsters notice the player: senses, turns and line of sight.
pub mod perception;
/// Where Raziel's head looks in a scene.
pub mod gaze;
/// The sounds of objects and places, and what plays them.
pub mod noises;
pub mod speakers;
pub mod spiral;
pub mod score;
/// The hum of Raziel's powers.
pub mod hum;
pub mod soundscape;
/// What the voices say, written over the picture.
pub mod subtitles;
/// The advice of the tutorial.
pub mod hint;
/// The original's letters, the title and the main menu.
pub mod letters;
pub mod settings;
pub mod title;
pub mod title_view;
/// The camera that follows Raziel.
pub mod camera_feelers;
pub mod follow_camera;
pub mod flames;
pub mod weather;
pub mod whirl;
pub mod glows;
pub mod trails;
pub mod spells;
#[allow(dead_code)]
pub mod frame;
pub mod pace;
pub mod pad;
pub mod rumble;
#[allow(dead_code)]
pub mod input;
#[allow(dead_code)]
pub mod interaction;
#[allow(dead_code)]
pub mod lighting;
pub mod torchlight;
pub mod live;
#[allow(dead_code)]
pub mod placed;
pub mod picture;
mod turning;
pub mod doorway;
pub mod next_rooms;
pub mod play;
/// Raziel's airborne physics from the original.
pub mod pickups;
#[allow(dead_code)]
pub mod player_health;
pub mod player_physics;
#[allow(dead_code)]
pub mod realm;
pub mod region;
pub mod route;
#[allow(dead_code)]
pub mod render_backend;
#[allow(dead_code)]
pub mod scene;
pub mod scenes;
#[allow(dead_code)]
pub mod script_camera;
pub mod script_clock;
/// The host animation cues of the unit's armed script.
#[allow(dead_code)]
pub mod script_anim;
/// The unit's armed script voices behind the `--cutscene` timeline.
#[allow(dead_code)]
pub mod script_voice;
#[allow(dead_code)]
pub mod shadows;
pub mod shatter;
pub mod shot;
#[allow(dead_code)]
pub mod spawn;
#[allow(dead_code)]
pub mod state;
#[allow(dead_code)]
#[allow(dead_code)]
pub mod tracker;
#[allow(dead_code)]
pub mod world;
// Windowed voice playback for `--cutscene`; headless never builds it.
#[allow(dead_code)]
pub mod voice;
#[allow(dead_code)]
pub mod warp;

/// Typed engine failures.
///
/// `UnsupportedState` is the state machine's only failure: an illegal or
/// not-yet-implemented transition is data, not a panic.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    UnsupportedState { from: GameState, event: StateEvent },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedState { from, event } => {
                write!(f, "unsupported state transition from {from:?} on {event:?}")
            }
        }
    }
}

impl std::error::Error for EngineError {}

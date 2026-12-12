//! A placed monster's AI settings at creation: the model variant's defaults
//! combined with the placed record's parameter list, in the original
//! initialiser's order (`docs/notes/monster-params.md` §2 and §7).

use crate::level::InstanceParam;
use crate::monster_data::{MonsterAttributes, MonsterVariant};

/// The default horizontal vision cone: `0x800` (180 degrees).
pub const DEFAULT_CONE_HORIZONTAL: i16 = 0x800;
/// The default vertical vision cone: `0x400` (90 degrees).
pub const DEFAULT_CONE_VERTICAL: i16 = 0x400;
/// The state number before the first state is entered.
pub const NO_STATE: i32 = -1;

/// The settings the AI states read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterSetup {
    /// The variant actually used (the selector clamped to the variant count).
    pub variant_index: usize,
    pub variant: MonsterVariant,
    /// Current behaviour (`B+0x26E`) and the remembered initial one (`+0x26F`).
    pub behaviour: u8,
    pub initial_behaviour: u8,
    /// Triggered behaviour (`B+0x270`).
    pub triggered_behaviour: u8,
    /// Command 4 or the variant default (`B+0x248`).
    pub distance_a: i16,
    /// Command 5 or the variant default (`B+0x250`).
    pub distance_b: i16,
    /// Command 22 or the variant default (`B+0x252`).
    pub sense_radius: i16,
    /// Commands 23 and 24, in 4096-per-turn angle units.
    pub cone: [i16; 2],
    /// Command 14: the zones the monster may chase in; empty = anywhere.
    pub zones: Vec<i16>,
    /// Command 9: drops a soul on death; the value feeds the soul's timer.
    pub soul: Option<i16>,
    /// The realm flag: the variant's spectral byte, toggled by command 3.
    pub spectral: bool,
    /// Model flag `0x10000`.
    pub boss: bool,
    /// The whole model flags word: the kind key of the function-table
    /// registry (`docs/notes/monster-params.md` §8).
    pub model_flags: u32,
}

/// `arg × 4096 / 360` truncated toward zero, as the initialiser converts
/// degrees.
fn degrees_to_angle(degrees: i32) -> i16 {
    (degrees.wrapping_mul(0x1000) / 360) as i16
}

impl MonsterSetup {
    /// Build the settings. `None` when the model lists no variant.
    pub fn new(attributes: &MonsterAttributes, params: &[InstanceParam]) -> Option<Self> {
        let first = |param: &InstanceParam| param.args.first().copied().unwrap_or(0);
        // Pass 1: the command walk. Some commands store at once (the variant
        // selector, the cone, the lists, the soul); the others are held until
        // the variant defaults have been written.
        let mut selector = attributes.default_variant;
        let mut cone = [DEFAULT_CONE_HORIZONTAL, DEFAULT_CONE_VERTICAL];
        let mut zones = Vec::new();
        let mut soul = None;
        let mut toggle_realm = false;
        let (mut initial, mut triggered) = (None, None);
        let (mut distance_a, mut distance_b, mut sense) = (0, 0, 0);
        for param in params {
            match param.command {
                1 => initial = Some(first(param) as u8),
                2 => triggered = Some(first(param) as u8),
                3 => toggle_realm = true,
                4 => distance_a = first(param),
                5 => distance_b = first(param),
                6 => selector = first(param) as u8,
                9 => soul = Some(if param.args.is_empty() { 0 } else { first(param) as i16 }),
                14 => zones = param.args.iter().map(|&arg| arg as i16).collect(),
                22 => sense = first(param),
                23 => cone[0] = degrees_to_angle(first(param)),
                24 => cone[1] = degrees_to_angle(first(param)),
                _ => {}
            }
        }
        // Pass 2: the variant defaults. The selector is clamped to the last
        // variant.
        let count = attributes.variants.len();
        if count == 0 {
            return None;
        }
        let variant_index = usize::from(selector).min(count - 1);
        let variant = attributes.variants[variant_index];
        let mut setup = Self {
            variant_index,
            variant,
            behaviour: variant.initial_behaviour,
            initial_behaviour: variant.initial_behaviour,
            triggered_behaviour: variant.triggered_behaviour,
            distance_a: variant.distance_a,
            distance_b: variant.distance_b,
            sense_radius: variant.sense_radius,
            cone,
            zones,
            soul,
            spectral: variant.spectral,
            boss: attributes.flags & 0x10000 != 0,
            model_flags: attributes.flags,
        };
        // Pass 3: the held commands. Distances and the radius apply only
        // when non-zero.
        if let Some(value) = initial {
            setup.behaviour = value;
            setup.initial_behaviour = value;
        }
        if let Some(value) = triggered {
            setup.triggered_behaviour = value;
        }
        if toggle_realm {
            setup.spectral = !setup.spectral;
        }
        if distance_b != 0 {
            setup.distance_b = distance_b as i16;
        }
        if distance_a != 0 {
            setup.distance_a = distance_a as i16;
        }
        if sense != 0 {
            setup.sense_radius = sense as i16;
        }
        // Triggered behaviour 8 forces behaviour 4 unless it is 4 or 16.
        if setup.triggered_behaviour == 8 && !matches!(setup.initial_behaviour, 4 | 16) {
            setup.behaviour = 4;
            setup.initial_behaviour = 4;
        }
        Some(setup)
    }

    /// One report line.
    pub fn line(&self) -> String {
        let zones = self.zones.iter().map(i16::to_string).collect::<Vec<_>>().join(",");
        format!(
            "setup variant={} behaviour={} triggered={} sense={} cone={},{} distance_a={} distance_b={} zones={} soul={} spectral={} boss={}",
            self.variant_index,
            self.behaviour,
            self.triggered_behaviour,
            self.sense_radius,
            self.cone[0],
            self.cone[1],
            self.distance_a,
            self.distance_b,
            if zones.is_empty() { "-".to_string() } else { zones },
            self.soul.map_or_else(|| "-".to_string(), |value| value.to_string()),
            u8::from(self.spectral),
            u8::from(self.boss)
        )
    }
}

/// How far below a monster the creation probe looks for ground before the
/// "on ground" flag is set (the probe's minimum depth while the flag is clear).
pub const GROUND_PROBE_DEPTH: i32 = 400;

/// The first state for a fresh monster, as the default creation routine picks
/// it from the behaviour: 4 → 20, 16 → 26, 13 → 23, otherwise 2 on ground and
/// 4 in the air.
pub fn initial_state(behaviour: u8, on_ground: bool) -> i32 {
    match behaviour {
        4 => 20,
        16 => 26,
        13 => 23,
        _ if on_ground => 2,
        _ => 4,
    }
}

/// The kinds whose own creation routine switches to state 2 after the
/// default one, unconditionally for a fresh monster: the soul (`4`) and four
/// boss kinds. The wall crawler (`0x102`) does it only when an attach probe
/// succeeds, which is not modelled.
pub const KINDS_STARTING_IN_STATE_2: [u32; 5] = [0x4, 0x10202, 0x10082, 0x410002, 0x10102];

/// One live monster's AI state: its settings, the state number and the
/// state-switch bookkeeping (`docs/notes/monster-params.md` §3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterBrain {
    pub setup: MonsterSetup,
    state: i32,
    previous: i32,
    entry_pending: bool,
    on_ground: bool,
}

impl MonsterBrain {
    /// A fresh monster: no state until [`MonsterBrain::create`].
    pub fn new(setup: MonsterSetup) -> Self {
        Self { setup, state: NO_STATE, previous: NO_STATE, entry_pending: false, on_ground: false }
    }

    /// The creation step: the ground probe sets the "on ground" flag, the
    /// initial state is switched to and its entry runs at once.
    pub fn create(&mut self, on_ground: bool) {
        self.on_ground = on_ground;
        self.switch(initial_state(self.setup.behaviour, on_ground));
        // A kind's own routine runs the default one first, then may switch
        // again before the pending entry runs.
        if KINDS_STARTING_IN_STATE_2.contains(&self.setup.model_flags) {
            self.switch(2);
        }
        self.run_pending_entry();
    }

    pub fn state(&self) -> i32 {
        self.state
    }

    pub fn previous(&self) -> i32 {
        self.previous
    }

    pub fn on_ground(&self) -> bool {
        self.on_ground
    }

    pub fn entry_pending(&self) -> bool {
        self.entry_pending
    }

    /// The deferred switch: the previous state is remembered only when no
    /// entry is already pending; the new state's entry runs after the current
    /// process returns.
    pub fn switch(&mut self, state: i32) {
        if !self.entry_pending {
            self.previous = self.state;
        }
        self.state = state;
        self.entry_pending = true;
    }

    /// Run the pending entry. The state entries are not modelled yet, so this
    /// only clears the pending bit.
    pub fn run_pending_entry(&mut self) {
        self.entry_pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster_data::tests::synthetic_monster;

    fn attributes(variants: &[(i16, i16, u8, u8, bool)]) -> MonsterAttributes {
        MonsterAttributes::parse(&synthetic_monster(0, variants)).expect("monster")
    }

    fn param(command: u16, args: &[i32]) -> InstanceParam {
        InstanceParam { command, args: args.to_vec() }
    }

    #[test]
    fn no_list_takes_the_variant_defaults() {
        let setup = MonsterSetup::new(&attributes(&[(640, 240, 2, 6, true)]), &[]).unwrap();
        assert_eq!((setup.behaviour, setup.triggered_behaviour), (2, 6));
        assert_eq!((setup.sense_radius, setup.distance_a, setup.distance_b), (640, 1000, 500));
        assert_eq!(setup.cone, [0x800, 0x400]);
        assert!(setup.spectral && setup.boss);
        assert_eq!(setup.soul, None);
    }

    #[test]
    fn the_list_overrides_after_the_defaults() {
        let model = attributes(&[(640, 240, 2, 11, false), (900, 128, 1, 11, false)]);
        let list = [
            param(6, &[5]),
            param(1, &[4]),
            param(2, &[8]),
            param(22, &[6000]),
            param(23, &[90]),
            param(14, &[-4796, -4795]),
            param(9, &[70]),
            param(3, &[]),
            param(5, &[0]),
        ];
        let setup = MonsterSetup::new(&model, &list).unwrap();
        assert_eq!(setup.variant_index, 1, "selector 5 clamps to the last variant");
        assert_eq!((setup.behaviour, setup.triggered_behaviour), (4, 8));
        assert_eq!(setup.sense_radius, 6000);
        assert_eq!(setup.cone, [1024, 0x400], "90 degrees");
        assert_eq!(setup.zones, vec![-4796, -4795]);
        assert_eq!(setup.soul, Some(70));
        assert!(setup.spectral, "command 3 toggles the realm flag");
        assert_eq!(setup.distance_b, 500, "a zero distance keeps the default");
    }

    #[test]
    fn the_initial_state_follows_the_behaviour_and_the_ground() {
        assert_eq!(initial_state(4, true), 20);
        assert_eq!(initial_state(16, false), 26);
        assert_eq!(initial_state(13, true), 23);
        assert_eq!(initial_state(2, true), 2);
        assert_eq!(initial_state(2, false), 4);
        assert_eq!(initial_state(0, true), 2);
    }

    #[test]
    fn switching_remembers_the_previous_state_once_per_entry() {
        let setup = MonsterSetup::new(&attributes(&[(640, 240, 2, 6, false)]), &[]).unwrap();
        let mut brain = MonsterBrain::new(setup.clone());
        assert_eq!(brain.state(), NO_STATE);
        brain.create(true);
        assert_eq!((brain.state(), brain.previous(), brain.entry_pending()), (2, NO_STATE, false));
        brain.switch(13);
        brain.switch(19);
        assert_eq!((brain.state(), brain.previous()), (19, 2), "the second switch keeps the first previous");
        brain.run_pending_entry();
        brain.switch(2);
        assert_eq!(brain.previous(), 19);

        let mut soul = MonsterBrain::new(MonsterSetup { model_flags: 0x4, ..setup });
        soul.create(false);
        assert_eq!((soul.state(), soul.previous()), (2, NO_STATE), "the soul kind starts in 2 even in the air");
    }

    #[test]
    fn triggered_behaviour_8_forces_behaviour_4() {
        let model = attributes(&[(640, 240, 2, 8, false)]);
        let setup = MonsterSetup::new(&model, &[]).unwrap();
        assert_eq!((setup.behaviour, setup.initial_behaviour), (4, 4));
        let kept = MonsterSetup::new(&model, &[param(1, &[16])]).unwrap();
        assert_eq!(kept.behaviour, 16, "16 is kept");
        assert_eq!(MonsterSetup::new(&model, &[param(9, &[])]).unwrap().soul, Some(0));
    }
}

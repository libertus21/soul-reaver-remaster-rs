//! How transparent a body is while it comes and goes
//! (`docs/notes/particles.md` §18): 0 is solid and [`ALL`] is not there.

use crate::engine::realm::{Plane, Realm, MORPH_DONE};

pub const ALL: i32 = 0x1000;
/// A body of both realms is gone from one third of the change on, and comes back
/// in the last one.
const THIRD: i32 = 333;
/// In the spectral realm Zephon and his legs show themselves for a while, over and over.
/// In ticks: it waits, comes, stays, goes and waits longer.
const PEEK: [i32; 5] = [119, 59, 119, 59, 594];

/// A transparency that goes to another one frame by frame.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Fading {
    now: i32,
    goal: i32,
    step: i32,
}

impl Fading {
    pub fn now(&self) -> i32 {
        self.now
    }

    pub fn set(&mut self, now: i32) {
        *self = Self { now, goal: now, step: 0 };
    }

    /// Go to `goal` in so many frames.
    pub fn to(&mut self, goal: i32, frames: i32) {
        let way = goal - self.now;
        let step = way / frames.max(1);
        (self.goal, self.step) = (goal, if step == 0 { way.signum() } else { step });
    }

    /// One frame of 1/30 s.
    pub fn frame(&mut self) {
        let next = self.now + self.step;
        self.now = if self.step < 0 { next.max(self.goal) } else { next.min(self.goal) };
    }
}

/// How far the world is into the spectral realm, 4096 for all. Unlike that of the
/// rooms it goes at an even speed.
fn spectral_share(realm: &Realm) -> i32 {
    let way = i32::from(realm.morph_time()) * ALL / i32::from(MORPH_DONE);
    // Settled, the plane is already the new one and the time stays at its end.
    match (realm.settled(), realm.world_plane()) {
        (Some(Plane::Material), _) => 0,
        (Some(Plane::Spectral), _) => ALL,
        (None, Plane::Material) => way,
        (None, Plane::Spectral) => ALL - way,
    }
}

/// What is `own` transparent in its realm goes over to nothing in the other.
pub fn one_realm(own: i32, spectral: bool, realm: &Realm) -> i32 {
    let share = spectral_share(realm);
    let share = if spectral { share } else { ALL - share };
    ALL - ((ALL - own) * share >> 12)
}

/// A body of both realms, as transparent as this in the material and in the
/// spectral one.
pub fn both_realms([material, spectral]: [i32; 2], realm: &Realm) -> i32 {
    let (from, to) = match realm.world_plane() {
        Plane::Material => (material, spectral),
        Plane::Spectral => (spectral, material),
    };
    match i32::from(realm.morph_time()) {
        _ if realm.settled().is_some() => from,
        time if time < THIRD => from + (ALL - from) * time / THIRD,
        time if time <= 2 * THIRD => ALL,
        time => (ALL + (time - 2 * THIRD) * (to - ALL) / THIRD).max(0),
    }
}

/// Whether nobody sees how a body of both realms changes its place.
pub fn unseen(realm: &Realm) -> bool {
    i32::from(realm.morph_time()) >= THIRD
}

/// How much light the glow of a body as transparent as this has, of 4096. `None` is
/// as much as it has by itself. While the realm is settled the original takes the
/// transparency itself for it, so the glow of a body that is going grows.
pub fn glow(haze: i32, realm: &Realm) -> Option<i32> {
    match realm.settled() {
        None => Some(ALL - haze),
        Some(_) => (haze != 0).then_some(haze),
    }
}

/// How Zephon and his legs show themselves in the spectral realm.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Peek {
    ticks: Option<i32>,
}

impl Peek {
    pub fn tick(&mut self, realm: &Realm) {
        let settled = realm.settled();
        let shown: i32 = PEEK[..4].iter().sum();
        self.ticks = match self.ticks {
            None => (settled == Some(Plane::Spectral)).then_some(0),
            Some(ticks) if ticks >= shown + PEEK[4] || ticks >= shown && settled == Some(Plane::Material) => None,
            Some(ticks) => Some(ticks + 1),
        };
    }

    /// It has begun to, and goes on to the end though the realm changes.
    pub fn busy(&self) -> bool {
        self.ticks.is_some()
    }

    /// How much of it shows there, 4096 for all.
    pub fn shows(&self) -> i32 {
        let ticks = self.ticks.unwrap_or(0);
        let [waits, comes, stays, goes, _] = PEEK;
        let risen = (ticks - waits) * ALL / comes;
        let left = (waits + comes + stays + goes - ticks) * ALL / goes;
        risen.min(left).clamp(0, ALL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::realm::TICK_TIME_MULT;

    /// The world after so many ticks of a change.
    fn changing(mut realm: Realm, ticks: usize) -> Realm {
        realm.request_shift();
        (0..ticks).for_each(|_| drop(realm.step(TICK_TIME_MULT)));
        realm
    }

    #[test]
    fn it_gets_there_in_the_frames_it_is_given() {
        let mut fading = Fading::default();
        fading.to(ALL, 100);
        let frames = (1..200).find(|_| {
            fading.frame();
            fading.now() == ALL
        });
        assert_eq!(frames, Some(103), "whole steps of 40");
        fading.frame();
        assert_eq!(fading.now(), ALL);
        fading.to(ALL - 3, 20);
        fading.frame();
        assert_eq!(fading.now(), ALL - 1, "at least one at a time");
        fading.set(7);
        fading.frame();
        assert_eq!(fading.now(), 7);
    }

    #[test]
    fn the_creatures_of_a_realm_come_and_go_with_it() {
        let seen = |ticks| [false, true].map(|spectral| one_realm(0, spectral, &changing(Realm::default(), ticks)));
        assert_eq!([false, true].map(|spectral| one_realm(0, spectral, &Realm::default())), [0, ALL]);
        assert_eq!(seen(25), [ALL / 4, ALL * 3 / 4]);
        assert_eq!(seen(100), [ALL, 0]);
        let back = changing(Realm::settled_spectral(), 25);
        assert_eq!([false, true].map(|spectral| one_realm(0, spectral, &back)), [ALL * 3 / 4, ALL / 4]);
        assert_eq!(one_realm(0x800, false, &Realm::default()), 0x800);
        assert_eq!(one_realm(0x800, false, &changing(Realm::default(), 50)), 0xC00);
    }

    #[test]
    fn a_glow_goes_with_the_realm_and_against_its_body() {
        let settled = Realm::default();
        assert_eq!([0, 0x400, ALL].map(|haze| glow(haze, &settled)), [None, Some(0x400), Some(ALL)]);
        let realm = changing(settled, 50);
        assert_eq!([0, 0x400, ALL].map(|haze| glow(haze, &realm)), [Some(ALL), Some(0xC00), Some(0)]);
    }

    #[test]
    fn who_is_in_both_goes_and_comes_back() {
        let at = |ticks| both_realms([0, 0xC00], &changing(Realm::default(), ticks));
        assert_eq!([0, 40, 60, 100].map(at), [0, ALL, ALL, 0xC00]);
        assert!((1..ALL).contains(&at(20)) && (0xC00..ALL).contains(&at(90)));
        assert!(!unseen(&changing(Realm::default(), 33)) && unseen(&changing(Realm::default(), 34)));
        assert!(unseen(&Realm::default()), "at once if the change is");
    }

    #[test]
    fn a_leg_of_zephon_shows_itself_now_and_then() {
        let (mut peek, realm) = (Peek::default(), Realm::settled_spectral());
        let shown: Vec<_> = (0..1000).map(|_| { peek.tick(&realm); peek.shows() }).collect();
        assert_eq!([0, 118, 180, 290, 360, 900].map(|tick| shown[tick]), [0, 0, ALL, ALL, 0, 0]);
        let mut again = shown[952..].iter();
        assert!(again.all(|&shows| shows == 0));
        let mut away = Peek::default();
        (0..200).for_each(|_| away.tick(&Realm::default()));
        assert_eq!(away, Peek::default());
    }
}

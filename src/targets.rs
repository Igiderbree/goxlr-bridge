//! Direct targets of the `target` action: resolution of Wave Link names to ids, and the state a
//! button LED shows. Pure (matrix in, answer out), so every rule is tested without Wave Link.
//!
//! Wave Link has a master per channel (level, mute: applies to all mixes) and per mix. So a
//! "row" is the channel master and a "column" the mix master; a "set" is a list of cells.

use crate::engine::Matrix;
use crate::model::Target;
use crate::model::{CellName, TargetSel};

#[derive(Debug, Clone, PartialEq)]
pub enum Resolved {
    /// Cell, channel master or mix master.
    Single(Target),
    /// An own group of cells.
    Cells(Vec<Target>),
}

impl Resolved {
    /// Every Wave Link target a mute or level change goes to.
    pub fn targets(&self) -> Vec<Target> {
        match self {
            Resolved::Single(t) => vec![t.clone()],
            Resolved::Cells(c) => c.clone(),
        }
    }

    /// Channel ids that a "mute everywhere" (long press) affects.
    pub fn channels(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .targets()
            .into_iter()
            .filter_map(|t| match t {
                Target::Cell { channel, .. } | Target::Channel { channel } => Some(channel),
                Target::Mix { .. } => None,
            })
            .collect();
        v.dedup();
        v
    }
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

fn channel_id(m: &Matrix, name: &str) -> Result<String, String> {
    m.channels.iter().find(|c| norm(&c.name) == norm(name)).map(|c| c.id.clone()).ok_or_else(|| format!("Kanal `{name}` gibt es in Wave Link nicht"))
}

fn mix_id(m: &Matrix, name: &str) -> Result<String, String> {
    m.mixes.iter().find(|x| norm(&x.name) == norm(name)).map(|x| x.id.clone()).ok_or_else(|| format!("Mix `{name}` gibt es in Wave Link nicht"))
}

fn cell(m: &Matrix, c: &CellName) -> Result<Target, String> {
    let channel = channel_id(m, &c.channel)?;
    let mix = mix_id(m, &c.mix)?;
    let has = m.channels.iter().any(|ch| ch.id == channel && ch.mixes.iter().any(|x| x.id == mix));
    if !has {
        return Err(format!("`{}` hat im Mix `{}` keine Zelle", c.channel, c.mix));
    }
    Ok(Target::Cell { channel, mix })
}

/// Names (case-insensitive, trimmed) to Wave Link ids.
pub fn resolve(sel: &TargetSel, m: &Matrix) -> Result<Resolved, String> {
    Ok(match sel {
        TargetSel::Cell { channel, mix } => Resolved::Single(cell(m, &CellName { channel: channel.clone(), mix: mix.clone() })?),
        TargetSel::Row { channel } => Resolved::Single(Target::Channel { channel: channel_id(m, channel)? }),
        TargetSel::Column { mix } => Resolved::Single(Target::Mix { mix: mix_id(m, mix)? }),
        TargetSel::Set { cells } => Resolved::Cells(cells.iter().map(|c| cell(m, c)).collect::<Result<Vec<_>, _>>()?),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MuteState {
    Unmuted,
    Muted,
    /// Partly muted: a set with some cells muted, or a channel whose master is on but that is
    /// muted in some mixes.
    Mixed,
}

/// Mute state of a resolved target. `muted` answers for one Wave Link target and already knows
/// the bridge's own mute (monitor cell in direct mode counts as the user's mute, not Wave Link's).
pub fn mute_state(r: &Resolved, m: &Matrix, muted: impl Fn(&Target) -> bool) -> MuteState {
    let fold = |list: Vec<bool>| match (list.iter().all(|x| *x), list.iter().any(|x| *x)) {
        (true, _) if !list.is_empty() => MuteState::Muted,
        (_, true) => MuteState::Mixed,
        _ => MuteState::Unmuted,
    };
    match r {
        Resolved::Single(t @ Target::Channel { channel }) => {
            if muted(t) {
                return MuteState::Muted;
            }
            let cells: Vec<bool> = m
                .channels
                .iter()
                .find(|c| c.id == *channel)
                .map(|c| c.mixes.iter().map(|x| muted(&Target::Cell { channel: channel.clone(), mix: x.id.clone() })).collect())
                .unwrap_or_default();
            if cells.iter().any(|x| *x) {
                MuteState::Mixed
            } else {
                MuteState::Unmuted
            }
        }
        // a mix master is its own state: many mixes always have a few muted channels
        Resolved::Single(t) => {
            if muted(t) {
                MuteState::Muted
            } else {
                MuteState::Unmuted
            }
        }
        Resolved::Cells(c) => fold(c.iter().map(&muted).collect()),
    }
}

/// What a key shows for a target (Stream Deck, web UI): mute state and level. `mon_cell` is the
/// mic cell in the monitor mix while direct monitoring owns it; its mute is the user's mute.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Status {
    pub state: MuteState,
    /// Muted "everywhere" by a long press: also a cell target counts as muted then.
    pub all: bool,
    pub level: Option<f32>,
}

pub fn status(sel: &TargetSel, m: &Matrix, mon_cell: Option<&Target>, user_mute: bool, muted_all: &[String]) -> Result<Status, String> {
    let r = resolve(sel, m)?;
    let all = r.channels().iter().any(|c| muted_all.contains(c));
    let state = if all { MuteState::Muted } else { mute_state(&r, m, |t| if Some(t) == mon_cell { user_mute } else { m.muted(t).unwrap_or(false) }) };
    Ok(Status { state, all, level: level(&r, m) })
}

/// Current level of a resolved target (a set: its first cell).
pub fn level(r: &Resolved, m: &Matrix) -> Option<f32> {
    r.targets().first().and_then(|t| m.level(t))
}

/// Next value of "toggle between two values": `b` when the target stands at `a`, otherwise `a`.
pub fn toggle2(current: Option<f32>, a: f32, b: f32) -> f32 {
    match current {
        Some(c) if (c - a).abs() < 0.02 => b,
        _ => a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{MCell, MChannel, MMix};

    fn m() -> Matrix {
        let ch = |id: &str, name: &str, cells: &[(&str, bool)]| MChannel {
            id: id.into(),
            name: name.into(),
            kind: "Hardware".into(),
            level: 1.0,
            muted: false,
            mixes: cells.iter().map(|(x, mu)| MCell { id: (*x).into(), level: 0.5, muted: *mu }).collect(),
        };
        Matrix {
            channels: vec![ch("mic", "Mic", &[("p", false), ("s", true), ("c", false)]), ch("mus", "Music", &[("p", false), ("s", false)])],
            mixes: vec![
                MMix { id: "p".into(), name: "Personal Mix".into(), level: 1.0, muted: false },
                MMix { id: "s".into(), name: "Stream Mix".into(), level: 1.0, muted: true },
                MMix { id: "c".into(), name: "Chat Mix".into(), level: 1.0, muted: false },
            ],
        }
    }

    fn wl(mx: &Matrix) -> impl Fn(&Target) -> bool + '_ {
        |t| mx.muted(t).unwrap_or(false)
    }

    #[test]
    fn names_resolve_case_insensitively_to_ids() {
        let mx = m();
        assert_eq!(resolve(&TargetSel::Cell { channel: "mic".into(), mix: " stream mix ".into() }, &mx).unwrap(), Resolved::Single(Target::Cell { channel: "mic".into(), mix: "s".into() }));
        assert_eq!(resolve(&TargetSel::Row { channel: "Music".into() }, &mx).unwrap(), Resolved::Single(Target::Channel { channel: "mus".into() }));
        assert_eq!(resolve(&TargetSel::Column { mix: "Chat Mix".into() }, &mx).unwrap(), Resolved::Single(Target::Mix { mix: "c".into() }));
        let e = resolve(&TargetSel::Row { channel: "Game".into() }, &mx).unwrap_err();
        assert!(e.contains("Game"), "{e}");
        let e = resolve(&TargetSel::Cell { channel: "Music".into(), mix: "Chat Mix".into() }, &mx).unwrap_err();
        assert!(e.contains("keine Zelle"), "{e}");
        let set = TargetSel::Set { cells: vec![CellName { channel: "Mic".into(), mix: "Personal Mix".into() }, CellName { channel: "Music".into(), mix: "Stream Mix".into() }] };
        assert_eq!(resolve(&set, &mx).unwrap().targets().len(), 2);
    }

    #[test]
    fn mixed_state_for_sets_and_for_a_channel_muted_in_some_mixes() {
        let mx = m();
        let r = |s: TargetSel| resolve(&s, &mx).unwrap();
        // the mic channel master is on, but it is muted in the stream mix
        assert_eq!(mute_state(&r(TargetSel::Row { channel: "Mic".into() }), &mx, wl(&mx)), MuteState::Mixed);
        assert_eq!(mute_state(&r(TargetSel::Row { channel: "Music".into() }), &mx, wl(&mx)), MuteState::Unmuted);
        // a mix master only knows itself
        assert_eq!(mute_state(&r(TargetSel::Column { mix: "Stream Mix".into() }), &mx, wl(&mx)), MuteState::Muted);
        assert_eq!(mute_state(&r(TargetSel::Column { mix: "Personal Mix".into() }), &mx, wl(&mx)), MuteState::Unmuted);
        let two = |a: &str, b: &str| TargetSel::Set { cells: vec![CellName { channel: "Mic".into(), mix: a.into() }, CellName { channel: "Mic".into(), mix: b.into() }] };
        assert_eq!(mute_state(&r(two("Stream Mix", "Personal Mix")), &mx, wl(&mx)), MuteState::Mixed);
        assert_eq!(mute_state(&r(two("Personal Mix", "Chat Mix")), &mx, wl(&mx)), MuteState::Unmuted);
        let mut all = mx.clone();
        all.channels[0].mixes.iter_mut().for_each(|c| c.muted = true);
        assert_eq!(mute_state(&resolve(&two("Personal Mix", "Chat Mix"), &all).unwrap(), &all, wl(&all)), MuteState::Muted);
        // a channel master that is muted wins over its cells
        all.channels[1].muted = true;
        assert_eq!(mute_state(&resolve(&TargetSel::Row { channel: "Music".into() }, &all).unwrap(), &all, wl(&all)), MuteState::Muted);
    }

    #[test]
    fn the_bridge_mute_of_the_monitor_cell_is_not_the_users_mute() {
        let mut mx = m();
        mx.channels[0].mixes[0].muted = true; // the bridge muted mic x personal (direct monitoring)
        mx.channels[0].mixes[1].muted = false;
        let r = resolve(&TargetSel::Row { channel: "Mic".into() }, &mx).unwrap();
        // the engine answers for that cell with the user's own mute (here: not muted)
        let user = |t: &Target| match t {
            Target::Cell { channel, mix } if channel == "mic" && mix == "p" => false,
            t => mx.muted(t).unwrap_or(false),
        };
        assert_eq!(mute_state(&r, &mx, user), MuteState::Unmuted);
        assert_eq!(mute_state(&r, &mx, wl(&mx)), MuteState::Mixed, "only Wave Link's view would call it mixed");
    }

    #[test]
    fn status_knows_the_monitor_cell_belongs_to_the_bridge() {
        let mut mx = m();
        mx.channels[0].mixes[1].muted = false;
        mx.channels[0].mixes[0].muted = true; // bridge mute (direct monitoring)
        let mon = Target::Cell { channel: "mic".into(), mix: "p".into() };
        let row = TargetSel::Row { channel: "Mic".into() };
        assert_eq!(status(&row, &mx, Some(&mon), false, &[]).unwrap().state, MuteState::Unmuted);
        assert_eq!(status(&row, &mx, None, false, &[]).unwrap().state, MuteState::Mixed);
        let c = TargetSel::Cell { channel: "Mic".into(), mix: "Personal Mix".into() };
        assert_eq!(status(&c, &mx, Some(&mon), true, &[]).unwrap(), Status { state: MuteState::Muted, all: false, level: Some(0.5) });
        assert!(status(&TargetSel::Row { channel: "x".into() }, &mx, None, false, &[]).is_err());
        // a long press muted the channel: its unmuted cell counts as muted too
        let open = TargetSel::Cell { channel: "Mic".into(), mix: "Stream Mix".into() };
        let s = status(&open, &mx, None, false, &["mic".to_string()]).unwrap();
        assert_eq!((s.state, s.all), (MuteState::Muted, true));
    }

    #[test]
    fn toggle_between_two_values() {
        assert_eq!(toggle2(Some(1.0), 1.0, 0.3), 0.3);
        assert_eq!(toggle2(Some(0.3), 1.0, 0.3), 1.0);
        assert_eq!(toggle2(Some(0.6), 1.0, 0.3), 1.0, "anywhere else: the first value");
        assert_eq!(toggle2(None, 1.0, 0.3), 1.0);
        assert_eq!(resolve(&TargetSel::Column { mix: "Personal Mix".into() }, &m()).unwrap().channels(), Vec::<String>::new());
    }
}

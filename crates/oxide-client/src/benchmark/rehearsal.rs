//! `--rehearse`: a world of the player's played from a script, with their options and mods, so
//! that a frame log can be taken of the same doings again and again. The standard benchmark is
//! for comparing machines and builds; this is for what only a real world shows. Run it on a copy
//! of the data folder (`OXIDE_HOME`): the world is played, and saved at the end.
//!
//! The first line names the world by its folder in `saves`. Each other line is a time in
//! seconds since the world was entered and what is done then:
//!
//! ```text
//! world New World
//! 0 say /time set 6000
//! 2 key M              a key pressed and let go
//! 3 down SPACE         a key held, until `up`
//! 4 look 90 10         yaw and pitch, as F3 shows them
//! 5 turn 20            degrees a second, until another
//! 6 go 0 0 20          blocks a second along x, y and z, until another
//! 7 travel 3 0 90 0    to a dimension, there
//! 8 engines 300        BuildCraft's engines, at work, about the player
//! 9 part still         what the frames from here on are called in the log; `-` for none
//! 10 shot a.png        a picture of the frame, beside the script
//! 12 end
//! ```

use anyhow::{Context, Result, bail};
use glam::DVec3;
use winit::keyboard::KeyCode;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Say(String),
    Down(KeyCode),
    Up(KeyCode),
    Look(f32, f32),
    Turn(f32),
    Go(DVec3),
    Travel(i8, DVec3),
    Engines(usize),
    Part(String),
    Shot(std::path::PathBuf),
    End,
}

pub struct Rehearsal {
    pub world: String,
    /// The steps not done yet, the last first.
    steps: Vec<(f64, Step)>,
    /// How long the world has been played.
    played: f64,
    pub turning: f32,
    pub going: DVec3,
}

impl Rehearsal {
    pub fn read(path: &std::path::Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("Reading the rehearsal {}", path.display()))?;
        let folder = path.parent().unwrap_or(std::path::Path::new("."));
        Self::parse(&text, folder)
    }

    fn parse(text: &str, folder: &std::path::Path) -> Result<Self> {
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let world = lines
            .next()
            .and_then(|line| line.strip_prefix("world "))
            .context("A rehearsal's first line is `world <folder>`")?
            .to_owned();
        let mut steps = Vec::new();
        for line in lines {
            let step = Self::step(line, folder).with_context(|| format!("In `{line}`"))?;
            steps.push(step);
        }
        // Those of the same time stay in their order.
        steps.reverse();
        steps.sort_by(|(a, _), (b, _)| b.total_cmp(a));
        if !steps.iter().any(|(_, step)| *step == Step::End) {
            bail!("A rehearsal has to `end`");
        }
        Ok(Self {
            world,
            steps,
            played: 0.,
            turning: 0.,
            going: DVec3::ZERO,
        })
    }

    fn step(line: &str, folder: &std::path::Path) -> Result<(f64, Step)> {
        let (at, rest) = line.split_once(' ').context("a time, then what to do")?;
        let (what, with) = rest.split_once(' ').unwrap_or((rest, ""));
        let numbers = || -> Result<Vec<f64>> {
            with.split_whitespace()
                .map(|number| Ok(number.parse()?))
                .collect()
        };
        let key = || crate::key_names::from_name(with).context("no such key");
        let step = match (what, numbers().unwrap_or_default().as_slice()) {
            ("say", _) => Step::Say(with.into()),
            ("down", _) => Step::Down(key()?),
            ("up", _) => Step::Up(key()?),
            ("look", [yaw, pitch]) => Step::Look(*yaw as f32, *pitch as f32),
            ("turn", [speed]) => Step::Turn(*speed as f32),
            ("go", [x, y, z]) => Step::Go(DVec3::new(*x, *y, *z)),
            ("travel", [to, x, y, z]) => Step::Travel(*to as i8, DVec3::new(*x, *y, *z)),
            ("engines", [count]) => Step::Engines(*count as usize),
            ("part", _) => Step::Part(with.trim_start_matches('-').replace(',', " ")),
            ("shot", _) => Step::Shot(folder.join(with)),
            ("end", _) => Step::End,
            _ => bail!("not a step"),
        };
        Ok((at.parse()?, step))
    }

    /// The steps that are due after `seconds` more of play.
    pub fn due(&mut self, seconds: f64) -> Vec<Step> {
        self.played += seconds;
        let mut due = Vec::new();
        while let Some((_, step)) = self.steps.pop_if(|(at, _)| *at <= self.played) {
            due.push(step);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_come_when_they_are_due_and_in_order() {
        let text = "world A b\n1 down M\n1 up M\n\n0.5 say /time set 1\n3 end\n2 go 0 0 -20";
        let mut rehearsal = Rehearsal::parse(text, "x".as_ref()).unwrap();
        assert_eq!(rehearsal.world, "A b");
        assert_eq!(rehearsal.due(0.4), []);
        assert_eq!(rehearsal.due(0.2), [Step::Say("/time set 1".into())]);
        assert_eq!(
            rehearsal.due(1.5),
            [
                Step::Down(KeyCode::KeyM),
                Step::Up(KeyCode::KeyM),
                Step::Go(DVec3::new(0., 0., -20.)),
            ]
        );
        assert_eq!(rehearsal.due(9.), [Step::End]);
        for wrong in [
            "1 end",
            "world a",
            "world a\n1 fly\n2 end",
            "world a\n1 look 1\n2 end",
        ] {
            assert!(Rehearsal::parse(wrong, "x".as_ref()).is_err(), "{wrong}");
        }
    }
}

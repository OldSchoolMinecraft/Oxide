//! Playing a `--rehearse` script.

use super::*;
use crate::benchmark::rehearsal::Step;

impl App {
    /// Enters the script's world.
    pub(super) fn start_rehearsal(&mut self) -> Result<()> {
        let Some(rehearsal) = &self.rehearsal else {
            return Ok(());
        };
        let world = singleplayer::list(&singleplayer::worlds_root())?
            .into_iter()
            .find(|world| {
                world
                    .path
                    .file_name()
                    .is_some_and(|f| f == &*rehearsal.world)
            })
            .with_context(|| format!("There is no world {:?} in saves", rehearsal.world))?;
        self.play_world(world)
    }

    /// Does what the script has for now, before the mods' turn and the player's.
    pub(super) fn drive_rehearsal(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let seconds = now.duration_since(std::mem::replace(&mut self.rehearsed, now));
        if self.gui.screen == gui::Screen::Error {
            self.error = Some(anyhow::anyhow!("The rehearsal stopped: {}", self.gui.error));
            event_loop.exit();
            return;
        }
        if self.remote.is_none() {
            return;
        }
        let Some(rehearsal) = &mut self.rehearsal else {
            return;
        };
        let steps = rehearsal.due(seconds.as_secs_f64());
        let (turning, going) = (rehearsal.turning, rehearsal.going);
        if going != glam::DVec3::ZERO {
            let to = self.player.feet + going * seconds.as_secs_f64().min(0.1);
            self.player.teleport(to);
        }
        if turning != 0. {
            let pose = self.camera.network_pose();
            self.face(pose.yaw + turning * seconds.as_secs_f32(), pose.pitch);
        }
        for step in steps {
            self.rehearse(step, event_loop);
        }
    }

    fn face(&mut self, yaw: f32, pitch: f32) {
        let (sin, cos) = yaw.to_radians().sin_cos();
        let (down, along) = pitch.to_radians().sin_cos();
        let eye = self.player.eye().as_vec3();
        let way = glam::Vec3::new(-sin * along, -down, cos * along);
        self.camera.look_at(eye, eye + way);
    }

    fn rehearse(&mut self, step: Step, event_loop: &ActiveEventLoop) {
        match step {
            Step::Say(line) => {
                if !self.mods_command(&line) {
                    self.run_command(&line);
                }
            }
            Step::Down(key) => {
                if self.gui.screen != gui::Screen::Game {
                    self.menu_key(key, None, event_loop);
                    return;
                }
                self.mods_key(key);
                if !self.game_press(key, None, false, event_loop) {
                    self.keys.insert(key);
                }
            }
            Step::Up(key) => {
                self.keys.remove(&key);
            }
            Step::Look(yaw, pitch) => self.face(yaw, pitch),
            Step::Turn(speed) => {
                if let Some(rehearsal) = &mut self.rehearsal {
                    rehearsal.turning = speed;
                }
            }
            Step::Go(way) => {
                if let Some(rehearsal) = &mut self.rehearsal {
                    rehearsal.going = way;
                }
            }
            Step::Travel(to, at) => {
                if let Some(session) = &mut self.remote {
                    session.order_local(vec![crate::content::WorldOrder::Travel {
                        to,
                        x: Some(at.x),
                        y: Some(at.y),
                        z: Some(at.z),
                    }]);
                }
            }
            Step::Engines(count) => {
                if let Some(session) = &mut self.remote {
                    session.build_benchmark_engines(count, false);
                }
            }
            Step::Part(part) => {
                if let Some(log) = &mut self.frame_log {
                    log.part = part;
                }
            }
            Step::Shot(path) => {
                let view = self.camera.clone();
                if let Some(renderer) = &mut self.renderer
                    && let Err(error) = renderer.snapshot(&view, &path)
                {
                    eprintln!("The rehearsal's picture was not saved: {error:#}");
                }
            }
            Step::End => {
                self.leave_game(gui::Screen::Main);
                self.wait_for_save();
                event_loop.exit();
            }
        }
    }
}

//! SinglePlayerCommands in the game: singleplayer chat runs its commands, its key bindings
//! run theirs, and its settings reach the player's movement and the world. Multiplayer is
//! left alone, as SPC left it.

use super::*;

impl App {
    /// EntityPlayerSP.initPlayerHelper for a native singleplayer world: its settings and
    /// waypoints, and the startup line and command the first time in a run.
    pub(super) fn open_commands(&mut self) {
        let Some(dir) = self.remote.as_ref().and_then(|s| s.local_dir()) else {
            return;
        };
        if let Some(startup) = self.spc.open_world(&dir) {
            self.run_command(&startup);
        }
        self.show_command_lines();
    }

    /// Whether a chat line is for SinglePlayerCommands: all of them are in singleplayer, and
    /// with friends about only what is marked as a command.
    pub(super) fn chat_is_command(&self, line: &str) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|s| s.is_local() && (!s.is_shared() || line.starts_with(['/', '@'])))
    }

    /// EntityPlayerSP.sendChatMessage in singleplayer: PlayerHelper.processCommand.
    pub(super) fn run_command(&mut self, line: &str) {
        let Some(session) = self.remote.as_mut().filter(|s| s.is_local()) else {
            return;
        };
        for effect in session.command(&mut self.spc, line) {
            match effect {
                // GameSettings.difficulty, which World follows every tick.
                crate::commands::Effect::Difficulty(d) => self.gui.options.difficulty = d,
            }
        }
        self.show_command_lines();
    }

    /// GuiIngame.addChatMessage for SPC's lines.
    fn show_command_lines(&mut self) {
        let Some(session) = &mut self.remote else {
            self.spc.lines.clear();
            return;
        };
        for line in self.spc.lines.drain(..) {
            session.chat.push_back((line, Instant::now()));
            while session.chat.len() > 100 {
                session.chat.pop_front();
            }
        }
    }

    /// Before the player's tick: SPC's settings to the movement code and the world, the air
    /// kept full without water damage, and the time schedule.
    pub(super) fn update_commands(&mut self) {
        let local = self.spc.in_world() && self.remote.as_ref().is_some_and(|s| s.is_local());
        let s = &self.spc.settings;
        self.player.cheats = if local {
            player::Cheats {
                jump: s.gravity,
                speed: s.speed,
                fly: s.flying,
                standard_fly: s.standard_fly,
                step: s.step_height,
                fluids: s.water_movement,
                pitch: self.camera.network_pose().pitch,
            }
        } else {
            player::Cheats::default()
        };
        // What the mods make of digging, breath and fire, in the player's own world alone.
        let modded = self.mods.movement();
        let playing_local = self.remote.as_ref().is_some_and(|s| s.is_local());
        crate::registry::set_dig(if playing_local { modded.dig as f32 } else { 1. });
        if playing_local && !modded.drown {
            self.player.air = 300;
        }
        if !local {
            if playing_local && let Some(session) = &mut self.remote {
                session.set_cheats(local_world::Cheats {
                    water_damage: modded.drown,
                    fire_immune: modded.fireproof,
                    ..local_world::Cheats::default()
                });
            }
            return;
        }
        if !s.water_damage {
            self.player.air = 300;
        }
        let cheats = local_world::Cheats {
            damage: s.damage,
            fall_damage: s.fall_damage,
            water_damage: s.water_damage && modded.drown,
            fire_immune: s.fire_immune || modded.fireproof,
            keep_items: s.keep_items,
            infinite_items: s.infinite_items,
            instant_kill: s.instant_kill,
            drops: s.drops,
            mobs_frozen: s.mobs_frozen,
            mob_damage: s.mob_damage,
            water_movement: s.water_movement,
            time_speed: s.time_speed,
        };
        let Some(session) = &mut self.remote else {
            return;
        };
        session.set_cheats(cheats);
        if let Some(time) = session.local_time()
            && let Some(to) = self.spc.scheduled_time(time)
        {
            session.set_local_clock(to);
        }
    }

    /// PlayerHelper.beforeUpdate only reads keys in singleplayer with no screen open.
    pub(super) fn commands_listen(&self) -> bool {
        self.captured
            && self.gui.screen == gui::Screen::Game
            && self.remote.as_ref().is_some_and(|s| s.is_local())
    }
    /// PlayerHelper.handleKeyPress: a bound key pressed while `commands_listen` held runs its
    /// command after the game's own key. A screen that key opened stops it, since the player
    /// ticks after Minecraft.runTick's keys, but chat does not, as SPC opened chat itself.
    pub(super) fn command_key(&mut self, key: KeyCode) {
        if !matches!(self.gui.screen, gui::Screen::Game | gui::Screen::Chat) {
            return;
        }
        if let Some(command) = self.spc.binding(key_names::code(key)).map(str::to_owned) {
            self.run_command(&command);
        }
    }
}

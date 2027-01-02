//! Emotes over the Hydra channel: telling the server when this player starts and ends one, and
//! posing the other players with theirs.
//!
//! The server names a player by entity id. What each player plays is kept here rather than on
//! the entity, so an emote that arrives before its player is in view, or outlasts the entity
//! being sent again (a respawn, walking out of range and back), still shows. Every frame copies
//! it onto whichever of those entities exist.

use std::{collections::BTreeMap, sync::Arc};

use web_time::{Duration, Instant};

use super::Session;
use crate::{emote, entities::Kind};

/// The other players' emotes, by entity id.
#[derive(Default)]
pub struct RemoteEmotes {
    playing: BTreeMap<i32, emote::Playing>,
    /// This player's emotes the server passed on to nobody, by id, with what it said.
    denied: Vec<(String, String)>,
}

impl Session {
    /// Whether a Hydra server's channel is open, so emotes reach other players.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn hydra_open(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.connection
                .as_ref()
                .is_some_and(|connection| connection.hydra().is_open())
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    /// Tells the other players' clients this player started `clip`. False when no channel is
    /// open or the clip is too big to send.
    pub fn share_emote(&self, clip: &emote::Clip) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(connection) = &self.connection else {
                return false;
            };
            match crate::hydra::channel::emote_play(&clip.id, &clip.source) {
                Ok(frame) => connection.hydra().send(frame),
                Err(error) => {
                    eprintln!("Emote {} is not shared: {error:#}", clip.id);
                    false
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = clip;
            false
        }
    }

    /// Tells the other players' clients this player's emote ended.
    pub fn share_emote_stop(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.connection.as_ref().is_some_and(|connection| {
                connection.hydra().send(crate::hydra::channel::emote_stop())
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    /// The emotes of this player's the server refused since this was last asked: each one's id
    /// and what the server said of it.
    pub fn take_denied_emotes(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.remote_emotes.denied)
    }

    /// Each frame: takes what the channel brought (emotes, and the permissions and player status
    /// `hydra_status` keeps) and poses the other players.
    pub fn advance_remote_emotes(&mut self, now: Instant) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let events = self
                .connection
                .as_ref()
                .map(|connection| connection.hydra().take_events())
                .unwrap_or_default();
            for event in events {
                match event {
                    crate::hydra::Event::EmotePlayed {
                        entity,
                        elapsed,
                        id,
                        clip,
                    } => self.remote_emote_started(entity, elapsed, &id, &clip, now),
                    crate::hydra::Event::EmoteStopped { entity } => {
                        self.remote_emote_stopped(entity, now)
                    }
                    crate::hydra::Event::EmoteDenied { id, message } => {
                        self.remote_emotes.denied.push((id, message))
                    }
                    crate::hydra::Event::Permissions(nodes) => self.hydra_permissions(nodes),
                    crate::hydra::Event::PlayerStatus {
                        entity,
                        flags,
                        pet_name,
                    } => self.hydra_player_status(entity, flags, &pet_name),
                    crate::hydra::Event::PetState { entity, told } => {
                        self.hydra_pet_state(entity, told)
                    }
                    crate::hydra::Event::VoiceConfig(config) => self.hydra_voice = Some(config),
                    crate::hydra::Event::PlayerList(players) => self.hydra_player_list(players),
                    // The reader thread answers it as it comes.
                    crate::hydra::Event::Ping(_) => {}
                }
            }
        }
        self.pose_remote_players(now);
        self.apply_player_status();
        self.request_player_list(now);
    }

    /// Another player started an emote `elapsed` ago. A clip this client cannot read is skipped.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no channel
    pub(super) fn remote_emote_started(
        &mut self,
        entity: i32,
        elapsed: Duration,
        id: &str,
        clip: &str,
        now: Instant,
    ) {
        if Some(entity) == self.entities.own_id {
            return;
        }
        // The held emote the player has, played again: another puff, from where it replays.
        if let Some(held) = self.remote_emotes.playing.get_mut(&entity)
            && held.clip.id == id
            && held.replay(now)
        {
            return;
        }
        let clip = match emote::Clip::parse(id, clip) {
            Ok(clip) => Arc::new(clip),
            Err(error) => {
                eprintln!("Another player's emote {id:?} is skipped: {error:#}");
                return;
            }
        };
        let started = now.checked_sub(elapsed).unwrap_or(now);
        self.remote_emotes
            .playing
            .insert(entity, emote::Playing::new(clip, started));
    }

    /// Another player's emote ended: it fades out as the player's own did.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(super) fn remote_emote_stopped(&mut self, entity: i32, now: Instant) {
        if let Some(playing) = self.remote_emotes.playing.get_mut(&entity) {
            playing.stop(now);
        }
    }

    /// Copies each emote onto its player's entity, and drops the ones that are over.
    fn pose_remote_players(&mut self, now: Instant) {
        let playing = &mut self.remote_emotes.playing;
        playing.retain(|_, emote| !emote.finished(now));
        let own = self.entities.own_id;
        for (id, entity) in &mut self.entities.tracked {
            let emote = playing
                .get(id)
                .filter(|_| Some(*id) != own && matches!(entity.kind, Kind::Player(_)));
            match emote {
                Some(emote) => entity.emote = Some(emote.clone()),
                None if entity.emote.is_some() => entity.emote = None,
                None => {}
            }
        }
    }

    /// The emote another player is playing, by entity id.
    #[cfg(test)]
    pub(super) fn remote_emote(&self, entity: i32) -> Option<&emote::Playing> {
        self.remote_emotes.playing.get(&entity)
    }
}

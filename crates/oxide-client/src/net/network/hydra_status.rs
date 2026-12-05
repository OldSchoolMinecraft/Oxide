//! What a Hydra server's channel says besides emotes: this player's permissions, and how the
//! other players' clients are set up (who walks with the classic animation).
//!
//! The server names a player by entity id, and its word is kept here rather than on the entity
//! for the reason `remote_emotes` gives: it can arrive before the player is in view and has to
//! outlast the entity being sent again.

use std::collections::BTreeMap;

use super::Session;
use crate::entities::Kind;

#[derive(Default)]
pub struct HydraStatus {
    /// This player's `oxide` permission nodes, as the server last sent them.
    #[cfg(not(target_arch = "wasm32"))]
    permissions: crate::hydra::Permissions,
    /// The other players' status flags (`hydra::channel::FLAG_*`), by entity id.
    players: BTreeMap<i32, u32>,
}

/// `hydra::channel::FLAG_CLASSIC_WALK`, which the browser build has no channel module for.
const FLAG_CLASSIC_WALK: u32 = 1;

impl Session {
    /// Whether the server granted this player `permission`, e.g. `oxide.staff.flight`. False
    /// without a Hydra server, before its list arrives, and once its channel is gone: a
    /// permission the server can no longer take back is not held.
    pub fn permitted(&self, permission: &str) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.hydra_status.permissions.has(permission) && self.hydra_open()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = permission;
            false
        }
    }

    /// Keeps the server told how this client is set up, so the other players' clients can draw
    /// this player to match. Call it every frame; it sends only when the channel opens and when
    /// something changed.
    pub fn share_status(&self, classic_walk: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(connection) = &self.connection {
            connection
                .hydra()
                .set_status(crate::hydra::ClientStatus { classic_walk });
        }
        #[cfg(target_arch = "wasm32")]
        let _ = classic_walk;
    }

    /// The server sent this player's permission nodes; they replace the earlier ones.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn hydra_permissions(&mut self, nodes: Vec<String>) {
        self.hydra_status.permissions = crate::hydra::Permissions::new(nodes);
    }

    /// The server sent another player's status flags; none set forgets the player.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no channel
    pub(super) fn hydra_player_status(&mut self, entity: i32, flags: u32) {
        if Some(entity) == self.entities.own_id {
            return;
        }
        if flags == 0 {
            self.hydra_status.players.remove(&entity);
        } else {
            self.hydra_status.players.insert(entity, flags);
        }
    }

    /// Copies each player's status onto its entity, as `pose_remote_players` does emotes.
    pub(super) fn apply_player_status(&mut self) {
        let players = &self.hydra_status.players;
        let own = self.entities.own_id;
        for (id, entity) in &mut self.entities.tracked {
            let classic = Some(*id) != own
                && matches!(entity.kind, Kind::Player(_))
                && players
                    .get(id)
                    .is_some_and(|flags| flags & FLAG_CLASSIC_WALK != 0);
            if entity.classic_walk != classic {
                entity.classic_walk = classic;
            }
        }
    }
}

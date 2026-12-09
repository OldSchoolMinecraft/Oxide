//! What a Hydra server's channel says besides emotes: this player's permissions, and how the
//! other players' clients are set up (who walks with the classic animation, and who has which
//! pet with them).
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
    /// The other players' status, by entity id.
    players: BTreeMap<i32, PlayerStatus>,
}

/// What a Hydra server says of another player.
struct PlayerStatus {
    /// The status flags (`hydra::channel::FLAG_*`).
    flags: u32,
    /// Their pet's name as they typed it; empty for none.
    pet_name: String,
}

/// `hydra::channel`'s `FLAG_CLASSIC_WALK`, `FLAG_PET_YOUNG`, `PET_MASK` and `PET_SHIFT`, which
/// the browser build has no channel module for.
const FLAG_CLASSIC_WALK: u32 = 1;
const FLAG_PET_YOUNG: u32 = 2;
const PET_MASK: u32 = 0xFF00;
const PET_SHIFT: u32 = 8;

/// The pet a Hydra server says another player has with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerPet {
    /// The player's entity.
    pub owner: i32,
    pub pet: crate::pet::Pet,
    pub young: bool,
    /// Its name as its owner typed it, `&` color codes and all; empty for none. It is another
    /// player's text: `pet::name_text` makes of it what is safe to draw.
    pub name: String,
}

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
    ///
    /// `pet` is the pet the player chose and whether it is a young one, and `pet_name` its
    /// name as typed. The server passes each on only while the player holds the permission for
    /// it, and the name only if its chat filter lets it by.
    pub fn share_status(
        &self,
        classic_walk: bool,
        (pet, pet_young): (crate::pet::Pet, bool),
        pet_name: &str,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(connection) = &self.connection {
            let has_pet = pet != crate::pet::Pet::None;
            connection.hydra().set_status(crate::hydra::ClientStatus {
                classic_walk,
                pet: pet.number(),
                // Without a pet there is nothing young, and nothing to name.
                pet_young: pet_young && has_pet,
                pet_name: if has_pet { pet_name } else { "" },
            });
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (classic_walk, pet, pet_young, pet_name);
    }

    /// The pets the server says the other players have with them, by the player's entity.
    /// A pet this client does not know (a later client's) is left out.
    pub fn player_pets(&self) -> impl Iterator<Item = PlayerPet> + '_ {
        let own = self.entities.own_id;
        self.hydra_status
            .players
            .iter()
            .filter(move |(id, _)| Some(**id) != own)
            .filter_map(|(id, status)| {
                let flags = status.flags;
                let pet = crate::pet::Pet::from_number(((flags & PET_MASK) >> PET_SHIFT) as u8);
                (pet != crate::pet::Pet::None).then(|| PlayerPet {
                    owner: *id,
                    pet,
                    young: flags & FLAG_PET_YOUNG != 0,
                    name: status.pet_name.clone(),
                })
            })
    }

    /// The server sent this player's permission nodes; they replace the earlier ones.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn hydra_permissions(&mut self, nodes: Vec<String>) {
        self.hydra_status.permissions = crate::hydra::Permissions::new(nodes);
    }

    /// The server sent another player's status flags and their pet's name; no flag set
    /// forgets the player.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no channel
    pub(super) fn hydra_player_status(&mut self, entity: i32, flags: u32, pet_name: &str) {
        if Some(entity) == self.entities.own_id {
            return;
        }
        if flags == 0 {
            self.hydra_status.players.remove(&entity);
        } else {
            let pet_name = pet_name.to_owned();
            self.hydra_status
                .players
                .insert(entity, PlayerStatus { flags, pet_name });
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
                    .is_some_and(|status| status.flags & FLAG_CLASSIC_WALK != 0);
            if entity.classic_walk != classic {
                entity.classic_walk = classic;
            }
        }
    }
}

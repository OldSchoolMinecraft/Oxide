//! What a Hydra server's channel says besides emotes: this player's permissions, and how the
//! other players' clients are set up (who walks with the classic animation, and who has which
//! pet with them, and where). And what it is told of this player's pet in turn.
//!
//! The server names a player by entity id, and its word is kept here rather than on the entity
//! for the reason `remote_emotes` gives: it can arrive before the player is in view and has to
//! outlast the entity being sent again.

use std::collections::BTreeMap;

use super::Session;
use crate::{entities::Kind, hydra_flags::*, pet::sync};

#[derive(Default)]
pub struct HydraStatus {
    /// This player's `oxide` permission nodes, as the server last sent them.
    #[cfg(not(target_arch = "wasm32"))]
    permissions: crate::hydra::Permissions,
    /// The other players' status, by entity id.
    players: BTreeMap<i32, PlayerStatus>,
    /// What the server was told of where this player's pet is.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no channel
    pet_sender: sync::Sender,
    /// The server's player list as it last sent it; None before it has.
    listed: Option<Vec<ListedPlayer>>,
    /// The tab list was opened on this connection, so its players' heads are wanted. Set from
    /// a shared borrow, as the frame has the session borrowed while it builds the HUD.
    heads_wanted: std::sync::atomic::AtomicBool,
}

/// The players the tab list shows, chat completes and chat marks the lines of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerList {
    pub players: Vec<ListedPlayer>,
    /// Everyone online, as a Hydra server's list has them. Without one, only the players in
    /// view and this one, which is all a Beta server says.
    pub complete: bool,
}

/// What a Hydra server says of another player.
struct PlayerStatus {
    /// The status flags (`hydra_flags::FLAG_*`).
    flags: u32,
    /// Their pet's name as they typed it; empty for none.
    pet_name: String,
    /// Where their client says that pet is, once it has said.
    pet_told: Option<sync::Told>,
}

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
    /// Where their client says the pet is and what it is doing; None before it has said, and
    /// for a client that does not say.
    pub told: Option<sync::Told>,
}

impl Session {
    /// Whether the server granted this player `permission`, e.g. `oxide.staff.flight`. False
    /// without a Hydra server, before its list arrives, and once its channel is gone: a
    /// permission the server can no longer take back is not held. Flight may be granted by the
    /// Evolutions protocol's FLY as well.
    pub fn permitted(&self, permission: &str) -> bool {
        if permission == crate::flight::PERMISSION
            && self.evolutions.granted(crate::evolutions::FLY)
        {
            return true;
        }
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

    /// Whether the server speaks the Evolutions protocol and has not let this player fly. This
    /// client tells such a server that it keeps to that, so its mods must too.
    pub fn flight_refused(&self) -> bool {
        self.evolutions.active() && !self.permitted(crate::flight::PERMISSION)
    }

    /// Asks an Evolutions server for its player list when it is time to.
    pub(super) fn request_player_list(&mut self, now: web_time::Instant) {
        if let Some(connection) = &self.connection
            && let Some(request) = self.evolutions.request(now)
            && let Ok(packet) = crate::protocol::event(&request)
        {
            // A full queue loses it, and the next is asked for while the list is shown.
            let _ = connection.outgoing.try_send(packet);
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

    /// Keeps the server told where this player's pet is and what it is doing, so the other
    /// players' clients draw it where this one does (`pet::sync`). Call it every frame, after
    /// `share_status`: it sends only what changed, ten times a second at most.
    ///
    /// `pet` is the pet chosen and whether it is a young one, `pose` the pet in the world and
    /// when its last tick was (`pet::Companion::pose`; None while the player has none with
    /// them), and `feet` where the player stands.
    pub fn share_pet(
        &mut self,
        pet: (crate::pet::Pet, bool),
        pose: Option<(sync::Pose, web_time::Instant)>,
        feet: glam::DVec3,
        now: web_time::Instant,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(connection) = &self.connection else {
                return;
            };
            let sender = &mut self.hydra_status.pet_sender;
            if let Some(told) = sender.due(pet, pose, feet, now)
                && connection
                    .hydra()
                    .send(crate::hydra::channel::pet_state(told))
            {
                sender.sent(told, pet, now);
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (pet, pose, feet, now);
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
                    told: status.pet_told,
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
        let players = &mut self.hydra_status.players;
        if flags == 0 {
            players.remove(&entity);
        } else {
            // Where the pet is stays known while it is the same pet; another is nowhere
            // until its owner's client says.
            let pet_told = players
                .get(&entity)
                .filter(|status| (status.flags ^ flags) & PET_MASK == 0)
                .and_then(|status| status.pet_told);
            let pet_name = pet_name.to_owned();
            players.insert(
                entity,
                PlayerStatus {
                    flags,
                    pet_name,
                    pet_told,
                },
            );
        }
    }

    /// The server sent its player list; it replaces the one before.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no channel
    pub(super) fn hydra_player_list(&mut self, players: Vec<ListedPlayer>) {
        self.hydra_status.listed = Some(players);
    }

    /// This player's name, as they logged in with it; empty without a connection.
    pub(super) fn own_name(&self) -> &str {
        self.connection
            .as_ref()
            .map_or("", |connection| connection.username.as_str())
    }

    /// Who is online, for the tab list, completing names in chat and marking the Oxide players'
    /// lines: the Hydra server's list while its channel is open, in its order, or else the one an
    /// Evolutions server sent. Without either, the
    /// players in view in the order they came, after this player (`own_name`), with the Oxide
    /// mark an older Hydra server gave them by their entity. This player is on Oxide whatever the
    /// server says, and has the mark either way.
    pub fn player_list(&self, own_name: &str) -> PlayerList {
        let listed = (self.hydra_status.listed.clone())
            .filter(|_| self.hydra_open())
            .or_else(|| self.evolutions.list(own_name));
        if let Some(mut players) = listed {
            for player in &mut players {
                if !own_name.is_empty() && player.name.eq_ignore_ascii_case(own_name) {
                    player.flags |= FLAG_OXIDE;
                }
            }
            return PlayerList {
                players,
                complete: true,
            };
        }
        let mut players = vec![ListedPlayer {
            name: own_name.to_owned(),
            display_name: String::new(),
            flags: FLAG_OXIDE,
            ping: None,
        }];
        let own = self.entities.own_id;
        for (id, entity) in &self.entities.tracked {
            if let Kind::Player(name) = &entity.kind
                && Some(*id) != own
                && !players
                    .iter()
                    .any(|player| player.name.eq_ignore_ascii_case(name))
            {
                players.push(ListedPlayer {
                    name: name.clone(),
                    display_name: String::new(),
                    flags: if entity.oxide_client { FLAG_OXIDE } else { 0 },
                    ping: None,
                });
            }
        }
        PlayerList {
            players,
            complete: false,
        }
    }

    /// The tab list is being shown: from now on, the skins of the players in it are fetched for
    /// their heads, which a player who never opens it does not wait for.
    pub fn want_heads(&self) {
        self.evolutions.show_list();
        self.hydra_status
            .heads_wanted
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The names of the players whose heads the tab list draws, once it has been shown; none
    /// before.
    pub fn listed_heads(&self, own_name: &str) -> Vec<String> {
        if !self
            .hydra_status
            .heads_wanted
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Vec::new();
        }
        self.player_list(own_name)
            .players
            .into_iter()
            .map(|player| player.name)
            .collect()
    }

    /// The other players a Hydra server says have voice chat on, by entity id.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn hydra_voice_players(&self) -> impl Iterator<Item = i32> + '_ {
        self.hydra_status
            .players
            .iter()
            .filter(|(_, status)| status.flags & FLAG_VOICE != 0)
            .map(|(id, _)| *id)
    }

    /// The server passed on where another player's pet is. It tells of a player's pet before
    /// it tells where the pet is, so a place without a pet is a stale one, and is dropped.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no channel
    pub(super) fn hydra_pet_state(&mut self, entity: i32, told: sync::Told) {
        if let Some(status) = self.hydra_status.players.get_mut(&entity)
            && status.flags & PET_MASK != 0
        {
            status.pet_told = Some(told);
        }
    }

    /// Copies each player's status onto its entity, as `pose_remote_players` does emotes.
    ///
    /// A player is on the Oxide client when the server's status for them says so
    /// (`hydra::channel::FLAG_OXIDE`): the server sets that bit itself for a client that named
    /// itself Oxide, so a status without it, for a pet or the classic walk, is another
    /// client's. A server from before the bit marks nobody.
    pub(super) fn apply_player_status(&mut self) {
        let players = &self.hydra_status.players;
        let own = self.entities.own_id;
        for (id, entity) in &mut self.entities.tracked {
            let flags = if Some(*id) != own && matches!(entity.kind, Kind::Player(_)) {
                players.get(id).map_or(0, |status| status.flags)
            } else {
                0
            };
            let classic = flags & FLAG_CLASSIC_WALK != 0;
            if entity.classic_walk != classic {
                entity.classic_walk = classic;
            }
            let oxide = flags & FLAG_OXIDE != 0;
            if entity.oxide_client != oxide {
                entity.oxide_client = oxide;
            }
        }
    }
}

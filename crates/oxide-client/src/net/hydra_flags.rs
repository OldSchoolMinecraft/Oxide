//! The status flags of the Hydra channel's CLIENT_STATUS and PLAYER_STATUS: one list for the
//! channel, which native builds alone have, and for what the session reads of the other
//! players, which the browser build has too.

/// The player walks with the classic animation.
pub const FLAG_CLASSIC_WALK: u32 = 1;
/// The player's pet is a young one.
pub const FLAG_PET_YOUNG: u32 = 2;
/// The player's client is Oxide. In a PLAYER_STATUS it is the server's word, and the others
/// then mark the player's name. This client sets it in its own status too, where the server
/// ignores it.
pub const FLAG_OXIDE: u32 = 4;
/// Set by the server alone: that Oxide player has voice chat on.
pub const FLAG_VOICE: u32 = 8;
/// The bits that hold the player's pet (`pet::Pet::number`; 0 is none), and how far up they
/// are.
pub const PET_MASK: u32 = 0xFF00;
pub const PET_SHIFT: u32 = 8;

/// One player in a Hydra server's PLAYER_LIST: someone online whom this player can see, or
/// this player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedPlayer {
    pub name: String,
    /// The name chat shows for them where it is not `name` (a nickname, colour codes and all);
    /// empty otherwise. It is the server's, and so is anything another player gave it.
    pub display_name: String,
    /// Their status flags that say what they play with: [`FLAG_OXIDE`] and [`FLAG_VOICE`].
    pub flags: u32,
    /// How long their connection takes there and back, in milliseconds, as their Hydra channel
    /// measured it; None for a player whose client answers no PING, or without a channel.
    pub ping: Option<u16>,
}

impl ListedPlayer {
    /// The player is on the Oxide client.
    pub fn oxide(&self) -> bool {
        self.flags & FLAG_OXIDE != 0
    }
}

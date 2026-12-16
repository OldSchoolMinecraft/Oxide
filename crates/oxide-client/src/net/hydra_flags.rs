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

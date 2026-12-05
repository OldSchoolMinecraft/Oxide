//! Staff flight: R toggles it for a player the server permits. The server sends the player's
//! `oxide` permission nodes over the Hydra channel (`network::Session::permitted`), and still
//! owns movement acceptance.

/// The PermissionsEx node that lets a player fly.
pub const PERMISSION: &str = "oxide.staff.flight";

#[derive(Default)]
pub struct Flight {
    allowed: bool,
    pub active: bool,
}
impl Flight {
    /// What the server currently says. Losing the permission ends a flight in progress.
    pub fn permit(&mut self, allowed: bool) {
        self.allowed = allowed;
        if !allowed {
            self.active = false;
        }
    }
    pub fn toggle(&mut self) {
        self.active = self.allowed && !self.active;
    }
}
#[cfg(test)]
mod tests;

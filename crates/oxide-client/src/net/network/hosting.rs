//! This player's own world, open to friends: the server of `p2p::server` run with it, and
//! what the host's own game is shown of the guests.

use super::*;
use crate::p2p::{door::Door, server::Server};

impl Session {
    /// Lets in whoever comes through `door`. Only a world of the player's own can be opened.
    pub fn host(&mut self, door: Door) -> Result<()> {
        let world = self
            .local
            .as_ref()
            .context("Only a world of your own can be opened to friends")?;
        let server = Server::open(door, &world.username)?;
        self.hosting = Some(Box::new(server));
        self.paused = false;
        Ok(())
    }

    /// The server of this world, while it is open to friends.
    pub fn hosting(&self) -> Option<&Server> {
        self.hosting.as_deref()
    }

    /// Closes the world to friends: those in it are told `reason`, and kept in its save. The
    /// error is that some of them could not be; it is closed all the same.
    pub fn stop_hosting(&mut self, reason: &str) -> Result<()> {
        let Some(mut server) = self.hosting.take() else {
            return Ok(());
        };
        let guests = server.known_players();
        let closed = self.with_world(|_, world| server.close(world, reason));
        for id in guests {
            let gone = crate::entities::Update::Remove(id);
            let _ = self.entities.apply(gone, Instant::now());
        }
        self.show_host(server.take_host_packets());
        closed.unwrap_or(Ok(()))
    }

    /// Sends a guest out of the world, for good if `ban`.
    pub fn send_out(&mut self, id: i32, ban: bool) {
        if let Some(mut server) = self.hosting.take() {
            self.with_world(|_, world| server.remove(world, id, ban));
            self.hosting = Some(server);
        }
    }

    /// The world's tick is over: the guests' turn. In `run_local`, with the world at hand.
    pub(super) fn run_guests(&mut self, world: &mut LocalWorld, ticks: u32) {
        // With nobody here yet a tick may be shared out among frames; whoever comes waits
        // for the end of it.
        if world.mid_tick() {
            return;
        }
        if let Some(mut server) = self.hosting.take() {
            server.run(world, ticks);
            self.hosting = Some(server);
        }
    }

    /// Guests are here and a tick has been left half done, which it never should be.
    #[cfg(test)]
    pub(crate) fn guests_mid_tick(&self) -> bool {
        (self.local.as_ref()).is_some_and(|world| !world.alone() && world.mid_tick())
    }

    /// Tells the guests of what a command did, before the host's own game takes the word of it.
    pub(super) fn tell_guests(&mut self) {
        if let Some(mut server) = self.hosting.take() {
            self.with_world(|_, world| {
                if world.building().is_none() {
                    server.tell_events(world);
                }
            });
            self.hosting = Some(server);
        }
    }

    /// What the guests do and say, as another player's client is told of it.
    pub(super) fn show_guests(&mut self) {
        let packets = match &mut self.hosting {
            Some(server) => server.take_host_packets(),
            None => return,
        };
        self.show_host(packets);
    }

    fn show_host(&mut self, packets: Vec<Vec<u8>>) {
        for bytes in packets {
            let shown =
                protocol::read_packet(&mut bytes.as_slice()).and_then(|packet| self.apply(packet));
            if let Err(error) = shown {
                eprintln!("A guest cannot be shown: {error:#}");
            }
        }
    }
}

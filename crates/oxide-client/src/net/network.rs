use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    io::{BufReader, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
};
use web_time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use glam::{DVec3, IVec3};

use crate::{
    entities::Entities,
    evolutions,
    inventory::Inventory,
    local_world::LocalWorld,
    protocol::{self, Packet, Pose},
    terrain::{Terrain, dirty_block, dirty_chunk},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::socket::Socket;

#[cfg(target_arch = "wasm32")]
mod websocket;

pub struct Connection {
    events: Receiver<Packet>,
    outgoing: SyncSender<Vec<u8>>,
    version: protocol::Version,
    address: String,
    username: String,
    #[cfg(not(target_arch = "wasm32"))]
    stop: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    socket: Socket,
    /// The connection to a friend's game, in place of a server's address.
    #[cfg(not(target_arch = "wasm32"))]
    peer: Option<oxide_p2p::Peer>,
    /// The server ended the game with a word of its own (Packet255Kick).
    #[cfg(not(target_arch = "wasm32"))]
    dismissed: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    threads: Vec<thread::JoinHandle<()>>,
    /// The Hydra Protocol side channel, once the server offers one.
    #[cfg(not(target_arch = "wasm32"))]
    hydra: crate::hydra::HydraChannel,
    /// The browser's WebSocket to a bridge in place of the TCP socket and its threads.
    #[cfg(target_arch = "wasm32")]
    socket: websocket::Socket,
}

/// Backpressure on I/O workers must remain interruptible on disconnect. A
/// blocking SyncSender::send cannot observe socket shutdown while its queue is full.
#[cfg(not(target_arch = "wasm32"))]
fn send_until_stopped<T>(sender: &SyncSender<T>, mut value: T, stop: &AtomicBool) -> Result<()> {
    loop {
        ensure!(!stop.load(Ordering::Relaxed), "Connection stopped");
        match sender.try_send(value) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Disconnected(_)) => bail!("Connection queue closed"),
            Err(TrySendError::Full(item)) => value = item,
        }
        thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn check_username(username: &str) -> Result<()> {
    ensure!(
        !username.is_empty()
            && username.len() <= 16
            && username
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        "Use a Beta username of 1 to 16 ASCII letters, numbers, or underscores"
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
impl Connection {
    fn connect(address: &str, username: &str, version: protocol::Version) -> Result<Self> {
        check_username(username)?;
        let addresses = address
            .to_socket_addrs()
            .context("Use --server host:port")?;
        let mut connected = None;
        let mut last_error = None;
        for address in addresses {
            match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
                Ok(socket) => {
                    connected = Some(socket);
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        let socket = connected.with_context(|| match last_error {
            Some(error) => format!("Cannot connect to {address}: {error}"),
            None => format!("Cannot connect to {address}"),
        })?;
        socket.set_nodelay(true)?;
        socket.set_write_timeout(Some(Duration::from_secs(3)))?;
        Self::start(Socket::Tcp(socket), address, username, version, None, 64)
    }

    /// The game's connection to a friend's world, on the streams its door opened: `game` for
    /// Beta's protocol and `hydra` for the Hydra channel, which needs no offer here.
    fn to_friend(
        peer: oxide_p2p::Peer,
        game: oxide_p2p::Stream,
        hydra: oxide_p2p::Stream,
        username: &str,
    ) -> Result<Self> {
        check_username(username)?;
        // The peer notices a connection that is gone; a slow one may take its time.
        game.set_write_timeout(Some(Duration::from_secs(30)))?;
        let connection = Self::start(
            Socket::Friend(game),
            crate::p2p::LABEL,
            username,
            protocol::Version::Beta173,
            Some(peer.clone()),
            // The peer's own patience runs out long before this many wait, so a link that
            // stalls for a moment never costs the player an action.
            2048,
        )?;
        connection.hydra.open_on(hydra, peer)?;
        Ok(connection)
    }

    fn start(
        socket: Socket,
        address: &str,
        username: &str,
        version: protocol::Version,
        peer: Option<oxide_p2p::Peer>,
        queue: usize,
    ) -> Result<Self> {
        socket.set_read_timeout(Some(Duration::from_secs(30)))?;
        let friend = peer.is_some();
        let stop = Arc::new(AtomicBool::new(false));
        let dismissed = Arc::new(AtomicBool::new(false));
        let (outgoing, commands) = mpsc::sync_channel::<Vec<u8>>(queue);
        let (events_sender, events) = mpsc::sync_channel(128);
        let mut writer = socket.try_clone()?;
        let writer_stop = stop.clone();
        let writer_events = events_sender.clone();
        let reader_socket = socket.try_clone()?;
        let mut connection = Self {
            events,
            outgoing,
            version,
            address: address.to_owned(),
            username: username.to_owned(),
            stop: stop.clone(),
            socket,
            peer,
            dismissed: dismissed.clone(),
            threads: Vec::new(),
            hydra: crate::hydra::HydraChannel::default(),
        };
        connection
            .threads
            .push(
                thread::Builder::new()
                    .name("beta-writer".into())
                    .spawn(move || {
                        while !writer_stop.load(Ordering::Relaxed) {
                            match commands.recv_timeout(Duration::from_millis(100)) {
                                // Nothing to write: the connection is closing.
                                Ok(bytes) if bytes.is_empty() => break,
                                Ok(bytes) => {
                                    let Err(error) = writer.write_all(&bytes) else {
                                        continue;
                                    };
                                    // A friend's last word may still be on its way in, and
                                    // the reader has it or the reason there is none.
                                    if !friend {
                                        let _ = writer_events.try_send(Packet::Disconnect(
                                            format!("Network write failed: {error}"),
                                        ));
                                        writer_stop.store(true, Ordering::Relaxed);
                                        writer.close();
                                        break;
                                    }
                                }
                                Err(mpsc::RecvTimeoutError::Timeout) => {}
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        }
                    })?,
            );
        connection.outgoing.send(match version {
            protocol::Version::Beta173 => protocol::handshake(username)?,
            protocol::Version::Alpha126 | protocol::Version::Beta11 => {
                protocol::alpha::handshake(username)?
            }
        })?;
        let reader_stop = stop.clone();
        let reader_commands = connection.outgoing.clone();
        let reader_hydra = connection.hydra.clone();
        let username = username.to_owned();
        connection.threads.push(thread::Builder::new().name("beta-reader".into()).spawn(move || {
            let mut socket=BufReader::new(reader_socket);
            let result=(||->Result<()> {
                let mut head=Vec::new();
                if version==protocol::Version::Beta173 && !friend {
                    // An Alpha server misreads Beta's handshake: it drops the connection, or
                    // answers with Alpha's strings.
                    let mut bytes=[0; 4];
                    match std::io::Read::read_exact(&mut socket, &mut bytes) {
                        Ok(()) if !protocol::alpha::replied(bytes) => head=bytes.to_vec(),
                        Err(error) if !matches!(error.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted) => {
                            return Err(error).context("Connection failed while waiting for the server handshake");
                        }
                        _ => {
                            reader_stop.store(true,Ordering::Relaxed);
                            socket.get_ref().close();
                            let _=events_sender.try_send(Packet::Retry(protocol::Version::Alpha126));
                            return Ok(());
                        }
                    }
                }
                let mut read=std::io::Read::chain(std::io::Cursor::new(head), &mut socket);
                let mut login_sent=false;
                let mut logged_in=false;
                while !reader_stop.load(Ordering::Relaxed) {
                    let phase = if logged_in {"receiving world data"} else if login_sent {"logging in"} else {"waiting for the server handshake"};
                    match protocol::read_versioned(&mut read, version).with_context(|| format!("Connection failed while {phase}"))? {
                        Packet::KeepAlive=>send_until_stopped(&reader_commands, vec![0], &reader_stop)?,
                        Packet::Handshake(server)=>{
                            ensure!(!login_sent,"Duplicate server handshake");
                            ensure!(server=="-","Online-mode authentication is not implemented; use an offline-mode server");
                            let login=match version {
                                protocol::Version::Beta173=>protocol::login(&username)?,
                                protocol::Version::Alpha126=>protocol::alpha::login(&username)?,
                                protocol::Version::Beta11=>protocol::beta11::login(&username)?,
                            };
                            send_until_stopped(&reader_commands, login, &reader_stop)?;
                            login_sent=true;
                        },
                        packet@Packet::Login {..}=>{
                            ensure!(login_sent && !logged_in,"Unexpected server login");
                            logged_in=true;
                            send_until_stopped(&events_sender, packet, &reader_stop)?;
                        },
                        Packet::Position(pose)=>{
                            ensure!(logged_in,"Position arrived before login");
                            send_until_stopped(&events_sender, Packet::Position(pose), &reader_stop)?;
                        },
                        Packet::Ignored=>{},
                        // A friend's world has its own channel, and no other address to send anybody
                        // to: neither a channel's nor a voice relay's.
                        Packet::ServerPing(_)|Packet::Evolutions(_) if friend=>{},
                        // Answered here, so that the time the server measures is the network's.
                        Packet::ServerPing(time)=>send_until_stopped(&reader_commands, protocol::server_ping(time), &reader_stop)?,
                        // May come before the server's own Packet1Login. Nothing is said to a
                        // server that has not seen our login.
                        Packet::Evolutions(event)=>if login_sent {
                            if let evolutions::Event::Handshake {..}=event {
                                send_until_stopped(&reader_commands, protocol::event(&evolutions::response())?, &reader_stop)?;
                            }
                            if let evolutions::Event::ChannelOffer(offer)=event {
                                // A bad offer never costs the game connection.
                                if let Err(error)=reader_hydra.establish(&offer) {
                                    eprintln!("Ignoring Hydra channel offer: {error:#}");
                                }
                            } else {
                                send_until_stopped(&events_sender, Packet::Evolutions(event), &reader_stop)?;
                            }
                        },
                        // NetLoginHandler: a newer server turns Alpha away; Beta 1.1_02 is next.
                        Packet::Disconnect(reason) if version==protocol::Version::Alpha126 && !logged_in && reason==protocol::alpha::OUTDATED => {
                            reader_stop.store(true,Ordering::Relaxed);
                            let _=events_sender.try_send(Packet::Retry(protocol::Version::Beta11));
                            return Ok(());
                        },
                        // GuiConnectFailed shows the server's reason as it came.
                        Packet::Disconnect(reason)=>{
                            dismissed.store(true,Ordering::Relaxed);
                            bail!("{reason}")
                        },
                        packet=>{
                            ensure!(logged_in,"World data arrived before login");
                            send_until_stopped(&events_sender, packet, &reader_stop)?;
                        },
                    }
                }
                Ok(())
            })();
            if !reader_stop.load(Ordering::Relaxed) && let Err(error)=result {
                let _=send_until_stopped(&events_sender, Packet::Disconnect(format!("{error:#}")), &reader_stop);
            }
            reader_stop.store(true,Ordering::Relaxed);
            socket.get_ref().close();
        })?);
        Ok(connection)
    }
}

impl Connection {
    fn quit(&self) -> Vec<u8> {
        match self.version {
            protocol::Version::Beta173 => protocol::quit(),
            protocol::Version::Alpha126 | protocol::Version::Beta11 => protocol::alpha::quit(),
        }
    }

    fn send_position(&self, pose: Pose, on_ground: bool) -> Result<()> {
        match self
            .outgoing
            .try_send(protocol::position_with_ground(pose, on_ground)?)
        {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Disconnected(_)) => bail!("Network writer stopped"),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Session {
    /// The server's Hydra channel, while there is a connection to have one.
    pub fn hydra_channel(&self) -> Option<&crate::hydra::HydraChannel> {
        self.connection
            .as_ref()
            .map(Connection::hydra)
            .or_else(|| self.hosting.as_ref().map(|hosting| hosting.hydra()))
    }

    /// The connection to the friend whose world this is.
    pub fn friend(&self) -> Option<&oxide_p2p::Peer> {
        self.connection.as_ref()?.peer.as_ref()
    }

    /// A friend's world was lost on the way, with nobody having ended the game: it is worth
    /// going back.
    pub fn lost_friend(&self) -> bool {
        self.friend_lost
    }

    /// The connection ended, by what it says itself because of `reason`. A friend's game may
    /// have said why.
    pub(super) fn ended(&mut self, reason: String) {
        let connection = self.connection.take();
        let friend = connection
            .as_ref()
            .and_then(|connection| Some((connection, connection.peer.as_ref()?)));
        self.disconnected = Some(match friend {
            Some((connection, peer)) if !connection.dismissed.load(Ordering::Relaxed) => {
                let closed = peer.closed();
                self.friend_lost = crate::p2p::lost(closed.as_deref());
                closed.unwrap_or_else(|| "The connection was lost".into())
            }
            _ => reason,
        });
    }

    /// Joins a friend's world on the streams its door opened, as `join_cancellable` does a
    /// server.
    pub fn join_friend(
        peer: oxide_p2p::Peer,
        game: oxide_p2p::Stream,
        hydra: oxide_p2p::Stream,
        username: &str,
        cancel: &AtomicBool,
        stage: &AtomicU8,
    ) -> Result<Self> {
        let connection = Connection::to_friend(peer, game, hydra, username)?;
        let mut session = Self::from_connection(connection);
        session.speak(protocol::Version::Beta173);
        stage.store(1, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "Connection cancelled");
            if session.joined(stage, deadline)? {
                return Ok(session);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// What the server's voice chat is for this player: `None` until its channel says, and
    /// for good on a server without voice chat. A channel that closed takes it with it.
    pub fn hydra_voice(&self) -> Option<crate::hydra::VoiceConfig> {
        self.hydra_voice.filter(|_| self.hydra_open())
    }

    /// The voice relay an Evolutions server offers, where this player may use it, and whether
    /// they may talk there.
    pub fn voice_relay(&self) -> Option<(&evolutions::voip::Offer, bool)> {
        self.evolutions.voice()
    }

    /// The name of a speaker on that relay, where it is known, and whether they are in this
    /// player's voice party.
    pub fn voice_speaker(&self, speaker: &evolutions::Uuid) -> (Option<String>, bool) {
        let (name, party) = self.evolutions.speaker(speaker);
        (name.map(str::to_owned), party)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Connection {
    /// The Hydra Protocol side channel; it does nothing until the server offers one.
    pub fn hydra(&self) -> &crate::hydra::HydraChannel {
        &self.hydra
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Connection {
    fn drop(&mut self) {
        // WorldClient.sendQuittingDisconnectingPacket: leaving says so, and the writer gets
        // to send it before the socket closes.
        if !self.stop.load(Ordering::Relaxed)
            && !self.threads.is_empty()
            && self.outgoing.try_send(self.quit()).is_ok()
            && self.outgoing.try_send(Vec::new()).is_ok()
        {
            let _ = self.threads.remove(0).join();
            // The Java client holds the socket open for the server to act on it and close
            // first (the reader then stops); a few server ticks are enough.
            let deadline = Instant::now() + Duration::from_millis(250);
            while !self.stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
        }
        self.stop.store(true, Ordering::Relaxed);
        self.hydra.close();
        self.socket.close();
        let _ = self.outgoing.try_send(Vec::new());
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

pub type BlockChange = (glam::IVec3, (u8, u8), (u8, u8));

/// BlockNote.playBlock's "note" particle over the block.
fn note_particle(
    particles: &mut Vec<(crate::ambient_particles::Spawned, DVec3, DVec3)>,
    p: IVec3,
    pitch: u8,
) {
    if particles.len() < 4000 {
        let at = p.as_dvec3() + DVec3::new(0.5, 1.2, 0.5);
        particles.push((
            crate::ambient_particles::Spawned::Note,
            at,
            DVec3::new(f64::from(pitch) / 24., 0., 0.),
        ));
    }
}

/// Vanilla sends one movement packet per 50 ms tick, and Beta servers tick the
/// player per packet. Advance by whole ticks so frame timing cannot lower the
/// rate; after a stall, resume from now instead of bursting.
fn next_movement_tick(last: Instant, now: Instant) -> Option<Instant> {
    const TICK: Duration = Duration::from_millis(50);
    let elapsed = now.saturating_duration_since(last);
    (elapsed >= TICK).then(|| if elapsed < TICK * 2 { last + TICK } else { now })
}

/// MobDisguise MDCommand: the owner receives chat confirmation, not a spawn, of the mob
/// (`/md pig`) or the other player (`/md p Notch`) the others now see in their place.
/// `Some(None)` is the word that the disguise is off. `message` is the whole message: a
/// Bukkit server wraps the longer ones over two chat lines (`Session::whole_chat`).
fn self_disguise_message(message: &str) -> Option<Option<crate::entities::Kind>> {
    use crate::entities::Kind;
    let plain = crate::chat_links::plain(message);
    let message = plain.strip_prefix("[MobDisguise] ")?;
    if matches!(
        message,
        "You have been changed back to human form!"
            | "You are currently NOT disguised!"
            | "You are not disguised, so you can't undisguise!"
            | "You have undisguised as a different player and returned back to normal!"
    ) {
        return Some(None);
    }
    if let Some(name) = message
        .strip_prefix("You have disguised as player ")
        .or_else(|| message.strip_prefix("You are currently disguised as player "))
    {
        // A name the game could not hold is not one to draw or to ask a skin for.
        return (!name.is_empty()
            && name.len() <= 16
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        .then(|| Some(Kind::Player(name.to_owned())));
    }
    let mob = message
        .strip_prefix("You have been disguised as a ")
        .and_then(|mob| mob.strip_suffix('!'))
        .or_else(|| message.strip_prefix("You are currently disguised as a "))?;
    Some(Some(Kind::Mob(match mob {
        "steve" => 49,
        "creeper" => 50,
        "skeleton" => 51,
        "spider" => 52,
        "giant" => 53,
        "zombie" => 54,
        "slime" => 55,
        "ghast" => 56,
        "pigman" => 57,
        "pig" => 90,
        "sheep" => 91,
        "cow" => 92,
        "chicken" => 93,
        "squid" => 94,
        "wolf" => 95,
        _ => return None,
    })))
}

/// A chat message as far as it has come. A Bukkit server sends a long one as several chat
/// lines (`chat_links::wrapped_on`), and what reads such a message needs it whole.
struct WrappedChat {
    /// The lines so far end to end, without colour codes.
    whole: String,
    /// The last of them without colour codes, how many characters it had with them, and
    /// when it came.
    last: String,
    chars: usize,
    at: Instant,
}

struct PredictedBlockChange {
    state: (u8, u8),
    pending: VecDeque<((u8, u8), u64)>,
    sign: Option<[String; 4]>,
    expires: Instant,
}

pub struct Session {
    /// Render-only self disguise confirmed by MobDisguise's server messages: a mob, or
    /// another player by name.
    pub own_disguise: Option<crate::entities::Kind>,
    /// The chat message last received, for when the server sends more of it.
    wrapped_chat: Option<WrappedChat>,
    block_predictions: BTreeMap<(i32, i32, i32), PredictedBlockChange>,
    /// Other players' swings and the blocks they placed, matched for a placement's sound.
    remote_placements: remote_placement::RemotePlacements,
    prediction_sequence: u64,
    pub statistics: Vec<(i32, u64)>,
    pub collected_leather: bool,
    /// Native singleplayer: a pig the player rode fell more than five blocks.
    pub flew_pig: bool,
    pub killed: Vec<(i32, crate::entities::Kind)>,
    pub vehicle: Option<i32>,
    /// Native singleplayer: the player's fishing hook (EntityPlayer.fishEntity).
    pub hook: Option<i32>,
    pub pending_sign: Option<(IVec3, Instant)>,
    pub riding_motion: DVec3,
    pub dismount_position: Option<DVec3>,
    pub spawn_point: IVec3,
    pub explosions: Vec<(DVec3, f32, Vec<IVec3>)>,
    /// Particles native singleplayer's world spawned: which, where, and its speed.
    pub particles: Vec<(crate::ambient_particles::Spawned, DVec3, DVec3)>,
    /// Wolves given a bone: where, and whether it took (hearts) or not (smoke).
    pub tames: Vec<(DVec3, bool)>,
    pub world_time: i64,
    pub raining: bool,
    /// World.getRainStrength and its thunder (func_27166_f), as the sky is drawn.
    storm: [f32; 2],
    pub lightning: Vec<crate::lightning::Strike>,
    time_received: Instant,
    pub chat: std::collections::VecDeque<(String, Instant)>,
    /// The server's chat lines the mods have still to be told of, passwords blanked.
    pub mod_chat: Vec<String>,
    /// A closed window's clicks the outgoing queue had no room for, then its Packet101: sent
    /// before any newer click, so the server reads them in the order they were made.
    closing: VecDeque<Vec<u8>>,
    pub closed_window: bool,
    connection: Option<Connection>,
    version: protocol::Version,
    /// What only an Alpha 1.2.6 server leaves to the client.
    alpha: Option<Box<alpha::Alpha>>,
    /// Native singleplayer: the world itself, ticked on the game thread instead of a connection.
    local: Option<Box<LocalWorld>>,
    /// The game is paused, so the local world stands still.
    pub paused: bool,
    /// Minecraft.timer: when the local world's next tick is due.
    next_tick: Instant,
    /// What the local world's entities were last shown from: their revision, the tick they
    /// were drawn from and how many the store held. While all three stand, the store still
    /// shows them as they are, and a frame needn't copy every entity over again.
    shown: Option<(u64, Instant, usize)>,
    /// What the local world's last update cost, for F3 and the frame log.
    pub local_timing: crate::frame_metrics::LocalTiming,
    strikes: i32,
    pub terrain: Terrain,
    pub entities: Entities,
    pub inventory: Inventory,
    pub changes: Vec<BlockChange>,
    pub effects: Vec<(i32, glam::IVec3, i32)>,
    pub sounds: Vec<crate::sound_rules::Sound>,
    sound_random: crate::biome::JavaRandom,
    pub sleeping: Option<glam::IVec3>,
    /// EntityPlayer.sleepTimer, for the fade to sleep, and when it last ticked.
    pub sleep_timer: i32,
    sleep_tick: Instant,
    pub health: i16,
    pub damage_feedback: crate::damage_feedback::DamageFeedback,
    pub dimension: i8,
    pub velocity: Option<glam::DVec3>,
    /// A mod threw the player or let them down gently: the fall so far is forgotten.
    pub fall_forgotten: bool,
    /// Motion added to the player by native singleplayer's explosions.
    pub push: glam::DVec3,
    /// How far moving blocks pushed the player (TileEntityPiston), for its movement.
    pub shove: glam::DVec3,
    pub respawned: bool,
    respawn_requested: bool,
    sneaking: bool,
    pub seed: Option<i64>,
    pub correction: Option<Pose>,
    /// Last yaw/pitch sent or received, for server packets that omit rotation.
    look: (f32, f32),
    pub dirty: crate::terrain::Dirty,
    pub disconnected: Option<String>,
    /// It was the connection to a friend's world, lost on the way (`lost_friend`).
    #[cfg(not(target_arch = "wasm32"))]
    friend_lost: bool,
    pub spawn: Option<Pose>,
    last_region: Instant,
    last_position: Instant,
    /// The other players' emotes, from a Hydra server's channel.
    remote_emotes: remote_emotes::RemoteEmotes,
    /// This player's permissions and the other players' status, from the same channel.
    hydra_status: hydra_status::HydraStatus,
    /// What a server that speaks the Evolutions protocol said.
    evolutions: evolutions::State,
    /// What the server's voice chat is for this player, once its channel said (VOICE_CONFIG).
    #[cfg(not(target_arch = "wasm32"))]
    hydra_voice: Option<crate::hydra::VoiceConfig>,
    /// This player's own world is open to friends.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) hosting: Option<Box<crate::p2p::server::Server>>,
}

impl Session {
    /// PlayerControllerMP removes a completed block immediately. WorldClient
    /// keeps its old state for 80 ticks until authoritative terrain cancels it.
    pub fn predict_break(&mut self, hit: crate::targeting::BlockHit, now: Instant) -> bool {
        if self.terrain.block_state(hit.pos) != hit.state || hit.state.0 == 0 {
            return false;
        }
        self.predict_blocks(&[(hit.pos, 0, 0)], now)
    }

    /// EntityPlayer.onUpdate's sleepTimer in multiplayer: up to 100 in bed, then on to 110
    /// and back to 0 after waking. Native singleplayer's world keeps its own.
    pub fn advance_sleep(&mut self, now: Instant) {
        let tick = Duration::from_millis(50);
        if self.is_local() || now.saturating_duration_since(self.sleep_tick) > tick * 10 {
            self.sleep_tick = now;
        }
        while now.saturating_duration_since(self.sleep_tick) >= tick {
            self.sleep_tick += tick;
            if self.sleeping.is_some() {
                self.sleep_timer = (self.sleep_timer + 1).min(100);
            } else if self.sleep_timer > 0 {
                self.sleep_timer += 1;
                if self.sleep_timer >= 110 {
                    self.sleep_timer = 0;
                }
            }
        }
    }

    pub fn advance_lightning(&mut self, now: Instant, difficulty: u8) {
        let mut requests = Vec::new();
        for strike in &mut self.lightning {
            requests.extend(strike.fire_requests(&self.terrain, difficulty, now));
        }
        self.lightning.retain(|strike| !strike.finished());
        for pos in requests {
            if crate::lightning::can_ignite(&self.terrain, pos) {
                self.predict_blocks(&[(pos, 51, 0)], now);
            }
        }
    }
    pub fn predict_placement(&mut self, plan: &crate::placement::Placement, now: Instant) -> bool {
        // BlockStep.onBlockAdded runs on the client too: a slab on a slab of the same kind
        // is cleared and the one below becomes a double slab.
        if let [(pos, crate::block::SLAB, meta)] = plan.blocks[..]
            && self.terrain.block_state(pos - IVec3::Y) == (crate::block::SLAB, meta)
        {
            let joined = (pos - IVec3::Y, crate::block::DOUBLE_SLAB, meta);
            return self.predict_blocks(&[(pos, 0, 0), joined], now);
        }
        self.predict_blocks(&plan.blocks, now)
    }

    fn predict_blocks(&mut self, blocks: &[(IVec3, u8, u8)], now: Instant) -> bool {
        if self.local.is_some()
            || blocks.is_empty()
            || self.block_predictions.len() + blocks.len() > 256
            || blocks.iter().any(|(pos, _, _)| {
                !(0..128).contains(&pos.y)
                    || !self
                        .terrain
                        .chunks
                        .contains_key(&(pos.x.div_euclid(16), pos.z.div_euclid(16)))
                    || self
                        .block_predictions
                        .get(&(pos.x, pos.y, pos.z))
                        .is_some_and(|p| p.pending.len() >= 16)
            })
        {
            return false;
        }
        self.prediction_sequence += 1;
        let operation = self.prediction_sequence;
        let mut changed = Vec::new();
        for &(pos, id, meta) in blocks {
            let state = self.terrain.block_state(pos);
            if state == (id, meta) {
                continue;
            }
            let key = (pos.x, pos.y, pos.z);
            let sign = self.terrain.sign(key).cloned();
            self.block_predictions
                .entry(key)
                .or_insert_with(|| PredictedBlockChange {
                    state,
                    sign,
                    pending: VecDeque::new(),
                    expires: now + Duration::from_secs(4),
                })
                .pending
                .push_back(((id, meta), operation));
            self.terrain.set_remote_block(pos, id, meta);
            dirty_block(&mut self.dirty, pos);
            changed.push(pos);
        }
        self.terrain.relight_changed(&changed, &mut self.dirty);
        !changed.is_empty()
    }

    fn expire_block_predictions(&mut self, now: Instant) {
        let expired: Vec<_> = self
            .block_predictions
            .iter()
            .filter(|(_, p)| now >= p.expires)
            .map(|(&key, _)| key)
            .collect();
        for key in expired {
            let prediction = self.block_predictions.remove(&key).unwrap();
            let pos = IVec3::new(key.0, key.1, key.2);
            if prediction.pending.back().map(|p| p.0) == Some(self.terrain.block_state(pos))
                && self
                    .terrain
                    .set_remote_block(pos, prediction.state.0, prediction.state.1)
            {
                if let Some(lines) = prediction.sign {
                    self.terrain.update_sign(pos, lines);
                }
                dirty_block(&mut self.dirty, pos);
                self.terrain.relight_changed(&[pos], &mut self.dirty);
            }
        }
    }

    fn cancel_prediction_operations(&mut self, operations: &BTreeSet<u64>) {
        let mut changed = Vec::new();
        self.block_predictions.retain(|&(x, y, z), prediction| {
            let old = prediction.pending.back().unwrap().0;
            prediction.pending.retain(|p| !operations.contains(&p.1));
            let state = prediction.pending.back().map_or(prediction.state, |p| p.0);
            let pos = IVec3::new(x, y, z);
            if self.terrain.block_state(pos) == old
                && self.terrain.set_remote_block(pos, state.0, state.1)
            {
                if state == prediction.state
                    && let Some(lines) = &prediction.sign
                {
                    self.terrain.update_sign(pos, lines.clone());
                }
                dirty_block(&mut self.dirty, pos);
                changed.push(pos);
            }
            !prediction.pending.is_empty()
        });
        self.terrain.relight_changed(&changed, &mut self.dirty);
    }
    fn dismount(&mut self) {
        self.dismount_position = self
            .vehicle
            .and_then(|id| self.entities.tracked.get(&id))
            .map(|entity| {
                entity.current_position()
                    + DVec3::Y
                        * if matches!(entity.kind, crate::entities::Kind::Object { kind: 1 }) {
                            0.3
                        } else {
                            crate::targeting::entity_bounds(
                                &entity.kind,
                                entity.byte(16),
                                entity.current_position(),
                            )
                            .map_or(0.35, |bounds| bounds.max.y - entity.current_position().y)
                        }
            });
        self.vehicle = None;
        self.riding_motion = DVec3::ZERO;
    }
    pub fn send_inventory_clicks(&mut self) -> Result<()> {
        if self.local.is_some() {
            // Singleplayer containers act on the click itself; nothing waits for a reply.
            while let Some(packet) = self.inventory.next_click() {
                self.inventory.transaction(
                    packet[1],
                    i16::from_be_bytes([packet[5], packet[6]]),
                    true,
                );
            }
            // Container.slotClick outside the window: EntityPlayer.dropPlayerItem.
            let thrown = std::mem::take(&mut self.inventory.thrown);
            // Asked every frame, mostly with nothing to do: that is no reason to hurry a tick
            // under way.
            if thrown.is_empty() && self.inventory.window.is_none() {
                return Ok(());
            }
            self.with_world(|session, world| {
                world.store_window(&session.inventory);
                thrown.into_iter().for_each(|stack| world.throw(stack));
            });
            return Ok(());
        }
        if self.alpha.is_some() {
            return self.alpha_clicks();
        }
        self.inventory.thrown.clear();
        self.send_closing()?;
        if !self.closing.is_empty() {
            return Ok(());
        }
        while let Some(packet) = self.inventory.next_click() {
            let Some(connection) = &self.connection else {
                bail!("Network connection closed");
            };
            match connection.outgoing.try_send(packet) {
                Ok(()) => {}
                Err(TrySendError::Full(packet)) => {
                    self.inventory.retry_click(packet);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => bail!("Network writer stopped"),
            }
        }
        Ok(())
    }
    fn queue_sound(&mut self, sound: crate::sound_rules::Sound) {
        if self.sounds.len() < 512 {
            self.sounds.push(sound);
        }
    }
    pub fn local_connection(&self) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(connection) = &self.connection {
            connection.socket.set_read_timeout(None)?;
        }
        Ok(())
    }
    pub fn visual_time(&self) -> i64 {
        self.world_time
            .wrapping_add((self.time_received.elapsed().as_secs_f64() * 20.) as i64)
    }
    /// `visual_time` with the part of a tick, for what moves smoothly with the world's time.
    pub fn visual_time_exact(&self) -> f64 {
        self.world_time as f64 + self.time_received.elapsed().as_secs_f64() * 20.
    }
    pub fn visual_rain_strength(&self) -> f32 {
        self.storm[0]
    }
    pub fn visual_thunder_strength(&self) -> f32 {
        self.storm[1]
    }
    pub fn join(address: &str, username: &str) -> Result<Self> {
        Self::join_cancellable(
            address,
            username,
            None,
            &AtomicBool::new(false),
            &AtomicU8::new(0),
        )
    }
    fn from_connection(connection: Connection) -> Self {
        Self::blank(Some(connection))
    }
    fn blank(connection: Option<Connection>) -> Self {
        Self {
            own_disguise: None,
            wrapped_chat: None,
            block_predictions: BTreeMap::new(),
            remote_placements: Default::default(),
            prediction_sequence: 0,
            statistics: Vec::new(),
            collected_leather: false,
            flew_pig: false,
            killed: Vec::new(),
            vehicle: None,
            hook: None,
            pending_sign: None,
            riding_motion: DVec3::ZERO,
            dismount_position: None,
            spawn_point: IVec3::ZERO,
            explosions: Vec::new(),
            particles: Vec::new(),
            tames: Vec::new(),
            world_time: 0,
            raining: false,
            storm: [0.; 2],
            lightning: Vec::new(),
            time_received: Instant::now(),
            chat: std::collections::VecDeque::new(),
            mod_chat: Vec::new(),
            closing: VecDeque::new(),
            closed_window: false,
            connection,
            version: Default::default(),
            alpha: None,
            local: None,
            paused: false,
            next_tick: Instant::now(),
            shown: None,
            local_timing: Default::default(),
            strikes: 0,
            terrain: Terrain::empty(),
            entities: Entities::default(),
            inventory: Inventory::default(),
            changes: Vec::new(),
            effects: Vec::new(),
            sounds: Vec::new(),
            sound_random: crate::biome::JavaRandom::new(173),
            sleeping: None,
            sleep_timer: 0,
            sleep_tick: Instant::now(),
            health: 20,
            damage_feedback: Default::default(),
            dimension: 0,
            velocity: None,
            fall_forgotten: false,
            push: glam::DVec3::ZERO,
            shove: glam::DVec3::ZERO,
            respawned: false,
            respawn_requested: false,
            sneaking: false,
            seed: None,
            correction: None,
            look: (0., 0.),
            dirty: Default::default(),
            disconnected: None,
            spawn: None,
            last_region: Instant::now(),
            last_position: Instant::now(),
            remote_emotes: Default::default(),
            hydra_status: Default::default(),
            evolutions: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            hydra_voice: None,
            #[cfg(not(target_arch = "wasm32"))]
            hosting: None,
            #[cfg(not(target_arch = "wasm32"))]
            friend_lost: false,
        }
    }

    /// `stage` follows Beta's screens: 0 connecting, 1 logging in, 2 downloading terrain.
    pub fn join_cancellable(
        address: &str,
        username: &str,
        version: Option<protocol::Version>,
        cancel: &AtomicBool,
        stage: &AtomicU8,
    ) -> Result<Self> {
        ensure!(!cancel.load(Ordering::Relaxed), "Connection cancelled");
        let mut session = Self::begin_join(address, username, version)?;
        stage.store(1, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "Connection cancelled");
            if session.joined(stage, deadline)? {
                return Ok(session);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Opens the connection without waiting for the world; `joined` says when it has come.
    /// Without a version, Beta's handshake goes first and an older server's answer makes
    /// `poll` join again as Alpha 1.2.6, then Beta 1.1_02.
    pub fn begin_join(
        address: &str,
        username: &str,
        version: Option<protocol::Version>,
    ) -> Result<Self> {
        println!("Connecting to {address} as {username}...");
        let version = version.unwrap_or_default();
        let mut session = Self::from_connection(Connection::connect(address, username, version)?);
        session.speak(version);
        Ok(session)
    }

    pub fn version(&self) -> protocol::Version {
        self.version
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn ended(&mut self, reason: String) {
        self.connection = None;
        self.disconnected = Some(reason);
    }

    /// A chat line or command, in the server's own string encoding.
    pub fn say(&mut self, message: &str) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(server) = &mut self.hosting {
            // As much as a guest can say, and on one line as theirs is.
            let line = crate::p2p::plain(message, 100);
            if !line.is_empty() {
                server.say(&line);
            }
            return Ok(());
        }
        self.send(match self.version {
            protocol::Version::Beta173 => protocol::chat(message)?,
            _ => protocol::alpha::chat(message)?,
        })
    }

    /// One step of joining: true once the position and the first terrain have arrived.
    pub fn joined(&mut self, stage: &AtomicU8, deadline: Instant) -> Result<bool> {
        #[cfg(target_arch = "wasm32")]
        if self.connection.as_ref().is_some_and(|c| c.socket.open()) {
            stage.fetch_max(1, Ordering::Relaxed);
        }
        self.poll()?;
        if let Some(reason) = &self.disconnected {
            bail!("{reason}");
        }
        if self.entities.own_id.is_some() {
            stage.store(2, Ordering::Relaxed);
        }
        let ready = self.spawn.is_some() && !self.terrain.chunks.is_empty();
        if ready
            && (self.last_region.elapsed() > Duration::from_millis(500)
                || Instant::now() >= deadline)
        {
            self.terrain.width = ((self.terrain.chunks.len() as f32).sqrt() * 16.).max(16.);
            println!("Received {} server chunks.", self.terrain.chunks.len());
            return Ok(true);
        }
        ensure!(
            Instant::now() < deadline,
            "Timed out waiting for server position and terrain"
        );
        Ok(false)
    }

    fn apply_server_pose(&mut self, pose: Pose) -> Result<()> {
        // NetClientHandler.handleFlying echoes on the game thread as it moves
        // the player, so no older queued position can follow the echo.
        self.send(protocol::position(pose)?)?;
        self.entities.own_feet = pose.feet;
        self.look = (pose.yaw, pose.pitch);
        self.velocity = None;
        self.correction = Some(pose);
        self.spawn = Some(pose);
        self.terrain.target = pose.feet.as_vec3();
        Ok(())
    }

    pub fn update_position(&mut self, pose: Pose, on_ground: bool) -> Result<()> {
        self.entities.own_feet = pose.feet;
        self.look = (pose.yaw, pose.pitch);
        if let Some(world) = &mut self.local {
            // Behind a loading screen the world has moved the player itself (a portal, a
            // respawn); the client's pose catches up when it arrives.
            if world.building().is_some() {
                return Ok(());
            }
            (world.player.feet, world.player.yaw, world.player.pitch) =
                (pose.feet, pose.yaw, pose.pitch);
            world.on_ground = on_ground;
            return Ok(());
        }
        if self.health <= 0 || self.spawn.is_none() || self.respawn_requested {
            return Ok(());
        }
        let now = Instant::now();
        if let Some(next) = next_movement_tick(self.last_position, now) {
            self.alpha_tick()?;
            if let Some(connection) = &self.connection {
                if self.vehicle.is_some() {
                    // Entity.updateRidden: the rider's own tick leaves its input's push under
                    // the drag of water or air, and that is the motion sent.
                    let rider = crate::player::body(pose.feet);
                    let wet = crate::movement_environment::water_current(&self.terrain, rider).0;
                    let drag = f64::from(if wet { 0.8_f32 } else { 0.91 });
                    self.send(protocol::riding(
                        pose,
                        self.riding_motion * drag,
                        on_ground,
                    )?)?;
                } else {
                    connection.send_position(pose, on_ground)?;
                }
            }
            self.last_position = next;
        }
        Ok(())
    }

    pub fn send(&self, bytes: Vec<u8>) -> Result<()> {
        if let Some(connection) = &self.connection {
            connection
                .outgoing
                .try_send(bytes)
                .context("Queueing interaction")?;
        }
        Ok(())
    }
    pub fn request_respawn(&mut self) -> Result<()> {
        if self.health <= 0 && self.local.is_some() {
            // GuiGameOver's Respawn: Minecraft.respawn.
            self.with_world(|_, world| world.respawn())
                .unwrap_or(Ok(()))?;
            let world = self.local.as_mut().expect("checked above");
            for message in std::mem::take(&mut world.messages) {
                self.chat.push_back((message.to_owned(), Instant::now()));
            }
            let pose = Pose {
                feet: world.player.feet,
                yaw: world.player.yaw,
                pitch: world.player.pitch,
            };
            self.health = world.player.health;
            self.inventory = Inventory::default();
            self.damage_feedback = Default::default();
            self.entities.own_flags = 0;
            self.entities.pickups.clear();
            self.sleeping = None;
            self.respawned = true;
            self.spawn = Some(pose);
            self.correction = Some(pose);
            return Ok(());
        }
        if self.health <= 0 && !self.respawn_requested {
            if self.alpha.is_some() {
                // EntityClientPlayerMP.func_9367_r.
                self.alpha_sync()?;
            }
            self.send(if self.version.alpha_rules() {
                vec![9]
            } else {
                vec![9, self.dimension as u8]
            })?;
            self.respawn_requested = true;
        }
        Ok(())
    }
    pub fn set_sneaking(&mut self, sneaking: bool) -> Result<()> {
        if self.sneaking != sneaking
            && self.health > 0
            && let Some(id) = self.entities.own_id
        {
            if self.version.alpha_rules() {
                self.send(protocol::alpha::animation(
                    id,
                    if sneaking { 104 } else { 105 },
                ))?;
            } else {
                let mut bytes = vec![19];
                bytes.extend(id.to_be_bytes());
                bytes.push(if sneaking { 1 } else { 2 });
                self.send(bytes)?;
            }
            self.sneaking = sneaking;
        }
        Ok(())
    }
    pub fn close_window(&mut self) -> Result<()> {
        self.close_window_as(false)
    }
    /// `forced`: EntityPlayerSP.closeScreen, which first makes the player's own inventory the
    /// open container, so only the cursor is thrown and a workbench's grid is lost.
    ///
    /// Closes at once, as EntityClientPlayerMP.closeScreen does: clicks the server has not
    /// answered are settled by its late replies (`Inventory::close`), not waited for.
    fn close_window_as(&mut self, forced: bool) -> Result<()> {
        self.inventory.cancel_pointer();
        // What the screen showed was clicked goes out first, as far as the queue allows.
        // Singleplayer and Alpha act on clicks the frame they are made.
        if self.inventory.window.is_some() && self.local.is_none() && self.alpha.is_none() {
            self.send_inventory_clicks()?;
        }
        if self.alpha.is_some() {
            return self.alpha_close();
        }
        if self.local.is_some() {
            // Container.onCraftGuiClosed throws the cursor; ContainerPlayer and
            // ContainerWorkbench then throw their crafting grid.
            let mut thrown: Vec<_> = self.inventory.cursor.take().into_iter().collect();
            match &self.inventory.window {
                Some(w) if w.id == 0 => {
                    thrown.extend(
                        self.inventory.slots[1..5]
                            .iter_mut()
                            .filter_map(Option::take),
                    );
                    self.inventory.slots[0] = None;
                }
                Some(w) if w.kind == 1 && !forced => thrown.extend(w.slots[1..10].iter().flatten()),
                _ => {}
            }
            self.with_world(|session, world| {
                world.close_window(&session.inventory);
                thrown.into_iter().for_each(|stack| world.throw(stack));
            });
        }
        if let Some((w, unsent)) = self.inventory.close() {
            if self.connection.is_some() {
                self.closing.extend(unsent);
                self.closing.push_back(vec![101, w.id]);
                self.send_closing()?;
            }
            if w.id == 0 {
                self.inventory.slots[..5].fill(None);
            }
            self.closed_window = true;
        }
        self.inventory.cursor = None;
        Ok(())
    }
    fn send_closing(&mut self) -> Result<()> {
        let Some(connection) = &self.connection else {
            self.closing.clear();
            return Ok(());
        };
        while let Some(packet) = self.closing.pop_front() {
            match connection.outgoing.try_send(packet) {
                Ok(()) => {}
                Err(TrySendError::Full(packet)) => {
                    self.closing.push_front(packet);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => bail!("Network writer stopped"),
            }
        }
        Ok(())
    }
    pub fn wake(&mut self) -> Result<()> {
        if self.local.is_some() {
            // Alone nobody waits for the sleeper, and there is no screen to get up from.
            if self.is_shared() {
                self.with_world(|_, world| {
                    if world.player.sleeping {
                        world.wake(true, false);
                    }
                });
            }
            return Ok(());
        }
        if self.sleeping.is_some()
            && let Some(id) = self.entities.own_id
        {
            let mut b = vec![19];
            b.extend(id.to_be_bytes());
            b.push(3);
            self.send(b)?;
        }
        Ok(())
    }
    pub fn interact(&mut self, command: crate::interactions::Command) -> Result<()> {
        use crate::interactions::Command;
        if self.local.is_some() {
            self.interact_local(command);
            return Ok(());
        }
        if self.alpha.is_some() {
            return self.alpha_interact(command);
        }
        if self.version == protocol::Version::Beta11 {
            return self.beta11_interact(command);
        }
        match command {
            // PlayerControllerMP only ever sends a dig's start and finish; letting go says
            // nothing to the server.
            Command::Dig { status: 1, .. } => Ok(()),
            Command::Dig { status, hit } => {
                self.send(protocol::digging(status, hit.pos, hit.face)?)
            }
            Command::Use(hit) => {
                self.send(protocol::use_item(hit, self.inventory.held()))?;
                self.shoot_bow(hit)
            }
            Command::Entity { id, attack } => {
                if let Some(own) = self.entities.own_id {
                    self.send(protocol::use_entity(own, id, attack))?;
                }
                Ok(())
            }
            Command::Hit(_) | Command::Mining(_) | Command::Release | Command::Pat => Ok(()),
        }
    }

    /// Minecraft.clickMouse(1) with a bow in hand. A block that does nothing with the click
    /// passes it on to the item (PlayerControllerMP.sendUseItem, a second Packet15 at the
    /// air), and ItemBow.onItemRightClick takes an arrow from the client's own inventory,
    /// hotbar first, without waiting for the server to say so.
    fn shoot_bow(&mut self, hit: Option<crate::targeting::BlockHit>) -> Result<()> {
        let held = self.inventory.held();
        if held.is_none_or(|s| s.id != 261)
            || hit.is_some_and(|h| crate::placement::activates(h.state))
        {
            return Ok(());
        }
        if hit.is_some() {
            self.send(if self.version == protocol::Version::Beta11 {
                protocol::beta11::use_item(None, held)
            } else {
                protocol::use_item(None, held)
            })?;
        }
        // InventoryPlayer.consumeInventoryItem: one from the first stack of arrows.
        let arrows = (36..45)
            .chain(9..36)
            .find(|&n| self.inventory.slots[n].is_some_and(|s| s.id == 262));
        if let Some(n) = arrows {
            let stack = self.inventory.slots[n].and_then(alpha::less);
            self.inventory.set_slot(0, n as i16, stack);
        }
        Ok(())
    }

    /// Beta 1.1_02's PlayerControllerMP: Alpha's dig stream, with the server keeping the
    /// inventory.
    fn beta11_interact(&mut self, command: crate::interactions::Command) -> Result<()> {
        use crate::interactions::Command;
        match command {
            Command::Dig { status: 0, hit } => {
                self.send(protocol::alpha::digging(0, hit.pos, hit.face)?)?;
                let held = self.inventory.held().map_or(0, |s| s.id);
                if crate::interactions::strength(true, held, hit.state.0, false, true) >= 1. {
                    self.send(protocol::alpha::digging(3, hit.pos, hit.face)?)?;
                }
                Ok(())
            }
            Command::Dig { status: 2, hit } => {
                self.send(protocol::alpha::digging(3, hit.pos, hit.face)?)
            }
            Command::Mining(hit) => self.send(protocol::alpha::digging(1, hit.pos, hit.face)?),
            Command::Release => self.send(protocol::alpha::release()),
            Command::Use(hit) => {
                self.send(protocol::beta11::use_item(hit, self.inventory.held()))?;
                self.shoot_bow(hit)
            }
            Command::Entity { id, attack } => {
                if let Some(own) = self.entities.own_id {
                    self.send(protocol::use_entity(own, id, attack))?;
                }
                Ok(())
            }
            Command::Dig { .. } | Command::Hit(_) | Command::Pat => Ok(()),
        }
    }
    /// EntityPlayerSP.dropCurrentItem, or Packet14 status 4 to the server: throw one of the
    /// held stack.
    pub fn drop_item(&mut self) -> Result<bool> {
        let index = 36 + usize::from(self.inventory.selected);
        let Some(stack) = self.inventory.slots[index] else {
            return Ok(false);
        };
        if self.alpha.is_some() {
            self.inventory.set_slot(0, index as i16, alpha::less(stack));
            self.alpha_throw(crate::inventory::ItemStack { count: 1, ..stack })?;
            return Ok(true);
        }
        if self.local.is_none() {
            self.send(protocol::drop_item())?;
            return Ok(true);
        }
        self.inventory.slots[index] = (stack.count > 1).then_some(crate::inventory::ItemStack {
            count: stack.count - 1,
            ..stack
        });
        self.with_world(|_, world| world.throw(crate::inventory::ItemStack { count: 1, ..stack }));
        Ok(true)
    }
    /// Text from the sign editor.
    pub fn update_sign(&mut self, pos: IVec3, lines: [String; 4]) -> Result<()> {
        if self.local.is_some() {
            self.with_world(|_, world| world.sign(pos, lines));
            return Ok(());
        }
        if self.alpha.is_some() {
            self.alpha_sign(pos, &lines)?;
        } else if self.version == protocol::Version::Beta11 {
            self.send(protocol::beta11::update_sign(pos, &lines)?)?;
        } else {
            self.send(protocol::update_sign(pos, &lines)?)?;
        }
        self.terrain.update_sign(pos, lines);
        Ok(())
    }
    /// EntityLightningBolt: the bolt, its thunder and its bang.
    /// A bolt's look and thunder; a singleplayer bolt passes its random's seed, so the flashes
    /// follow the world's.
    fn strike(&mut self, id: i32, position: DVec3, seed: Option<i64>) {
        let seed = seed.unwrap_or_else(|| {
            (id as i64).wrapping_mul(341873128712) ^ self.sound_random.int(1 << 30) as i64
        });
        if self.lightning.len() < 256 {
            self.lightning.push(crate::lightning::Strike::new(
                position,
                seed,
                Instant::now(),
            ));
        }
        let pitch = 0.8 + self.sound_random.float() * 0.2;
        self.queue_sound(crate::sound_rules::Sound::new(
            "ambient.weather.thunder",
            10000.,
            pitch,
            position,
        ));
        let pitch = 0.5 + self.sound_random.float() * 0.2;
        self.queue_sound(crate::sound_rules::Sound::new(
            "random.explode",
            2.,
            pitch,
            position,
        ));
    }
    /// RenderGlobal.playAuxSFX.
    fn effect(&mut self, id: i32, pos: IVec3, data: i32) {
        if let Some(sound) = crate::sound_rules::effect(id, pos, &mut self.sound_random) {
            self.queue_sound(sound);
        }
        if id == 2001
            && let Some(sound) = crate::sound_rules::block(
                (data & 255) as u8,
                crate::sound_rules::BlockEvent::Break,
                pos.as_dvec3() + glam::DVec3::splat(0.5),
            )
        {
            self.queue_sound(sound);
        }
        if self.effects.len() < 256 {
            self.effects.push((id, pos, data));
        }
    }
    pub fn select_slot(&mut self, slot: u8) -> Result<()> {
        if slot >= 9 || slot == self.inventory.selected {
            return Ok(());
        }
        // Alpha has no slot packet: the next tick sends the newly held item.
        if let Some(connection) = self.connection.as_ref().filter(|_| self.alpha.is_none()) {
            connection
                .outgoing
                .try_send(protocol::held_slot(slot))
                .context("Queueing held-slot change")?;
        }
        self.inventory.select(slot);
        Ok(())
    }

    pub fn swing_arm(&mut self) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(server) = &mut self.hosting {
            server.swing();
        }
        if let (Some(connection), Some(entity)) = (&self.connection, self.entities.own_id) {
            connection
                .outgoing
                .try_send(protocol::swing(entity))
                .context("Queueing arm animation")?;
        }
        Ok(())
    }
}

/// Goes on with the tick under way and runs those that are due, until it is `until`. What is
/// left is for the next frame. `step` has one go on until then, beginning it if need be, and
/// says whether some of it is left. Gives how many were ended.
fn run_local_ticks(
    next_tick: &mut Instant,
    mut under_way: bool,
    now: Instant,
    until: Instant,
    mut step: impl FnMut(Instant) -> Result<bool>,
) -> Result<u32> {
    const INTERVAL: Duration = Duration::from_millis(50);
    const MAX_TICKS: u32 = 10;
    let mut ran = 0;
    while under_way || *next_tick <= now && ran < MAX_TICKS {
        if !under_way {
            // Any further behind than this is let go.
            *next_tick = (*next_tick).max(now - INTERVAL * MAX_TICKS) + INTERVAL;
        }
        under_way = step(until)?;
        ran += u32::from(!under_way);
        if under_way || Instant::now() >= until {
            break;
        }
    }
    Ok(ran)
}

mod alpha;
mod commands;
#[cfg(not(target_arch = "wasm32"))]
mod hosting;
mod hydra_status;
pub use hydra_status::PlayerList;
mod local;
mod poll;
mod remote_emotes;
mod remote_placement;

#[cfg(test)]
pub(crate) mod tests;

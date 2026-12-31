//! The browser has no TCP, so the web build reaches a server through a WebSocket bridge
//! (DocOps docs/WEB.md) that passes the bytes on unchanged. The bridge's address is the server's.
//! The game thread pumps it each poll: what arrived is cut into packets, and what is queued
//! is sent.

use std::{cell::RefCell, io, rc::Rc};

use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

use super::*;

pub(super) struct Socket {
    socket: WebSocket,
    url: String,
    commands: Receiver<Vec<u8>>,
    events: mpsc::Sender<Packet>,
    received: Rc<RefCell<Vec<u8>>>,
    /// Set by the browser when the socket closes: whether it had opened, and why.
    closed: Rc<RefCell<Option<(bool, String)>>>,
    username: String,
    login_sent: bool,
    logged_in: bool,
    /// The first bytes of the reply showed which version the server speaks.
    answered: bool,
    stopped: bool,
    _handlers: [Closure<dyn FnMut(JsValue)>; 3],
}

impl Socket {
    pub(super) fn open(&self) -> bool {
        self.socket.ready_state() == WebSocket::OPEN
    }
}

/// `ws://` for a page served over http, `wss://` over https, as the browser allows.
fn url(address: &str) -> String {
    let secure = web_sys::window()
        .and_then(|window| window.location().protocol().ok())
        .is_some_and(|protocol| protocol == "https:");
    format!("{}://{address}", if secure { "wss" } else { "ws" })
}

fn incomplete(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::UnexpectedEof)
    })
}

impl Connection {
    pub(super) fn connect(
        address: &str,
        username: &str,
        version: protocol::Version,
    ) -> Result<Self> {
        ensure!(
            !username.is_empty()
                && username.len() <= 16
                && username
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "Use a Beta username of 1 to 16 ASCII letters, numbers, or underscores"
        );
        let url = url(address);
        let socket = WebSocket::new(&url)
            .map_err(|error| anyhow::anyhow!("Cannot connect to {url}: {error:?}"))?;
        socket.set_binary_type(BinaryType::Arraybuffer);
        let received = Rc::new(RefCell::new(Vec::new()));
        let closed = Rc::new(RefCell::new(None));
        let opened = Rc::new(RefCell::new(false));
        let on_message = {
            let received = received.clone();
            Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                let event: MessageEvent = event.unchecked_into();
                if let Ok(buffer) = event.data().dyn_into::<js_sys::ArrayBuffer>() {
                    received
                        .borrow_mut()
                        .extend(js_sys::Uint8Array::new(&buffer).to_vec());
                }
            })
        };
        let on_open = {
            let opened = opened.clone();
            Closure::<dyn FnMut(JsValue)>::new(move |_| *opened.borrow_mut() = true)
        };
        let on_close = {
            let (closed, opened) = (closed.clone(), opened.clone());
            Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                let event: CloseEvent = event.unchecked_into();
                let reason = match event.reason() {
                    reason if reason.is_empty() => format!("code {}", event.code()),
                    reason => format!("code {}: {reason}", event.code()),
                };
                *closed.borrow_mut() = Some((*opened.borrow(), reason));
            })
        };
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        // Sent as the socket opens; one game thread needs no backpressure from the queue.
        let (outgoing, commands) = mpsc::sync_channel::<Vec<u8>>(4096);
        let (events_sender, events) = mpsc::channel();
        outgoing.send(match version {
            protocol::Version::Beta173 => protocol::handshake(username)?,
            protocol::Version::Alpha126 | protocol::Version::Beta11 => {
                protocol::alpha::handshake(username)?
            }
        })?;
        Ok(Self {
            events,
            outgoing,
            version,
            address: address.to_owned(),
            username: username.to_owned(),
            socket: Socket {
                socket,
                url,
                commands,
                events: events_sender,
                received,
                closed,
                username: username.to_owned(),
                login_sent: false,
                logged_in: false,
                answered: version != protocol::Version::Beta173,
                stopped: false,
                _handlers: [on_message, on_open, on_close],
            },
        })
    }

    /// Cuts what has arrived into packets for `poll` and sends what is queued.
    pub(super) fn pump(&mut self) {
        let socket = &mut self.socket;
        if socket.stopped {
            return;
        }
        if let Err(error) = self.read() {
            self.stop(format!("{error:#}"));
            return;
        }
        if self.socket.stopped {
            return;
        }
        if self.socket.open() {
            while let Ok(bytes) = self.socket.commands.try_recv() {
                if bytes.is_empty() {
                    break;
                }
                if let Err(error) = self.socket.socket.send_with_u8_array(&bytes) {
                    self.stop(format!("Network write failed: {error:?}"));
                    return;
                }
            }
        }
        let closed = self.socket.closed.borrow_mut().take();
        if let Some((opened, reason)) = closed {
            let socket = &self.socket;
            if opened && !socket.answered {
                self.retry(protocol::Version::Alpha126);
                return;
            }
            self.stop(if opened {
                format!(
                    "Connection failed while {}: the WebSocket bridge closed ({reason})",
                    socket.phase()
                )
            } else {
                format!(
                    "Cannot connect to {}: no WebSocket bridge answered ({reason})",
                    socket.url
                )
            });
        }
    }

    /// NetworkReaderThread's work: the login exchange, then packets for the game.
    fn read(&mut self) -> Result<()> {
        let received = self.socket.received.clone();
        let mut received = received.borrow_mut();
        if !self.socket.answered {
            let Some(head) = received.first_chunk::<4>() else {
                return Ok(());
            };
            self.socket.answered = true;
            if protocol::alpha::replied(*head) {
                self.retry(protocol::Version::Alpha126);
                return Ok(());
            }
        }
        let mut used = 0;
        let started = Instant::now();
        while used < received.len() && started.elapsed() < Duration::from_millis(4) {
            let mut cursor = io::Cursor::new(&received[used..]);
            let packet = match protocol::read_versioned(&mut cursor, self.version) {
                Ok(packet) => packet,
                Err(error) if incomplete(&error) => break,
                Err(error) => {
                    return Err(error).with_context(|| {
                        format!("Connection failed while {}", self.socket.phase())
                    });
                }
            };
            used += cursor.position() as usize;
            let socket = &mut self.socket;
            match packet {
                Packet::KeepAlive => self.outgoing.try_send(vec![0])?,
                Packet::Handshake(server) => {
                    ensure!(!socket.login_sent, "Duplicate server handshake");
                    ensure!(
                        server == "-",
                        "Online-mode authentication is not implemented; use an offline-mode server"
                    );
                    self.outgoing.try_send(match self.version {
                        protocol::Version::Beta173 => protocol::login(&socket.username)?,
                        protocol::Version::Alpha126 => protocol::alpha::login(&socket.username)?,
                        protocol::Version::Beta11 => protocol::beta11::login(&socket.username)?,
                    })?;
                    socket.login_sent = true;
                }
                packet @ Packet::Login { .. } => {
                    ensure!(
                        socket.login_sent && !socket.logged_in,
                        "Unexpected server login"
                    );
                    socket.logged_in = true;
                    socket.events.send(packet)?;
                }
                Packet::Position(pose) => {
                    ensure!(socket.logged_in, "Position arrived before login");
                    socket.events.send(Packet::Position(pose))?;
                }
                Packet::Ignored => {}
                // A browser cannot open the raw TCP side channel a Hydra server offers.
                Packet::EstablishChannel { .. } => {}
                Packet::ServerPing(time) => {
                    self.outgoing.try_send(protocol::server_ping(time))?;
                }
                Packet::Evolutions(event) => {
                    if socket.login_sent {
                        if let evolutions::Event::Handshake { .. } = event {
                            let response = protocol::event(&evolutions::response())?;
                            self.outgoing.try_send(response)?;
                        }
                        socket.events.send(Packet::Evolutions(event))?;
                    }
                }
                // NetLoginHandler: a newer server turns Alpha away; Beta 1.1_02 is next.
                Packet::Disconnect(reason)
                    if self.version == protocol::Version::Alpha126
                        && !socket.logged_in
                        && reason == protocol::alpha::OUTDATED =>
                {
                    self.retry(protocol::Version::Beta11);
                    return Ok(());
                }
                Packet::Disconnect(reason) => bail!("{reason}"),
                packet => {
                    ensure!(socket.logged_in, "World data arrived before login");
                    socket.events.send(packet)?;
                }
            }
        }
        received.drain(..used);
        Ok(())
    }

    /// The server turned this version away: join again as `version`.
    fn retry(&mut self, version: protocol::Version) {
        let socket = &mut self.socket;
        socket.stopped = true;
        let _ = socket.events.send(Packet::Retry(version));
        let _ = socket.socket.close();
    }

    fn stop(&mut self, reason: String) {
        let socket = &mut self.socket;
        socket.stopped = true;
        let _ = socket.events.send(Packet::Disconnect(reason));
        let _ = socket.socket.close();
    }
}

impl Socket {
    fn phase(&self) -> &'static str {
        if self.logged_in {
            "receiving world data"
        } else if self.login_sent {
            "logging in"
        } else {
            "waiting for the server handshake"
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // WorldClient.sendQuittingDisconnectingPacket: leaving says so before the socket closes.
        if !self.socket.stopped && self.socket.open() {
            while let Ok(bytes) = self.socket.commands.try_recv() {
                let _ = self.socket.socket.send_with_u8_array(&bytes);
            }
            let _ = self.socket.socket.send_with_u8_array(&self.quit());
        }
        let socket = &self.socket.socket;
        socket.set_onmessage(None);
        socket.set_onopen(None);
        socket.set_onclose(None);
        let _ = socket.close();
    }
}

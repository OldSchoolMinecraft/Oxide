//! A stream of bytes both ways, used like a `TcpStream`.
//!
//! Each direction is a [`Pipe`]: a buffer of bounded size with one end written and the other
//! read. The two ends of [`Stream::pair`] are each other's; those of a connection's streams are
//! the driver thread's, which moves the bytes in and out of QUIC. It takes from the network only
//! what fits here, so a reader who stops makes QUIC stop the sender.

use crate::{
    driver::Waker,
    lock,
    peer::{Counted, Handle},
};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// What each direction holds of each stream.
pub(crate) const PIPE: usize = 256 * 1024;

#[derive(Default)]
struct State {
    bytes: VecDeque<u8>,
    /// Nothing more is written.
    finished: bool,
    /// Nothing more is read.
    unread: bool,
    /// The connection is gone, and why.
    failed: Option<String>,
    /// The driver has more to put in once there is room.
    hungry: bool,
}

impl State {
    fn space(&self) -> usize {
        PIPE.saturating_sub(self.bytes.len())
    }

    /// Why nothing can be written, if nothing can.
    fn unwritable(&self) -> Option<io::Error> {
        if let Some(reason) = &self.failed {
            return Some(io::Error::new(
                io::ErrorKind::ConnectionReset,
                reason.clone(),
            ));
        }
        (self.finished || self.unread).then(|| io::ErrorKind::BrokenPipe.into())
    }
}

pub(crate) struct Pipe {
    state: Mutex<State>,
    /// Bytes came, or none will.
    readable: Condvar,
    /// Room came, or none will.
    writable: Condvar,
    /// The driver, if it has one of the ends.
    driver: Option<Arc<Waker>>,
}

impl Pipe {
    pub fn new(driver: Option<Arc<Waker>>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::default(),
            readable: Condvar::new(),
            writable: Condvar::new(),
            driver,
        })
    }

    fn wake_driver(&self) {
        if let Some(driver) = &self.driver {
            driver.wake();
        }
    }

    fn read(&self, buffer: &mut [u8], timeout: Option<Duration>) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let mut state = lock(&self.state);
        let deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        while state.bytes.is_empty() {
            if state.finished || state.unread {
                return Ok(0);
            }
            if let Some(reason) = &state.failed {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    reason.clone(),
                ));
            }
            state = wait(&self.readable, state, deadline)?;
        }
        let count = state.bytes.read(buffer)?;
        // Told once there is room worth filling, not for every byte.
        let feed = state.hungry && state.space() >= PIPE / 4;
        state.hungry &= !feed;
        drop(state);
        self.writable.notify_all();
        if feed {
            self.wake_driver();
        }
        Ok(count)
    }

    fn write(&self, bytes: &[u8], timeout: Option<Duration>) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let mut state = lock(&self.state);
        let deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        loop {
            if let Some(error) = state.unwritable() {
                return Err(error);
            }
            if state.space() > 0 {
                break;
            }
            state = wait(&self.writable, state, deadline)?;
        }
        let count = bytes.len().min(state.space());
        state.bytes.extend(&bytes[..count]);
        drop(state);
        self.readable.notify_all();
        self.wake_driver();
        Ok(count)
    }

    fn try_write(&self, bytes: &[u8]) -> io::Result<bool> {
        if bytes.len() > PIPE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "more than a stream ever has room for",
            ));
        }
        let mut state = lock(&self.state);
        if let Some(error) = state.unwritable() {
            return Err(error);
        }
        if state.space() < bytes.len() {
            return Ok(false);
        }
        state.bytes.extend(bytes);
        drop(state);
        self.readable.notify_all();
        self.wake_driver();
        Ok(true)
    }

    /// No more is written; what was is still read.
    pub fn finish(&self) {
        lock(&self.state).finished = true;
        self.readable.notify_all();
        self.writable.notify_all();
        self.wake_driver();
    }

    /// No more is read, and what waits is dropped.
    pub fn stop_reading(&self) {
        {
            let mut state = lock(&self.state);
            state.unread = true;
            state.bytes = VecDeque::new();
        }
        self.readable.notify_all();
        self.writable.notify_all();
        self.wake_driver();
    }

    /// The connection ended. What has come is still read.
    pub fn fail(&self, reason: &str) {
        lock(&self.state)
            .failed
            .get_or_insert_with(|| reason.to_owned());
        self.readable.notify_all();
        self.writable.notify_all();
    }

    /// For the driver: hands what waits to `send`, which says how much of it went, until it
    /// takes no more. Returns whether everything ever to be written has gone.
    pub fn drain<E>(&self, mut send: impl FnMut(&[u8]) -> Result<usize, E>) -> Result<bool, E> {
        let mut state = lock(&self.state);
        let mut sent = false;
        let result = loop {
            let bytes = state.bytes.as_slices().0;
            if bytes.is_empty() {
                break Ok(state.finished);
            }
            match send(bytes) {
                Ok(0) => break Ok(false),
                Ok(count) => {
                    let count = count.min(bytes.len());
                    state.bytes.drain(..count);
                    sent = true;
                }
                Err(error) => break Err(error),
            }
        };
        drop(state);
        if sent {
            self.writable.notify_all();
        }
        result
    }

    /// For the driver: whether there is something it has not taken yet.
    pub fn waits(&self) -> bool {
        !lock(&self.state).bytes.is_empty()
    }

    /// For the driver: asks `take` for bytes while there is room, which gives `None` when it has
    /// none. False if nobody reads any more.
    pub fn fill<B: AsRef<[u8]>>(&self, mut take: impl FnMut(usize) -> Option<B>) -> bool {
        let mut state = lock(&self.state);
        if state.unread {
            return false;
        }
        let mut came = false;
        loop {
            let space = state.space();
            if space == 0 {
                state.hungry = true;
                break;
            }
            let Some(bytes) = take(space) else { break };
            state.bytes.extend(bytes.as_ref());
            came = true;
        }
        drop(state);
        if came {
            self.readable.notify_all();
        }
        true
    }
}

fn wait<'a>(
    condition: &Condvar,
    state: MutexGuard<'a, State>,
    deadline: Option<Instant>,
) -> io::Result<MutexGuard<'a, State>> {
    let Some(deadline) = deadline else {
        return Ok(condition
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner));
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(condition
        .wait_timeout(state, left)
        .unwrap_or_else(PoisonError::into_inner)
        .0)
}

struct Inner {
    incoming: Arc<Pipe>,
    outgoing: Arc<Pipe>,
    read_timeout: Mutex<Option<Duration>>,
    write_timeout: Mutex<Option<Duration>>,
    /// A stream keeps its connection open, and counts as one of it.
    _peer: Option<(Arc<Handle>, Option<Counted>)>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.outgoing.finish();
        self.incoming.stop_reading();
    }
}

/// A stream of bytes both ways. Clones are the same stream, as with `TcpStream::try_clone`; once
/// the last is dropped the stream is shut down.
///
/// Reading and writing block and may be done at once from different threads. What was written
/// before the stream or the writing ended is still delivered, as long as the connection lasts.
#[derive(Clone)]
pub struct Stream(Arc<Inner>);

impl Stream {
    /// Two streams in memory: what is written to one is read from the other.
    pub fn pair() -> (Self, Self) {
        let (left, right) = (Pipe::new(None), Pipe::new(None));
        (
            Self::new(left.clone(), right.clone(), None),
            Self::new(right, left, None),
        )
    }

    pub(crate) fn new(
        incoming: Arc<Pipe>,
        outgoing: Arc<Pipe>,
        peer: Option<(Arc<Handle>, Option<Counted>)>,
    ) -> Self {
        Self(Arc::new(Inner {
            incoming,
            outgoing,
            read_timeout: Mutex::default(),
            write_timeout: Mutex::default(),
            _peer: peer,
        }))
    }

    /// How long a read waits for something, for every clone; it then fails with `TimedOut`.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        set_timeout(&self.0.read_timeout, timeout)
    }

    /// How long a write waits for room, for every clone; it then fails with `TimedOut`.
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        set_timeout(&self.0.write_timeout, timeout)
    }

    /// Ends both directions at once for every clone, and whoever waits in one goes on: reads
    /// find the end, writes fail. The other side still gets what was written before.
    pub fn shutdown(&self) {
        self.0.outgoing.finish();
        self.0.incoming.stop_reading();
    }

    /// Ends the writing: the other side finds the end after what was written. Reading goes on.
    pub fn finish(&self) {
        self.0.outgoing.finish();
    }

    /// Writes all of it, or nothing and returns false if there is no room now. Never waits.
    /// More than 256 KiB at once never fits and is an error.
    pub fn try_write(&self, bytes: &[u8]) -> io::Result<bool> {
        self.0.outgoing.try_write(bytes)
    }
}

/// Like `TcpStream`, which has no waiting of no time either.
fn set_timeout(place: &Mutex<Option<Duration>>, timeout: Option<Duration>) -> io::Result<()> {
    if timeout.is_some_and(|timeout| timeout.is_zero()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    *lock(place) = timeout;
    Ok(())
}

impl Read for &Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let timeout = *lock(&self.0.read_timeout);
        self.0.incoming.read(buffer, timeout)
    }
}

impl Write for &Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let timeout = *lock(&self.0.write_timeout);
        self.0.outgoing.write(bytes, timeout)
    }

    /// What is written is on its way at once; there is nothing to wait for.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buffer)
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn a_pair_carries_both_ways_with_backpressure() {
        let (left, right) = Stream::pair();
        let sent: Vec<u8> = (0..1_000_000u32).map(|n| n as u8).collect();
        let copy = sent.clone();
        let writer = thread::spawn(move || {
            (&left).write_all(&copy).unwrap();
            left.finish();
            let mut back = String::new();
            (&left).read_to_string(&mut back).unwrap();
            back
        });
        let mut got = Vec::new();
        (&right).read_to_end(&mut got).unwrap();
        assert!(got == sent);
        (&right).write_all(b"thanks").unwrap();
        drop(right);
        assert_eq!(writer.join().unwrap(), "thanks");
    }

    #[test]
    fn try_write_is_all_or_nothing() {
        let (left, right) = Stream::pair();
        assert!(left.try_write(&vec![1; PIPE - 10]).unwrap());
        assert!(!left.try_write(&[2; 11]).unwrap());
        assert!(left.try_write(&[2; 10]).unwrap());
        assert!(!left.try_write(&[3]).unwrap());
        assert!(left.try_write(&vec![0; PIPE + 1]).is_err());
        left.set_write_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let error = (&left).write(&[3]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        let mut all = vec![0; PIPE];
        (&right).read_exact(&mut all).unwrap();
        assert_eq!(all[PIPE - 11..], [&[1][..], &[2; 10]].concat());
    }

    #[test]
    fn shutdown_unblocks_every_clone() {
        let (left, right) = Stream::pair();
        left.try_write(&vec![0; PIPE]).unwrap();
        let reader = left.clone();
        let writer = left.clone();
        let reader = thread::spawn(move || (&reader).read(&mut [0; 8]).unwrap());
        let writer = thread::spawn(move || (&writer).write(&[0; 8]).unwrap_err().kind());
        thread::sleep(Duration::from_millis(30));
        left.shutdown();
        assert_eq!(reader.join().unwrap(), 0);
        assert_eq!(writer.join().unwrap(), io::ErrorKind::BrokenPipe);
        // The other end still gets what was written, and cannot answer.
        let mut rest = Vec::new();
        (&right).read_to_end(&mut rest).unwrap();
        assert_eq!(rest.len(), PIPE);
        assert!((&right).write(&[1]).is_err());

        let (left, _right) = Stream::pair();
        left.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let error = (&left).read(&mut [0; 8]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(left.set_read_timeout(Some(Duration::ZERO)).is_err());
    }
}

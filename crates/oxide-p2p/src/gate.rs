//! QUIC's usual congestion control (Cubic), with a way past it.
//!
//! QUIC keeps back everything while as much is under way as the network seemed to bear, a
//! goodbye and the packet that finds out about a new path included. When what is under way went
//! down a dead path, nothing says so for a long time. The [`Gate`] lets such a packet through.
//! It also tells when all that was sent has arrived, which QUIC itself does not.

use quinn_proto::{
    RttEstimator,
    congestion::{Controller, ControllerFactory, ControllerMetrics, CubicConfig},
};
use std::{
    any::Any,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// No window at all. QUIC does not space out packets either with one above 4 GiB.
const OPEN: u64 = 1 << 40;

#[derive(Default)]
pub(crate) struct Gate {
    open: AtomicBool,
    under_way: AtomicBool,
}

impl Gate {
    pub fn set_open(&self, open: bool) {
        self.open.store(open, Ordering::Relaxed);
    }

    /// Stream data was sent.
    pub fn sent(&self) {
        self.under_way.store(true, Ordering::Relaxed);
    }

    /// Whether stream data was sent of whose arrival nothing is known.
    pub fn under_way(&self) -> bool {
        self.under_way.load(Ordering::Relaxed)
    }
}

/// Makes the congestion control of one connection.
pub(crate) struct Gated(pub Arc<Gate>);

impl ControllerFactory for Gated {
    fn build(self: Arc<Self>, now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Cubic {
            gate: self.0.clone(),
            inner: Arc::new(CubicConfig::default()).build(now, mtu),
        })
    }
}

struct Cubic {
    gate: Arc<Gate>,
    inner: Box<dyn Controller>,
}

impl Controller for Cubic {
    fn on_sent(&mut self, now: Instant, bytes: u64, last_packet_number: u64) {
        self.inner.on_sent(now, bytes, last_packet_number);
    }

    fn on_ack(
        &mut self,
        now: Instant,
        sent: Instant,
        bytes: u64,
        app_limited: bool,
        rtt: &RttEstimator,
    ) {
        self.inner.on_ack(now, sent, bytes, app_limited, rtt);
    }

    fn on_end_acks(
        &mut self,
        now: Instant,
        in_flight: u64,
        app_limited: bool,
        largest_packet_num_acked: Option<u64>,
    ) {
        if in_flight == 0 {
            self.gate.under_way.store(false, Ordering::Relaxed);
        }
        self.inner
            .on_end_acks(now, in_flight, app_limited, largest_packet_num_acked);
    }

    fn on_congestion_event(
        &mut self,
        now: Instant,
        sent: Instant,
        is_persistent_congestion: bool,
        lost_bytes: u64,
    ) {
        self.inner
            .on_congestion_event(now, sent, is_persistent_congestion, lost_bytes);
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.inner.on_mtu_update(new_mtu);
    }

    fn window(&self) -> u64 {
        if self.gate.open.load(Ordering::Relaxed) {
            OPEN
        } else {
            self.inner.window()
        }
    }

    fn metrics(&self) -> ControllerMetrics {
        self.inner.metrics()
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(Self {
            gate: self.gate.clone(),
            inner: self.inner.clone_box(),
        })
    }

    fn initial_window(&self) -> u64 {
        self.inner.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

//! `oxide-relay`: lets Oxide players who cannot reach each other directly play together.
//!
//! It passes encrypted packets on and keeps nothing on disk. Run it on a computer with a public
//! address and its UDP port open, and give players `address:port`.

use anyhow::{Result, ensure};
use clap::Parser;
use oxide_p2p::relay::{DEFAULT_PORT, Limits, Relay};
use std::{net::IpAddr, sync::atomic::AtomicBool, time::Duration};

/// A relay for Oxide's peer-to-peer worlds
#[derive(Parser)]
#[command(version)]
struct Args {
    /// UDP port to listen on
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
    /// Address to listen on; every address of this computer if left out
    #[arg(long)]
    bind: Option<IpAddr>,
    /// Worlds open at once
    #[arg(long, default_value_t = Limits::default().rooms)]
    max_rooms: usize,
    /// Worlds open at once from one IP address
    #[arg(long, default_value_t = Limits::default().rooms_per_ip)]
    rooms_per_ip: usize,
    /// Guests in one world
    #[arg(long, default_value_t = Limits::default().channels_per_room)]
    channels_per_room: usize,
    /// KiB per second for each guest, both ways together
    #[arg(long, default_value_t = Limits::default().bytes_per_second / 1024)]
    rate: u32,
    /// Seconds until a world or guest that went silent is forgotten (players' clients report
    /// every 15 seconds)
    #[arg(long, default_value_t = Limits::default().idle.as_secs())]
    idle: u64,
}

fn main() -> Result<()> {
    let args = Args::parse();
    ensure!(args.rate > 0, "--rate must be at least 1");
    ensure!(args.idle >= 20, "--idle must be at least 20 seconds");
    let limits = Limits {
        rooms: args.max_rooms,
        rooms_per_ip: args.rooms_per_ip,
        channels_per_room: args.channels_per_room,
        bytes_per_second: args.rate.saturating_mul(1024),
        idle: Duration::from_secs(args.idle),
    };
    let mut relay = Relay::bind(args.bind, args.port, limits)?;
    println!("oxide-relay is listening on UDP port {}", relay.port()?);
    relay.run(&AtomicBool::new(false));
    Ok(())
}

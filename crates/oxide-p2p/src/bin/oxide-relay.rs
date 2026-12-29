//! `oxide-relay`: lets Oxide players who cannot reach each other directly play together.
//!
//! It passes encrypted packets on and keeps nothing on disk. Run it on a computer with a public
//! address and its UDP port open, and give players `address:port`.
//!
//! With `--introduce-only` it is the meeting server: it tells two games of each other so that they
//! can connect directly, and passes nothing on.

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
    /// Worlds open at once from one IP address [default: 4, or 32 with --introduce-only]
    #[arg(long)]
    rooms_per_ip: Option<usize>,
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
    /// Only introduce players to each other, and pass no game traffic on
    #[arg(long)]
    introduce_only: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    ensure!(args.rate > 0, "--rate must be at least 1");
    ensure!(args.idle >= 20, "--idle must be at least 20 seconds");
    let limits = Limits {
        rooms: args.max_rooms,
        // A room costs a meeting server next to nothing, and a provider's NAT can put many players
        // at one address.
        rooms_per_ip: args.rooms_per_ip.unwrap_or(if args.introduce_only {
            32
        } else {
            Limits::default().rooms_per_ip
        }),
        channels_per_room: args.channels_per_room,
        bytes_per_second: args.rate.saturating_mul(1024),
        idle: Duration::from_secs(args.idle),
        introduce_only: args.introduce_only,
    };
    let mut relay = Relay::bind(args.bind, args.port, limits)?;
    println!("oxide-relay is listening on UDP port {}", relay.port()?);
    relay.run(&AtomicBool::new(false));
    Ok(())
}

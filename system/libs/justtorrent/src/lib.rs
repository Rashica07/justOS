//! BitTorrent for justOS, without sockets or disks: the kernel
//! (`kernel/src/torrent.rs`) moves the bytes, this decides which.
//!
//! - [`bencode`]: the format of torrent files and of the replies.
//! - [`meta`]: torrent files (BEP 3) and magnet links (BEP 9).
//! - [`find`]: where the peers are: trackers over HTTP (BEP 3, 23) and UDP
//!   (BEP 15), and the DHT (BEP 5, read only).
//! - [`core`]: the exchange with the peers, as bytes in and bytes out, with
//!   the torrent's description taken from them for a magnet link (BEP 9),
//!   and peers told by peers (BEP 11).
//! - [`search`]: torrents of the Internet Archive.
//!
//! Not there: encrypted connections (MSE), uTP, version 2 torrents (BEP 52;
//! the hybrid ones work, by their version 1 half) and IPv6.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod bencode;
pub mod core;
pub mod find;
pub mod meta;
pub mod search;

pub use justwifi::crypto::sha1;

/// A torrent's name in the network: the SHA-1 of its description.
pub type Hash = [u8; 20];
/// Where a peer answers: IPv4 address and port.
pub type Addr = ([u8; 4], u16);

pub fn hex(h: &[u8]) -> alloc::string::String {
    h.iter().map(|b| alloc::format!("{b:02x}")).collect()
}

/// Peers written one after the other in 6 bytes each.
pub fn compact(b: &[u8]) -> alloc::vec::Vec<Addr> {
    b.chunks_exact(6).map(|c| ([c[0], c[1], c[2], c[3]], u16::from_be_bytes([c[4], c[5]]))).filter(|a| a.1 != 0 && a.0[0] != 0).collect()
}

//! Network interface listing and UDP socket helpers.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetInterface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub broadcast: Ipv4Addr,
    pub loopback: bool,
}

/// IPv4 interfaces, real ones first.
pub fn interfaces() -> Vec<NetInterface> {
    let mut list: Vec<NetInterface> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|iface| {
            let loopback = iface.is_loopback();
            match iface.addr {
                if_addrs::IfAddr::V4(v4) => {
                    let broadcast = if loopback {
                        v4.ip
                    } else {
                        v4.broadcast.unwrap_or_else(|| {
                            Ipv4Addr::from(u32::from(v4.ip) | !u32::from(v4.netmask))
                        })
                    };
                    Some(NetInterface {
                        name: iface.name,
                        ip: v4.ip,
                        broadcast,
                        loopback,
                    })
                }
                _ => None,
            }
        })
        .collect();
    list.sort_by(|a, b| (a.loopback, &a.name).cmp(&(b.loopback, &b.name)));
    list
}

/// Where a broadcast should go for the chosen interface.
pub fn broadcast_for(nic: Option<Ipv4Addr>) -> Ipv4Addr {
    nic.and_then(|ip| interfaces().into_iter().find(|i| i.ip == ip))
        .map(|i| i.broadcast)
        .unwrap_or(Ipv4Addr::BROADCAST)
}

/// A receive socket on `port` that other sockets (ours or another
/// application's) can share.
pub fn bind_shared(port: u16) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.set_broadcast(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    Ok(socket.into())
}

/// A send socket, optionally tied to one interface (which also becomes the
/// outgoing interface for multicast).
pub fn sender(nic: Option<Ipv4Addr>) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_broadcast(true)?;
    socket.set_multicast_loop_v4(true)?;
    socket.bind(&SocketAddr::from((nic.unwrap_or(Ipv4Addr::UNSPECIFIED), 0)).into())?;
    if let Some(ip) = nic {
        socket.set_multicast_if_v4(&ip)?;
    }
    Ok(socket.into())
}

//! Network interface listing and UDP socket helpers.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Instant;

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
    let socket: UdpSocket = socket.into();
    enable_timestamps(&socket);
    Ok(socket)
}

/// Asks the kernel to stamp each datagram with its arrival time.
#[cfg(unix)]
fn enable_timestamps(socket: &UdpSocket) {
    use std::os::fd::AsRawFd;
    let on: libc::c_int = 1;
    // Best effort: without it, packets are stamped when the thread reads them.
    unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_TIMESTAMP,
            &on as *const _ as *const libc::c_void,
            std::mem::size_of_val(&on) as libc::socklen_t,
        );
    }
}

#[cfg(not(unix))]
fn enable_timestamps(_socket: &UdpSocket) {}

/// Receives one datagram together with the moment it arrived.
///
/// On Unix that moment comes from the kernel, so it does not include the time
/// the datagram waited for this thread to be scheduled; frame timing figures
/// then describe the network, not this program.
#[cfg(unix)]
pub fn recv_timestamped(
    socket: &UdpSocket,
    buf: &mut [u8],
) -> io::Result<(usize, SocketAddr, Instant)> {
    use std::os::fd::AsRawFd;
    use std::time::Duration;

    let mut name: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr() as *mut libc::c_void,
        iov_len: buf.len(),
    };
    // u64 storage keeps the control buffer aligned for the headers.
    let mut control = [0u64; 16];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_name = &mut name as *mut _ as *mut libc::c_void;
    msg.msg_namelen = std::mem::size_of_val(&name) as libc::socklen_t;
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr() as *mut libc::c_void;
    msg.msg_controllen = std::mem::size_of_val(&control) as _;

    let len = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut msg, 0) };
    if len < 0 {
        return Err(io::Error::last_os_error());
    }
    let now = Instant::now();
    let mut at = now;

    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_TIMESTAMP {
                let stamp: libc::timeval =
                    std::ptr::read_unaligned(libc::CMSG_DATA(cmsg) as *const libc::timeval);
                let mut wall: libc::timeval = std::mem::zeroed();
                libc::gettimeofday(&mut wall, std::ptr::null_mut());
                // The stamp is wall-clock time: convert it to "how long ago".
                let ago_us = (wall.tv_sec as i64 - stamp.tv_sec as i64) * 1_000_000
                    + (wall.tv_usec as i64 - stamp.tv_usec as i64);
                if (0..1_000_000).contains(&ago_us) {
                    at = now
                        .checked_sub(Duration::from_micros(ago_us as u64))
                        .unwrap_or(now);
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }

    let addr = SocketAddr::from((
        Ipv4Addr::from(u32::from_be(name.sin_addr.s_addr)),
        u16::from_be(name.sin_port),
    ));
    Ok((len as usize, addr, at))
}

#[cfg(not(unix))]
pub fn recv_timestamped(
    socket: &UdpSocket,
    buf: &mut [u8],
) -> io::Result<(usize, SocketAddr, Instant)> {
    let (len, addr) = socket.recv_from(buf)?;
    Ok((len, addr, Instant::now()))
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

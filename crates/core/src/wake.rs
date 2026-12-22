//! Wakes a sleeping computer over the network. The hardware address comes
//! from the system, which knows it as long as the computer is connected.

use std::net::{Ipv4Addr, UdpSocket};

use anyhow::Result;

pub type Mac = [u8; 6];

/// The hardware address behind `ip`, if it is in the same network.
#[cfg(target_os = "linux")]
pub fn mac_of(ip: Ipv4Addr) -> Option<Mac> {
    find(&std::fs::read_to_string("/proc/net/arp").ok()?, ip)
}

#[cfg(windows)]
pub fn mac_of(ip: Ipv4Addr) -> Option<Mac> {
    use windows_sys::Win32::NetworkManagement::IpHelper::SendARP;
    let mut mac = [0u8; 8];
    let mut length = mac.len() as u32;
    let target = u32::from_ne_bytes(ip.octets());
    // SAFETY: `mac` offers as many bytes as `length` says.
    let error = unsafe { SendARP(target, 0, mac.as_mut_ptr().cast(), &mut length) };
    (error == 0 && length == 6).then(|| mac[..6].try_into().ok())?
}

#[cfg(any(target_os = "linux", test))]
fn find(table: &str, ip: Ipv4Addr) -> Option<Mac> {
    let ip = ip.to_string();
    let line = table
        .lines()
        .find(|l| l.split_whitespace().next() == Some(&ip))?;
    let mut mac = Mac::default();
    let mut parts = line.split_whitespace().nth(3)?.split(':');
    for byte in &mut mac {
        *byte = u8::from_str_radix(parts.next()?, 16).ok()?;
    }
    (mac != Mac::default()).then_some(mac)
}

fn packet(mac: Mac) -> Vec<u8> {
    [vec![0xff; 6], mac.repeat(16)].concat()
}

/// Sends the packet that network cards wait for. There is no answer.
pub fn wake(mac: Mac, last_seen: Ipv4Addr) -> Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    let [a, b, c, _] = last_seen.octets();
    // The first one leaves through one network card only, not always the
    // right one. The second one fits most home networks.
    for target in [Ipv4Addr::BROADCAST, Ipv4Addr::new(a, b, c, 255)] {
        socket.send_to(&packet(mac), (target, 9))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_of_linux_is_understood() {
        let table = "IP address       HW type     Flags       HW address            Mask     Device\n\
                     192.168.1.2      0x1         0x2         0a:1b:2c:3d:4e:5f     *        eth0\n\
                     192.168.1.3      0x1         0x0         00:00:00:00:00:00     *        eth0\n";
        let find = |last| find(table, Ipv4Addr::new(192, 168, 1, last));
        assert_eq!(find(2), Some([0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f]));
        assert_eq!(find(3), None);
        assert_eq!(find(4), None);
    }

    #[test]
    fn the_packet_repeats_the_address() {
        let packet = packet([1, 2, 3, 4, 5, 6]);
        assert_eq!(packet.len(), 102);
        assert_eq!(packet[..8], [255, 255, 255, 255, 255, 255, 1, 2]);
        assert_eq!(packet[96..], [1, 2, 3, 4, 5, 6]);
    }
}

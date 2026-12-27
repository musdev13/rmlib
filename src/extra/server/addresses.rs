//! Where friends can reach a server: the addresses of this computer in its local
//! network, and, only when asked, its address on the internet.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::Serialize;

use super::error::ServerError;
use super::properties::Address;
use super::store::Server;

/// Answers with the IP address of who asks, as plain text.
const PUBLIC_IP_SERVICE: &str = "https://api.ipify.org";
const PUBLIC_IP_TIME: Duration = Duration::from_secs(5);
/// It says nothing about the computer or the program.
const CLIENT_NAME: &str = "http-client";

/// An IPv4 address of this computer and the network adapter that has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct NetworkAddress {
    /// The name the system gives the adapter: `wlan0`, `ztabcdef12`, `Ethernet`.
    pub adapter: String,
    pub address: Ipv4Addr,
    /// The program whose virtual network it is, such as `ZeroTier`, told by the
    /// name of the adapter; `VPN` if it is one of no known program.
    pub vpn: Option<&'static str>,
}

/// The IPv4 addresses of this computer in every network that is up, without any
/// network traffic: first the one it reaches others from, those of VPNs last.
/// Without the ones of Docker and virtual machines, which nobody else is in.
pub fn network_addresses() -> Vec<NetworkAddress> {
    ordered(adapters(), route())
}

fn ordered(found: Vec<(String, Ipv4Addr)>, route: Option<Ipv4Addr>) -> Vec<NetworkAddress> {
    let mut found: Vec<NetworkAddress> = found
        .into_iter()
        .filter(|(adapter, address)| {
            !is_virtual(adapter)
                && !address.is_loopback()
                && !address.is_link_local()
                && !address.is_unspecified()
        })
        .map(|(adapter, address)| NetworkAddress {
            vpn: vpn(&adapter),
            adapter,
            address,
        })
        .collect();
    found.sort_by_key(|a| (a.vpn.is_some(), Some(a.address) != route, a.address));
    found.dedup_by_key(|a| a.address);
    found
}

/// The private ones of [`network_addresses`], in the same order.
pub fn lan_addresses() -> Vec<Ipv4Addr> {
    let found = network_addresses().into_iter().map(|a| a.address);
    found.filter(Ipv4Addr::is_private).collect()
}

/// The address that the computer reaches others from. Connecting a UDP socket sends
/// nothing: the system only chooses where from.
fn route() -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // An address for documentation, reached by the default route
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(_) => None,
    }
}

/// Networks that only this computer and its containers are in.
fn is_virtual(adapter: &str) -> bool {
    let adapter = adapter.to_lowercase();
    [
        "docker",
        "br-",
        "veth",
        "virbr",
        "vboxnet",
        "vmnet",
        "podman",
        // Windows; `vEthernet` is `veth` too
        "virtualbox",
        "vmware",
    ]
    .iter()
    .any(|start| adapter.starts_with(start))
}

fn vpn(adapter: &str) -> Option<&'static str> {
    let adapter = adapter.to_lowercase();
    [
        ("zerotier", "ZeroTier"),
        ("zt", "ZeroTier"),
        ("tailscale", "Tailscale"),
        ("hamachi", "Hamachi"),
        ("ham", "Hamachi"),
        ("radmin", "Radmin VPN"),
        ("wireguard", "WireGuard"),
        ("wg", "WireGuard"),
        ("tun", "VPN"),
        ("tap", "VPN"),
        ("ppp", "VPN"),
    ]
    .iter()
    .find(|(start, _)| adapter.starts_with(start))
    .map(|(_, name)| *name)
}

#[cfg(unix)]
fn adapters() -> Vec<(String, Ipv4Addr)> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: the list is only read and freed once
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut next = list;
    // SAFETY: a node of the list is valid until it is freed, and so are its name
    // and address; an address of the family `AF_INET` is a `sockaddr_in`
    while let Some(interface) = unsafe { next.as_ref() } {
        next = interface.ifa_next;
        let wanted = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_uint;
        if interface.ifa_flags & wanted != wanted
            || interface.ifa_addr.is_null()
            || i32::from(unsafe { (*interface.ifa_addr).sa_family }) != libc::AF_INET
        {
            continue;
        }
        let name = unsafe { std::ffi::CStr::from_ptr(interface.ifa_name) }.to_string_lossy();
        let address = unsafe { *interface.ifa_addr.cast::<libc::sockaddr_in>() };
        let address = Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes());
        found.push((name.into_owned(), address));
    }
    unsafe { libc::freeifaddrs(list) };
    found
}

#[cfg(windows)]
fn adapters() -> Vec<(String, Ipv4Addr)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    const FLAGS: u32 = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    // Of `u64` for the alignment of the entries; 16 KiB is what Microsoft advises
    let mut buffer = vec![0u64; 2048];
    let mut filled = false;
    // An adapter can appear between the answer that tells the size and the next call
    for _ in 0..4 {
        let mut size = (buffer.len() * 8) as u32;
        let list = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `size` is the size of the buffer in bytes
        let result = unsafe {
            GetAdaptersAddresses(AF_INET.into(), FLAGS, std::ptr::null(), list, &mut size)
        };
        match result {
            0 => {
                filled = true;
                break;
            }
            // ERROR_BUFFER_OVERFLOW: `size` is what it needs
            111 => buffer = vec![0; size as usize / 8 + 1],
            _ => break,
        }
    }
    let mut found = Vec::new();
    if !filled {
        return found;
    }
    let mut next = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: the system linked the entries inside the buffer, which outlives them;
    // names end with a zero, and only addresses of the family `AF_INET` were asked for
    while let Some(adapter) = unsafe { next.as_ref() } {
        next = adapter.Next;
        if adapter.OperStatus != IfOperStatusUp || adapter.FriendlyName.is_null() {
            continue;
        }
        let name = unsafe {
            let length = (0..)
                .take_while(|&i| *adapter.FriendlyName.add(i) != 0)
                .count();
            String::from_utf16_lossy(std::slice::from_raw_parts(adapter.FriendlyName, length))
        };
        let mut unicast = adapter.FirstUnicastAddress;
        while let Some(entry) = unsafe { unicast.as_ref() } {
            unicast = entry.Next;
            let socket = entry.Address.lpSockaddr;
            if socket.is_null() || unsafe { (*socket).sa_family } != AF_INET {
                continue;
            }
            let address = unsafe { (*socket.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr };
            found.push((name.clone(), Ipv4Addr::from(address.to_ne_bytes())));
        }
    }
    found
}

#[cfg(not(any(unix, windows)))]
fn adapters() -> Vec<(String, Ipv4Addr)> {
    route().map(|a| (String::new(), a)).into_iter().collect()
}

impl Server {
    /// [`network_addresses`] that this server listens on, each with its port: all of
    /// them, or the one of `server-ip`. Empty if only this computer can join.
    pub fn network_addresses(&self) -> Result<Vec<(NetworkAddress, SocketAddr)>, ServerError> {
        let properties = self.properties()?;
        let port = properties.port()?;
        let only = match properties.address() {
            Address::Localhost => return Ok(Vec::new()),
            Address::All => None,
            Address::Custom(address) => Some(address),
        };
        let mut found = network_addresses();
        found.retain(|a| {
            only.as_ref()
                .is_none_or(|only| *only == a.address.to_string())
        });
        let with_port = |a: NetworkAddress| {
            let address = SocketAddr::new(a.address.into(), port);
            (a, address)
        };
        Ok(found.into_iter().map(with_port).collect())
    }

    /// What players in the same network type to join, from `server-ip` and
    /// `server-port`. Empty if the server listens only on this computer, on a host
    /// name, or if the computer is in no network. Nothing is sent, and nothing tells
    /// whether a firewall lets them in.
    pub fn lan_addresses(&self) -> Result<Vec<SocketAddr>, ServerError> {
        let properties = self.properties()?;
        let port = properties.port()?;
        let addresses: Vec<IpAddr> = match properties.address() {
            Address::Localhost => Vec::new(),
            Address::All => lan_addresses().into_iter().map(IpAddr::V4).collect(),
            Address::Custom(address) => address
                .parse::<IpAddr>()
                .ok()
                .filter(|address| !address.is_loopback() && !address.is_unspecified())
                .into_iter()
                .collect(),
        };
        Ok(addresses
            .into_iter()
            .map(|address| SocketAddr::new(address, port))
            .collect())
    }
}

/// The address of this network on the internet, asked of `api.ipify.org`, which
/// thereby learns it. Call it only when the user asks for it. Blocks for at most 5
/// seconds; not for async code. Whether others can connect is not tested.
pub fn public_ip() -> Result<IpAddr, ServerError> {
    ask(PUBLIC_IP_SERVICE)
}

fn ask(url: &str) -> Result<IpAddr, ServerError> {
    let failed = |e: &dyn std::fmt::Display| ServerError::PublicIp(e.to_string());
    let response = reqwest::blocking::Client::builder()
        .user_agent(CLIENT_NAME)
        .timeout(PUBLIC_IP_TIME)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .and_then(|client| client.get(url).send())
        .map_err(|e| failed(&e))?;
    if !response.status().is_success() {
        return Err(failed(&response.status()));
    }
    let mut answer = String::new();
    // An address is at most 45 characters
    response
        .take(64)
        .read_to_string(&mut answer)
        .map_err(|e| failed(&e))?;
    answer
        .trim()
        .parse()
        .map_err(|_| failed(&"the answer is not an IP address"))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    /// Answers one request with `answer` and returns it.
    fn serve(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut stream = listener.accept().unwrap().0;
            let mut request = [0; 2048];
            let read = stream.read(&mut request).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        (url, handle)
    }

    #[test]
    fn public_ip_is_a_plain_request_with_a_checked_answer() {
        let (url, request) = serve("HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n203.0.113.7\n");
        assert_eq!(ask(&url).unwrap(), Ipv4Addr::new(203, 0, 113, 7));
        let request = request.join().unwrap();
        assert!(request.starts_with("GET / HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("user-agent: http-client\r\n"), "{request}");
        assert!(!request.contains("cookie"), "{request}");

        for answer in [
            "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n<html>",
            "HTTP/1.1 500 No\r\nContent-Length: 7\r\n\r\n1.2.3.4",
            "HTTP/1.1 302 Found\r\nLocation: http://192.0.2.1/\r\nContent-Length: 0\r\n\r\n",
        ] {
            let (url, request) = serve(answer);
            assert!(
                matches!(ask(&url), Err(ServerError::PublicIp(_))),
                "{answer}"
            );
            request.join().unwrap();
        }
    }

    #[test]
    fn public_ip_is_not_needed_for_lan_addresses() {
        assert!(lan_addresses().iter().all(Ipv4Addr::is_private));
        assert!(is_virtual("docker0") && !is_virtual("enp3s0"));
        assert!(is_virtual("vEthernet (WSL)") && !is_virtual("Ethernet"));
    }

    #[test]
    fn addresses_are_named_by_their_adapter_and_vpns_come_last() {
        let ip = |text: &str| text.parse::<Ipv4Addr>().unwrap();
        let found = [
            ("lo", "127.0.0.1"),
            ("ztabcdef12", "10.147.17.5"),
            ("docker0", "172.17.0.1"),
            ("enp3s0", "192.168.0.9"),
            ("wlan0", "192.168.0.105"),
            ("tailscale0", "100.101.102.103"),
            ("eth9", "169.254.3.4"),
        ];
        let found = found.map(|(name, address)| (name.to_string(), ip(address)));
        let found = ordered(found.to_vec(), Some(ip("192.168.0.105")));
        let shown: Vec<_> = found
            .iter()
            .map(|a| (a.adapter.as_str(), a.vpn, a.address.to_string()))
            .collect();
        assert_eq!(
            shown,
            [
                ("wlan0", None, "192.168.0.105".to_string()),
                ("enp3s0", None, "192.168.0.9".to_string()),
                ("ztabcdef12", Some("ZeroTier"), "10.147.17.5".to_string()),
                (
                    "tailscale0",
                    Some("Tailscale"),
                    "100.101.102.103".to_string()
                ),
            ]
        );
        assert_eq!(vpn("ZeroTier One [8056c2e21c000001]"), Some("ZeroTier"));
    }
}

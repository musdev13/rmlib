//! Where friends can reach a server: the addresses of this computer in its local
//! network, and, only when asked, its address on the internet.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use super::error::ServerError;
use super::properties::Address;
use super::store::Server;

/// Answers with the IP address of who asks, as plain text.
const PUBLIC_IP_SERVICE: &str = "https://api.ipify.org";
const PUBLIC_IP_TIME: Duration = Duration::from_secs(5);
/// It says nothing about the computer or the program.
const CLIENT_NAME: &str = "http-client";

/// The private IPv4 addresses of this computer, without any network traffic. On
/// Linux and macOS those of every network that is up, without the ones of Docker
/// and virtual machines; elsewhere only the one the computer reaches others from.
pub fn lan_addresses() -> Vec<Ipv4Addr> {
    let mut found = interfaces();
    found.retain(Ipv4Addr::is_private);
    found.sort();
    found.dedup();
    found
}

#[cfg(unix)]
fn interfaces() -> Vec<Ipv4Addr> {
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
        if interface.ifa_flags & wanted != wanted || interface.ifa_addr.is_null() {
            continue;
        }
        let name = unsafe { std::ffi::CStr::from_ptr(interface.ifa_name) }.to_string_lossy();
        if is_virtual(&name)
            || i32::from(unsafe { (*interface.ifa_addr).sa_family }) != libc::AF_INET
        {
            continue;
        }
        let address = unsafe { *interface.ifa_addr.cast::<libc::sockaddr_in>() };
        found.push(Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes()));
    }
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Networks that only this computer and its containers are in.
#[cfg(unix)]
fn is_virtual(name: &str) -> bool {
    [
        "docker", "br-", "veth", "virbr", "vboxnet", "vmnet", "podman",
    ]
    .iter()
    .any(|start| name.starts_with(start))
}

/// Connecting a UDP socket sends nothing: the system only chooses where from.
#[cfg(not(unix))]
fn interfaces() -> Vec<Ipv4Addr> {
    let route = || {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        // An address for documentation, reached by the default route
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        socket.local_addr()
    };
    match route().map(|address: SocketAddr| address.ip()) {
        Ok(IpAddr::V4(address)) => vec![address],
        _ => Vec::new(),
    }
}

impl Server {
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
        #[cfg(unix)]
        assert!(is_virtual("docker0") && !is_virtual("enp3s0"));
    }
}

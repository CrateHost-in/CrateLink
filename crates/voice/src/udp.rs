use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::UdpSocket;

use crate::error::VoiceError;

/// Discord IP discovery packet length (2 type + 2 len + 4 ssrc + 64 address + 2 port).
pub const IP_DISCOVERY_LEN: usize = 74;
const IP_DISCOVERY_REQUEST: u16 = 0x0001;
const IP_DISCOVERY_RESPONSE: u16 = 0x0002;
const IP_DISCOVERY_PAYLOAD_LEN: u16 = 70;
const IP_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(5);

/// Build a 74-byte Discord IP discovery request packet for `ssrc`.
pub fn build_ip_discovery_packet(ssrc: u32) -> [u8; IP_DISCOVERY_LEN] {
    let mut packet = [0u8; IP_DISCOVERY_LEN];
    packet[0..2].copy_from_slice(&IP_DISCOVERY_REQUEST.to_be_bytes());
    packet[2..4].copy_from_slice(&IP_DISCOVERY_PAYLOAD_LEN.to_be_bytes());
    packet[4..8].copy_from_slice(&ssrc.to_be_bytes());
    packet
}

/// Parse a 74-byte Discord IP discovery response into `(external_ip, external_port)`.
pub fn parse_ip_discovery_response(buf: &[u8]) -> Result<(String, u16), VoiceError> {
    if buf.len() < IP_DISCOVERY_LEN {
        return Err(VoiceError::IpDiscovery(format!(
            "response too short: {} bytes (expected {})",
            buf.len(),
            IP_DISCOVERY_LEN
        )));
    }

    let packet_type = u16::from_be_bytes([buf[0], buf[1]]);
    if packet_type != IP_DISCOVERY_RESPONSE {
        return Err(VoiceError::IpDiscovery(format!(
            "unexpected packet type: 0x{packet_type:04x}"
        )));
    }

    let ip_bytes = &buf[8..72];
    let nul_pos = ip_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(ip_bytes.len());
    let ip = std::str::from_utf8(&ip_bytes[..nul_pos])
        .map_err(|e| VoiceError::IpDiscovery(format!("invalid UTF-8 IP: {e}")))?
        .trim()
        .to_string();

    if ip.is_empty() {
        return Err(VoiceError::IpDiscovery("empty external IP".to_string()));
    }

    let port = u16::from_be_bytes([buf[72], buf[73]]);
    if port == 0 {
        return Err(VoiceError::IpDiscovery("external port was 0".to_string()));
    }

    Ok((ip, port))
}

/// Connected UDP transport for Discord voice RTP packets.
#[derive(Clone)]
pub struct VoiceUdpTransport {
    socket: Arc<UdpSocket>,
    remote: SocketAddr,
}

impl VoiceUdpTransport {
    /// Bind an ephemeral local UDP socket, connect to `ip:port`, and perform Discord IP discovery.
    pub async fn connect_and_discover(
        ip: &str,
        port: u16,
        ssrc: u32,
    ) -> Result<(Self, String, u16), VoiceError> {
        let remote: SocketAddr = format!("{ip}:{port}")
            .parse()
            .or_else(|_| {
                // Handle IPv6 literals if not bracketed
                ip.parse::<std::net::IpAddr>()
                    .map(|addr| SocketAddr::new(addr, port))
            })
            .map_err(|e| VoiceError::Udp(format!("invalid remote UDP address {ip}:{port}: {e}")))?;

        let bind_addr = if remote.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        };

        let socket = UdpSocket::bind(bind_addr)
            .await
            .map_err(|e| VoiceError::Udp(format!("UDP bind failed: {e}")))?;

        socket
            .connect(remote)
            .await
            .map_err(|e| VoiceError::Udp(format!("UDP connect to {remote} failed: {e}")))?;

        let request = build_ip_discovery_packet(ssrc);
        socket
            .send(&request)
            .await
            .map_err(|e| VoiceError::IpDiscovery(format!("send failed: {e}")))?;

        let mut resp = [0u8; IP_DISCOVERY_LEN];
        let recv_len = tokio::time::timeout(IP_DISCOVERY_TIMEOUT, socket.recv(&mut resp))
            .await
            .map_err(|_| VoiceError::IpDiscovery("timed out waiting for response".to_string()))?
            .map_err(|e| VoiceError::IpDiscovery(format!("recv failed: {e}")))?;

        let (external_ip, external_port) = parse_ip_discovery_response(&resp[..recv_len])?;

        Ok((
            Self {
                socket: Arc::new(socket),
                remote,
            },
            external_ip,
            external_port,
        ))
    }

    /// Send an encrypted RTP packet over the connected UDP socket.
    pub async fn send_packet(&self, packet: &[u8]) -> Result<usize, VoiceError> {
        self.socket
            .send(packet)
            .await
            .map_err(|e| VoiceError::Udp(format!("UDP send to {} failed: {e}", self.remote)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ip_discovery_roundtrip() {
        let req = build_ip_discovery_packet(0x12345678);
        assert_eq!(req[0..2], [0x00, 0x01]);
        assert_eq!(req[2..4], [0x00, 70]);
        assert_eq!(req[4..8], [0x12, 0x34, 0x56, 0x78]);

        let mut resp = [0u8; IP_DISCOVERY_LEN];
        resp[0..2].copy_from_slice(&IP_DISCOVERY_RESPONSE.to_be_bytes());
        resp[2..4].copy_from_slice(&70u16.to_be_bytes());
        resp[4..8].copy_from_slice(&0x12345678u32.to_be_bytes());
        let ip = b"203.0.113.42";
        resp[8..8 + ip.len()].copy_from_slice(ip);
        resp[72..74].copy_from_slice(&51820u16.to_be_bytes());

        let (parsed_ip, parsed_port) = parse_ip_discovery_response(&resp).unwrap();
        assert_eq!(parsed_ip, "203.0.113.42");
        assert_eq!(parsed_port, 51820);
    }
}

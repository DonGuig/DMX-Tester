//! Art-Net ArtDmx packets.

pub const PORT: u16 = 6454;
/// Highest 15-bit Port-Address (net 127, sub-net 15, universe 15).
pub const MAX_PORT_ADDRESS: u16 = 0x7fff;

const ID: &[u8; 8] = b"Art-Net\0";
const OP_DMX: u16 = 0x5000;
const PROTOCOL_VERSION: u16 = 14;
const HEADER_LEN: usize = 18;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtDmx {
    /// 1..=255, or 0 when the sender does not use sequencing.
    pub sequence: u8,
    pub physical: u8,
    /// 15-bit Port-Address: net (7 bits), sub-net (4 bits), universe (4 bits).
    pub port_address: u16,
    pub data: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("packet too short")]
    TooShort,
    #[error("not an Art-Net packet")]
    NotArtNet,
    #[error("not an ArtDmx packet (opcode {0:#06x})")]
    NotDmx(u16),
    #[error("malformed ArtDmx packet")]
    Malformed,
}

/// Splits a Port-Address into (net, sub-net, universe).
pub fn split_port_address(port_address: u16) -> (u8, u8, u8) {
    (
        ((port_address >> 8) & 0x7f) as u8,
        ((port_address >> 4) & 0x0f) as u8,
        (port_address & 0x0f) as u8,
    )
}

pub fn encode(p: &ArtDmx) -> Vec<u8> {
    // The data length must be even, between 2 and 512.
    let mut len = p.data.len().clamp(2, crate::UNIVERSE_SIZE);
    len += len % 2;
    let mut b = Vec::with_capacity(HEADER_LEN + len);
    b.extend_from_slice(ID);
    b.extend_from_slice(&OP_DMX.to_le_bytes());
    b.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
    b.push(p.sequence);
    b.push(p.physical);
    b.push(p.port_address as u8);
    b.push(((p.port_address >> 8) & 0x7f) as u8);
    b.extend_from_slice(&(len as u16).to_be_bytes());
    let copied = p.data.len().min(len);
    b.extend_from_slice(&p.data[..copied]);
    b.resize(HEADER_LEN + len, 0);
    b
}

pub fn decode(b: &[u8]) -> Result<ArtDmx, DecodeError> {
    if b.len() < 10 {
        return Err(DecodeError::TooShort);
    }
    if &b[0..8] != ID {
        return Err(DecodeError::NotArtNet);
    }
    let opcode = u16::from_le_bytes([b[8], b[9]]);
    if opcode != OP_DMX {
        return Err(DecodeError::NotDmx(opcode));
    }
    if b.len() < HEADER_LEN {
        return Err(DecodeError::TooShort);
    }
    let len = u16::from_be_bytes([b[16], b[17]]) as usize;
    if len == 0 || len > crate::UNIVERSE_SIZE || b.len() < HEADER_LEN + len {
        return Err(DecodeError::Malformed);
    }
    Ok(ArtDmx {
        sequence: b[12],
        physical: b[13],
        port_address: u16::from_le_bytes([b[14], b[15] & 0x7f]),
        data: b[HEADER_LEN..HEADER_LEN + len].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_spec() {
        let b = encode(&ArtDmx {
            sequence: 9,
            physical: 1,
            port_address: 0x1234,
            data: vec![255; 512],
        });
        assert_eq!(b.len(), 530);
        assert_eq!(&b[0..8], b"Art-Net\0");
        assert_eq!(&b[8..10], &[0x00, 0x50]);
        assert_eq!(&b[10..12], &[0, 14]);
        assert_eq!(b[12], 9);
        assert_eq!(b[14], 0x34); // SubUni
        assert_eq!(b[15], 0x12); // Net
        assert_eq!(&b[16..18], &[0x02, 0x00]);
    }

    #[test]
    fn round_trip_and_even_padding() {
        let p = ArtDmx {
            sequence: 1,
            physical: 0,
            port_address: 5,
            data: vec![1, 2, 3],
        };
        let decoded = decode(&encode(&p)).unwrap();
        assert_eq!(decoded.data, vec![1, 2, 3, 0]);
        assert_eq!(decoded.port_address, 5);
    }

    #[test]
    fn rejects_other_packets() {
        assert_eq!(decode(b"nope"), Err(DecodeError::TooShort));
        assert_eq!(decode(&[0; 30]), Err(DecodeError::NotArtNet));
        let mut poll = b"Art-Net\0".to_vec();
        poll.extend_from_slice(&[0x00, 0x20, 0, 14, 0, 0]);
        assert_eq!(decode(&poll), Err(DecodeError::NotDmx(0x2000)));
    }

    #[test]
    fn port_address_parts() {
        assert_eq!(split_port_address(0x1234), (0x12, 3, 4));
    }
}

//! sACN (ANSI E1.31) data packets.

use std::net::Ipv4Addr;

pub const PORT: u16 = 5568;
pub const DEFAULT_PRIORITY: u8 = 100;
pub const MAX_PRIORITY: u8 = 200;
pub const MAX_UNIVERSE: u16 = 63999;

const ACN_ID: &[u8; 12] = b"ASC-E1.17\0\0\0";
const VECTOR_ROOT_E131_DATA: u32 = 0x0000_0004;
const VECTOR_E131_DATA_PACKET: u32 = 0x0000_0002;
const VECTOR_DMP_SET_PROPERTY: u8 = 0x02;
const HEADER_LEN: usize = 126;

const OPT_PREVIEW: u8 = 0x80;
const OPT_TERMINATED: u8 = 0x40;
const OPT_FORCE_SYNC: u8 = 0x20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPacket {
    pub cid: [u8; 16],
    pub source_name: String,
    pub priority: u8,
    pub sync_address: u16,
    pub sequence: u8,
    pub preview: bool,
    pub terminated: bool,
    pub force_sync: bool,
    pub universe: u16,
    pub start_code: u8,
    pub slots: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("packet too short")]
    TooShort,
    #[error("not an ACN packet")]
    NotAcn,
    /// Valid E1.31 but not a data packet (synchronisation, discovery...).
    #[error("not an E1.31 data packet")]
    NotData,
    #[error("malformed E1.31 data packet")]
    Malformed,
}

/// Multicast group for a universe: 239.255.<hi>.<lo>.
pub fn multicast_addr(universe: u16) -> Ipv4Addr {
    Ipv4Addr::new(239, 255, (universe >> 8) as u8, universe as u8)
}

fn flags_and_length(len: usize) -> [u8; 2] {
    (0x7000 | (len as u16 & 0x0fff)).to_be_bytes()
}

pub fn encode(p: &DataPacket) -> Vec<u8> {
    let slots = &p.slots[..p.slots.len().min(crate::UNIVERSE_SIZE)];
    let total = HEADER_LEN + slots.len();
    let mut b = Vec::with_capacity(total);

    // Root layer
    b.extend_from_slice(&0x0010u16.to_be_bytes());
    b.extend_from_slice(&0x0000u16.to_be_bytes());
    b.extend_from_slice(ACN_ID);
    b.extend_from_slice(&flags_and_length(total - 16));
    b.extend_from_slice(&VECTOR_ROOT_E131_DATA.to_be_bytes());
    b.extend_from_slice(&p.cid);

    // Framing layer
    b.extend_from_slice(&flags_and_length(total - 38));
    b.extend_from_slice(&VECTOR_E131_DATA_PACKET.to_be_bytes());
    let mut name = [0u8; 64];
    let mut end = p.source_name.len().min(63);
    while !p.source_name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].copy_from_slice(&p.source_name.as_bytes()[..end]);
    b.extend_from_slice(&name);
    b.push(p.priority);
    b.extend_from_slice(&p.sync_address.to_be_bytes());
    b.push(p.sequence);
    let mut options = 0;
    if p.preview {
        options |= OPT_PREVIEW;
    }
    if p.terminated {
        options |= OPT_TERMINATED;
    }
    if p.force_sync {
        options |= OPT_FORCE_SYNC;
    }
    b.push(options);
    b.extend_from_slice(&p.universe.to_be_bytes());

    // DMP layer
    b.extend_from_slice(&flags_and_length(total - 115));
    b.push(VECTOR_DMP_SET_PROPERTY);
    b.push(0xa1);
    b.extend_from_slice(&0x0000u16.to_be_bytes());
    b.extend_from_slice(&0x0001u16.to_be_bytes());
    b.extend_from_slice(&(slots.len() as u16 + 1).to_be_bytes());
    b.push(p.start_code);
    b.extend_from_slice(slots);
    b
}

pub fn decode(b: &[u8]) -> Result<DataPacket, DecodeError> {
    if b.len() < 22 {
        return Err(DecodeError::TooShort);
    }
    if b[0..2] != [0x00, 0x10] || &b[4..16] != ACN_ID {
        return Err(DecodeError::NotAcn);
    }
    if u32::from_be_bytes([b[18], b[19], b[20], b[21]]) != VECTOR_ROOT_E131_DATA {
        return Err(DecodeError::NotData);
    }
    if b.len() < HEADER_LEN {
        return Err(DecodeError::TooShort);
    }
    if u32::from_be_bytes([b[40], b[41], b[42], b[43]]) != VECTOR_E131_DATA_PACKET {
        return Err(DecodeError::NotData);
    }
    if b[117] != VECTOR_DMP_SET_PROPERTY || b[118] != 0xa1 {
        return Err(DecodeError::Malformed);
    }
    let count = u16::from_be_bytes([b[123], b[124]]) as usize;
    if count == 0 || count > crate::UNIVERSE_SIZE + 1 || b.len() < 125 + count {
        return Err(DecodeError::Malformed);
    }

    let mut cid = [0u8; 16];
    cid.copy_from_slice(&b[22..38]);
    let name_bytes = &b[44..108];
    let name_len = name_bytes.iter().position(|&c| c == 0).unwrap_or(64);
    let options = b[112];

    Ok(DataPacket {
        cid,
        source_name: String::from_utf8_lossy(&name_bytes[..name_len]).into_owned(),
        priority: b[108],
        sync_address: u16::from_be_bytes([b[109], b[110]]),
        sequence: b[111],
        preview: options & OPT_PREVIEW != 0,
        terminated: options & OPT_TERMINATED != 0,
        force_sync: options & OPT_FORCE_SYNC != 0,
        universe: u16::from_be_bytes([b[113], b[114]]),
        start_code: b[125],
        slots: b[126..125 + count].to_vec(),
    })
}

pub fn cid_to_string(cid: &[u8; 16]) -> String {
    uuid::Uuid::from_bytes(*cid).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DataPacket {
        DataPacket {
            cid: [7; 16],
            source_name: "DMX-Tester".into(),
            priority: 100,
            sync_address: 0,
            sequence: 42,
            preview: false,
            terminated: false,
            force_sync: false,
            universe: 258,
            start_code: 0,
            slots: (0..512).map(|i| (i % 256) as u8).collect(),
        }
    }

    #[test]
    fn full_universe_layout_matches_spec() {
        let b = encode(&sample());
        assert_eq!(b.len(), 638);
        // Flags and lengths for a 512-slot packet, as given in E1.31.
        assert_eq!(&b[16..18], &[0x72, 0x6e]);
        assert_eq!(&b[38..40], &[0x72, 0x58]);
        assert_eq!(&b[115..117], &[0x72, 0x0b]);
        assert_eq!(&b[113..115], &[0x01, 0x02]);
        assert_eq!(&b[123..125], &[0x02, 0x01]);
        assert_eq!(b[111], 42);
        assert_eq!(b[126], 0);
        assert_eq!(b[127], 1);
    }

    #[test]
    fn round_trip() {
        let mut p = sample();
        p.preview = true;
        p.terminated = true;
        p.slots.truncate(24);
        assert_eq!(decode(&encode(&p)).unwrap(), p);
    }

    #[test]
    fn rejects_other_packets() {
        assert_eq!(decode(&[0; 10]), Err(DecodeError::TooShort));
        assert_eq!(decode(&[0; 200]), Err(DecodeError::NotAcn));
        let mut b = encode(&sample());
        b[21] = 8; // extended root vector (sync / discovery)
        assert_eq!(decode(&b), Err(DecodeError::NotData));
    }

    #[test]
    fn multicast_group() {
        assert_eq!(multicast_addr(1), Ipv4Addr::new(239, 255, 0, 1));
        assert_eq!(multicast_addr(258), Ipv4Addr::new(239, 255, 1, 2));
    }
}

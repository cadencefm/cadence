//! How a device says what it is. Any program may ask, and neither the question nor the answer is
//! something anyone played.

/// Asks every device on a port.
pub const REQUEST: [u8; 6] = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];

pub fn is_reply(bytes: &[u8]) -> bool {
    matches!(bytes, [0xF0, 0x7E, _, 0x06, 0x02, .., 0xF7])
}

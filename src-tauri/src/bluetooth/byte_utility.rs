/**
 * Checks if the bit on the given position is set.
 * Position is assumed to be rtl. Positions outside the value are never set.
 */
pub fn is_flag_set_u8(val: &u8, pos: u8) -> bool {
    1u8.checked_shl(u32::from(pos))
        .is_some_and(|mask| val & mask != 0)
}

/**
 * Checks if the bit on the given position is set.
 * Position is assumed to be rtl. Positions outside the value are never set.
 */
pub fn is_flag_set_u16(val: &u16, pos: u8) -> bool {
    1u16.checked_shl(u32::from(pos))
        .is_some_and(|mask| val & mask != 0)
}

/**
 * Checks if the bit on the given position is set.
 * Position is assumed to be rtl. Positions outside the value are never set.
 */
pub fn is_flag_set_u32(val: &u32, pos: u8) -> bool {
    1u32.checked_shl(u32::from(pos))
        .is_some_and(|mask| val & mask != 0)
}

pub fn get_as_u8(byte1_le: u8) -> u8 {
    u8::from_le_bytes([byte1_le])
}

pub fn get_as_u16(byte1_le: u8, byte2_le: u8) -> u16 {
    u16::from_le_bytes([byte1_le, byte2_le])
}

pub fn get_as_i16(byte1_le: u8, byte2_le: u8) -> i16 {
    i16::from_le_bytes([byte1_le, byte2_le])
}

/**
 * Assembles a 24-bit little-endian value (e.g. FTMS Total Distance) into a u32.
 */
pub fn get_as_u24(byte1_le: u8, byte2_le: u8, byte3_le: u8) -> u32 {
    u32::from_le_bytes([byte1_le, byte2_le, byte3_le, 0])
}

/**
 * Reads little-endian values front to back. Every read is bounds-checked and returns None
 * once the data runs out, so a short notification never panics.
 */
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(data: &'a [u8]) -> ByteReader<'a> {
        ByteReader { data, pos: 0 }
    }

    /**
     * Number of bytes read so far.
     */
    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn u8(&mut self) -> Option<u8> {
        let [b0] = self.take::<1>()?;
        Some(get_as_u8(b0))
    }

    pub fn u16(&mut self) -> Option<u16> {
        let [b0, b1] = self.take::<2>()?;
        Some(get_as_u16(b0, b1))
    }

    pub fn i16(&mut self) -> Option<i16> {
        let [b0, b1] = self.take::<2>()?;
        Some(get_as_i16(b0, b1))
    }

    pub fn u24(&mut self) -> Option<u32> {
        let [b0, b1, b2] = self.take::<3>()?;
        Some(get_as_u24(b0, b1, b2))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take::<4>()?))
    }

    /**
     * The bytes that haven't been read yet.
     */
    pub fn rest(&mut self) -> &'a [u8] {
        let rest = self.data.get(self.pos..).unwrap_or_default();
        self.pos = self.data.len();
        rest
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.pos.checked_add(N)?;
        let bytes = <[u8; N]>::try_from(self.data.get(self.pos..end)?).ok()?;
        self.pos = end;
        Some(bytes)
    }
}

pub fn convert_to_bytes_u16(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

pub fn convert_to_bytes_i16(value: i16) -> [u8; 2] {
    value.to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_bit_7_is_not_bit_0() {
        assert!(is_flag_set_u8(&0x80, 7));
        assert!(!is_flag_set_u8(&0x80, 0));
        assert!(!is_flag_set_u8(&0x01, 7));
    }

    #[test]
    fn flag_out_of_range_is_not_set() {
        assert!(!is_flag_set_u8(&0xFF, 8));
        assert!(!is_flag_set_u16(&0xFFFF, 16));
    }

    #[test]
    fn flag_u32_reads_upper_bytes() {
        assert!(is_flag_set_u32(&0x0001_0000, 16));
        assert!(!is_flag_set_u32(&0x0001_0000, 0));
        assert!(!is_flag_set_u32(&u32::MAX, 32));
    }

    #[test]
    fn flag_u16_reads_second_byte() {
        let flags = u16::from_le_bytes([0x00, 0x02]);
        assert!(is_flag_set_u16(&flags, 9));
        assert!(!is_flag_set_u16(&flags, 1));
    }

    #[test]
    fn u24_is_little_endian() {
        assert_eq!(get_as_u24(0x01, 0x02, 0x03), 0x0003_0201);
        assert_eq!(get_as_u24(0xE8, 0x03, 0x00), 1000);
    }

    #[test]
    fn reader_reads_in_order_and_stops_at_the_end() {
        let mut reader = ByteReader::new(&[0x01, 0x34, 0x12, 0xFF, 0xFF, 0x0A]);

        assert_eq!(reader.u8(), Some(0x01));
        assert_eq!(reader.u16(), Some(0x1234));
        assert_eq!(reader.i16(), Some(-1));
        assert_eq!(reader.position(), 5);
        assert_eq!(reader.u16(), None);
        // A failed read doesn't consume anything.
        assert_eq!(reader.u8(), Some(0x0A));
        assert_eq!(reader.u8(), None);
    }

    #[test]
    fn reader_reads_u32_little_endian() {
        let mut reader = ByteReader::new(&[0x01, 0x02, 0x03, 0x04, 0x05]);

        assert_eq!(reader.u32(), Some(0x0403_0201));
        assert_eq!(reader.u32(), None);
    }

    #[test]
    fn reader_rest_returns_unread_bytes() {
        let mut reader = ByteReader::new(&[0x01, 0x02, 0x03]);
        reader.u8();

        assert_eq!(reader.rest(), &[0x02, 0x03]);
        assert_eq!(reader.rest(), &[] as &[u8]);
    }
}

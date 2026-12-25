const PROFILE: u32 = 66;
const PROMISES: u32 = 0xc0;
const REACH: u32 = 15;

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    count: usize,
}

impl Bits {
    fn put(mut self, value: u32, width: u32) -> Self {
        for place in (0..width).rev() {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if let Some(last) = self.bytes.last_mut() {
                *last |= ((value >> place & 1) as u8) << (7 - self.count % 8);
            }
            self.count += 1;
        }
        self
    }

    fn number(self, value: u32) -> Self {
        let width = 32 - (value + 1).leading_zeros();
        self.put(0, width - 1).put(value + 1, width)
    }

    fn numbers<const N: usize>(self, values: [u32; N]) -> Self {
        values.into_iter().fold(self, Self::number)
    }

    fn ended(self) -> Self {
        let left = 7 - self.count as u32 % 8;
        self.put(1, 1).put(0, left)
    }

    fn sealed(self) -> Header {
        let mut bytes = vec![0, 0, 0, 1];
        let (mut zeros, mut added) = (0, 0);
        for byte in self.bytes {
            if zeros == 2 && byte <= 3 {
                bytes.push(3);
                (zeros, added) = (0, added + 1);
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            bytes.push(byte);
        }
        Header { bytes, bits: (32 + self.count + added * 8) as u32 }
    }
}

pub struct Header {
    pub bytes: Vec<u8>,
    pub bits: u32,
}

pub struct Shape {
    pub level: u8,
    pub blocks: (u32, u32),
    pub cropped: (u32, u32),
    pub pace: u32,
}

pub fn sequence(shape: &Shape) -> Header {
    let Shape { level, blocks: (across, down), cropped: (right, bottom), pace } = *shape;
    let bits = Bits::default().put(0x67, 8).put(PROFILE, 8).put(PROMISES, 8).put(level.into(), 8);
    let bits = bits.numbers([0, 12, 2, 1]).put(0, 1).numbers([across - 1, down - 1]).put(0b11, 2);
    let bits = match (right, bottom) {
        (0, 0) => bits.put(0, 1),
        _ => bits.put(1, 1).numbers([0, right, 0, bottom]),
    };
    let bits = bits.put(0b1_0000, 5).put(1, 1).put(1, 32).put(pace * 2, 32).put(0, 1);
    bits.put(0b000, 3).put(0b11, 2).numbers([0, 0, REACH, REACH, 0, 1]).ended().sealed()
}

pub fn picture() -> Header {
    let bits = Bits::default().put(0x68, 8).numbers([0, 0]).put(0, 2).numbers([0, 0, 0]).put(0, 3);
    bits.numbers([0, 0, 0]).put(0b100, 3).ended().sealed()
}

pub fn slice(whole: Option<u16>, number: u32) -> Header {
    let bits = Bits::default().put(if whole.is_some() { 0x65 } else { 0x61 }, 8);
    let bits = bits.numbers([0, if whole.is_some() { 7 } else { 5 }, 0]).put(number, 16);
    let bits = match whole {
        Some(which) => bits.number(which.into()).put(0, 2),
        None => bits.put(0, 3),
    };
    bits.numbers([0, 0, 0, 0]).sealed()
}

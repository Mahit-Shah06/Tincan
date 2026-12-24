use iroh::EndpointId;
use sha2::{Digest, Sha256};

const ROUNDS: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Safety(pub [u8; 32]);

impl Safety {
    pub fn numbers(&self) -> [String; 6] {
        std::array::from_fn(|n| {
            let part: [u8; 5] = self.0[n * 5..n * 5 + 5].try_into().expect("five bytes");
            let number = part.iter().fold(0_u64, |number, byte| (number << 8) | u64::from(*byte));
            format!("{:05}", number % 100_000)
        })
    }
}

pub fn safety(one: EndpointId, other: EndpointId) -> Safety {
    let (first, second) = if one.as_bytes() < other.as_bytes() { (one, other) } else { (other, one) };
    let mut code: [u8; 32] = Sha256::new()
        .chain_update(b"tincan safety 1")
        .chain_update(first.as_bytes())
        .chain_update(second.as_bytes())
        .finalize()
        .into();
    for _ in 0..ROUNDS {
        code = Sha256::new()
            .chain_update(code)
            .chain_update(first.as_bytes())
            .chain_update(second.as_bytes())
            .finalize()
            .into();
    }
    Safety(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn both_sides_see_the_same_and_others_do_not() {
        let [asha, ben, mallory] = [1, 2, 3].map(|n| SecretKey::from_bytes(&[n; 32]).public());
        assert_eq!(safety(asha, ben), safety(ben, asha));
        assert_ne!(safety(asha, ben), safety(asha, mallory));
        assert!(safety(asha, ben).numbers().iter().all(|part| part.len() == 5));
    }
}

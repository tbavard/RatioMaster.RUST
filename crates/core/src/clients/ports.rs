//! Picks a listening port the way a client does, from ranges such as "10000-45099,45111-65535".

use rand::{Rng, RngExt};

const ANY_MIN: u16 = 1025;
const ANY_MAX: u16 = 65534;

pub fn pick<R: Rng + ?Sized>(ranges: &str, random: &mut R) -> u16 {
    let parsed = parse(ranges);
    if parsed.is_empty() {
        return random.random_range(ANY_MIN..=ANY_MAX);
    }
    let total: u32 = parsed.iter().map(|(min, max)| u32::from(max - min) + 1).sum();
    let mut index = random.random_range(0..total);
    for &(min, max) in &parsed {
        let size = u32::from(max - min) + 1;
        if index < size {
            return min + u16::try_from(index).unwrap_or(0);
        }
        index -= size;
    }
    parsed[parsed.len() - 1].1
}

#[must_use]
pub fn contains(ranges: &str, port: i64) -> bool {
    let parsed = parse(ranges);
    if parsed.is_empty() {
        return (i64::from(ANY_MIN)..=i64::from(ANY_MAX)).contains(&port);
    }
    parsed
        .iter()
        .any(|&(min, max)| port >= i64::from(min) && port <= i64::from(max))
}

fn number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<i32>().ok().and_then(|v| u32::try_from(v).ok())
}

fn parse(ranges: &str) -> Vec<(u16, u16)> {
    let mut parsed = Vec::new();
    for part in ranges.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let mut bounds = part.splitn(2, '-').map(str::trim);
        let first = bounds.next().unwrap_or("");
        let second = bounds.next().unwrap_or(first);
        if let (Some(min), Some(max)) = (number(first), number(second))
            && (1..=65535).contains(&min)
            && max >= min
            && max <= 65535
        {
            parsed.push((u16::try_from(min).unwrap_or(0), u16::try_from(max).unwrap_or(0)));
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    #[test]
    fn picks_inside_the_ranges() {
        let mut rng = StdRng::seed_from_u64(1);
        for _ in 0..500 {
            let port = pick("10000-10002, 20000-20001", &mut rng);
            assert!(
                (10000..=10002).contains(&port) || (20000..=20001).contains(&port),
                "{port}"
            );
        }
    }

    #[test]
    fn invalid_ranges_fall_back_to_any_port() {
        let mut rng = StdRng::seed_from_u64(2);
        for ranges in ["", "nonsense", "70000-80000"] {
            for _ in 0..100 {
                assert!((1025..=65534).contains(&pick(ranges, &mut rng)));
            }
        }
    }

    #[test]
    fn contains_follows_the_ranges() {
        assert!(contains("10000-45099,45111-65535", 45111));
        assert!(!contains("10000-45099,45111-65535", 45100));
        assert!(contains("", 51413));
        assert!(contains("6881", 6881));
    }
}

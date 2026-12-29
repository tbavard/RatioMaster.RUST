//! Invariant formatting that matches what the .NET version displayed.

use std::time::Duration;

const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];

/// Formats a byte count as "960 KiB", "1.50 KiB" or "12.0 MiB" (base 1024, three significant figures).
#[must_use]
pub fn byte_size(bytes: i64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes.max(0) as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let decimals = if unit == 0 || value >= 100.0 {
        0
    } else if value >= 10.0 {
        1
    } else {
        2
    };
    format!("{} {}", fixed(value, decimals), UNITS[unit])
}

/// Formats with a fixed number of decimals, rounding half away from zero like .NET custom formats.
#[must_use]
pub fn fixed(value: f64, decimals: u32) -> String {
    let scale = 10f64.powi(i32::try_from(decimals).unwrap_or(0));
    let rounded = (value * scale).round() / scale;
    format!("{rounded:.prec$}", prec = decimals as usize)
}

/// Formats like the .NET "0.#" custom format: one optional decimal.
#[must_use]
pub fn one_optional_decimal(value: f64) -> String {
    let text = fixed(value, 1);
    text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
}

/// Rounds like .NET `Math.Round(value, 2)`: ties go to the even digit.
#[must_use]
pub fn round2_even(value: f64) -> f64 {
    (value * 100.0).round_ties_even() / 100.0
}

/// Formats a duration as "mm:ss", or "h:mm:ss" from one hour on.
#[must_use]
pub fn duration(duration: Duration) -> String {
    duration_seconds(i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
}

#[must_use]
pub fn duration_seconds(seconds: i64) -> String {
    let total = seconds.max(0);
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total % 3600 / 60, total % 60)
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case(0, "0 B")]
    #[case(1023, "1023 B")]
    #[case(1024, "1.00 KiB")]
    #[case(1536, "1.50 KiB")]
    #[case(15360, "15.0 KiB")]
    #[case(983_040, "960 KiB")]
    #[case(670_720, "655 KiB")]
    #[case(5 * 1024 * 1024, "5.00 MiB")]
    #[case(12_610_000, "12.0 MiB")]
    #[case(3 * 1024 * 1024 * 1024, "3.00 GiB")]
    #[case(-5, "0 B")]
    fn formats_byte_sizes(#[case] bytes: i64, #[case] expected: &str) {
        assert_eq!(byte_size(bytes), expected);
    }

    #[rstest]
    #[case(0, "00:00")]
    #[case(59, "00:59")]
    #[case(61, "01:01")]
    #[case(3599, "59:59")]
    #[case(3661, "1:01:01")]
    #[case(-5, "00:00")]
    fn formats_durations(#[case] seconds: i64, #[case] expected: &str) {
        assert_eq!(duration_seconds(seconds), expected);
    }

    #[test]
    fn rounds_half_away_from_zero_when_formatting() {
        assert_eq!(fixed(0.125, 2), "0.13");
        assert_eq!(fixed(2.5, 0), "3");
    }

    #[test]
    fn rounds_half_to_even_like_math_round() {
        assert!((round2_even(0.125) - 0.12).abs() < 1e-12);
        assert!((round2_even(0.375) - 0.38).abs() < 1e-12);
    }

    #[test]
    fn one_optional_decimal_drops_a_zero() {
        assert_eq!(one_optional_decimal(63.1), "63.1");
        assert_eq!(one_optional_decimal(100.0), "100");
        assert_eq!(one_optional_decimal(25.04), "25");
    }
}

//! Summarising repeated time measurements for the timing log.

use std::time::Duration;

/// Formats a duration in milliseconds, which is the unit of all our targets.
pub fn milliseconds(duration: Duration) -> String {
    format!("{:.1} ms", duration.as_secs_f64() * 1000.0)
}

/// Describes repeated measurements by their median and range.
///
/// The median is used because one run interrupted by a virus scanner would
/// distort an average.  Returns `None` if there are no measurements.
pub fn summary(samples: &[Duration]) -> Option<String> {
    let mut sorted = samples.to_vec();
    sorted.sort();
    let (first, last) = (sorted.first()?, sorted.last()?);
    Some(format!(
        "median {} (fastest {}, slowest {}, {} runs)",
        milliseconds(sorted[sorted.len() / 2]),
        milliseconds(*first),
        milliseconds(*last),
        sorted.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_reports_median_and_range() {
        let samples = [30, 10, 500].map(Duration::from_millis);
        assert_eq!(
            summary(&samples).unwrap(),
            "median 30.0 ms (fastest 10.0 ms, slowest 500.0 ms, 3 runs)"
        );
        assert_eq!(summary(&[]), None);
    }
}

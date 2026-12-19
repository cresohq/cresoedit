//! Ratios, budgets and the reference workloads of `tests/protocol_perf.rs`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// What a recorded budget allows above the ratio of the run that recorded it.
const HEADROOM: f64 = 3.0;

/// Where the budgets live, next to the render-count baseline.
pub(crate) fn budget_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../creso-ui/perf-budgets.json")
}

pub(crate) fn update_requested() -> bool {
    std::env::var_os("CRESO_PERF_UPDATE").is_some_and(|value| value == "1")
}

/// The `percent`th percentile (nearest rank) of `samples`, which are sorted in place.
pub(crate) fn percentile(samples: &mut [Duration], percent: usize) -> Duration {
    samples.sort_unstable();
    let rank = (samples.len() * percent).div_ceil(100).max(1);
    samples
        .get(rank - 1)
        .or_else(|| samples.last())
        .copied()
        .unwrap_or_default()
}

/// The lowest `percent`th percentile of several rounds of samples.
///
/// Scheduler and frequency hiccups on a busy machine come in bursts of consecutive samples, so
/// one burst inflates the tail of the round it falls into. A slower code path raises every round,
/// and the best round still shows it.
pub(crate) fn best_percentile(rounds: &mut [Vec<Duration>], percent: usize) -> Duration {
    rounds
        .iter_mut()
        .filter(|round| !round.is_empty())
        .map(|round| percentile(round, percent))
        .min()
        .unwrap_or_default()
}

/// Median time to serialize and parse a 4 MiB JSON string, a fixed workload that scales with
/// the machine's speed and does not involve the extensions.
pub(crate) fn json_reference() -> Duration {
    let text = "line \"quoted\"\t\u{e9}\n".repeat(4 * 1024 * 1024 / 16);
    let mut samples = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let json = serde_json::to_string(&text).unwrap_or_default();
        let back: String = serde_json::from_str(&json).unwrap_or_default();
        std::hint::black_box(back);
        samples.push(start.elapsed());
    }
    percentile(&mut samples, 50)
}

/// The recorded limits: ratios to the reference of their kind.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Budgets {
    /// Latency measurements, as a ratio to the round trip to a trivial extension.
    pub(crate) latency: BTreeMap<String, f64>,
    /// Throughput measurements, as a ratio to the in-process JSON reference.
    pub(crate) throughput: BTreeMap<String, f64>,
}

impl Budgets {
    pub(crate) fn read(path: &std::path::Path) -> Result<Self, Box<dyn std::error::Error>> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error} (record with --update)", path.display()))?;
        Ok(serde_json::from_str(&text)?)
    }

    pub(crate) fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self).map(|json| json + "\n")
    }
}

/// The ratios of one run.
#[derive(Debug)]
pub(crate) struct Report {
    floor: Duration,
    reference: Duration,
    latency: BTreeMap<String, (Duration, f64)>,
    throughput: BTreeMap<String, (Duration, f64)>,
}

fn ratio(time: Duration, base: Duration) -> f64 {
    time.as_secs_f64() / base.as_secs_f64().max(f64::EPSILON)
}

fn round(value: f64) -> f64 {
    (value * 100.0).ceil() / 100.0
}

impl Report {
    pub(crate) const fn new(floor: Duration, reference: Duration) -> Self {
        Self {
            floor,
            reference,
            latency: BTreeMap::new(),
            throughput: BTreeMap::new(),
        }
    }

    pub(crate) fn latency(&mut self, name: &str, time: Duration) {
        let value = ratio(time, self.floor);
        self.latency.insert(name.into(), (time, value));
    }

    pub(crate) fn throughput(&mut self, name: &str, time: Duration) {
        let value = ratio(time, self.reference);
        self.throughput.insert(name.into(), (time, value));
    }

    pub(crate) fn table(&self) -> String {
        let mut text = format!(
            "protocol floor {:.3} ms, JSON reference {:.1} ms\n",
            self.floor.as_secs_f64() * 1e3,
            self.reference.as_secs_f64() * 1e3
        );
        for (name, (time, value)) in self.latency.iter().chain(&self.throughput) {
            let _ = writeln!(
                text,
                "  {name:<24} {:>10.3} ms  ratio {value:.2}",
                time.as_secs_f64() * 1e3
            );
        }
        text
    }

    /// The ratios of this run with headroom, to record as budgets.
    pub(crate) fn budgets(&self) -> Budgets {
        let limits = |map: &BTreeMap<String, (Duration, f64)>| {
            map.iter()
                .map(|(name, (_, value))| (name.clone(), round(value * HEADROOM)))
                .collect()
        };
        Budgets {
            latency: limits(&self.latency),
            throughput: limits(&self.throughput),
        }
    }

    /// Every measurement above its budget, or without one.
    pub(crate) fn check(&self, budgets: &Budgets) -> Vec<String> {
        let mut failures = Vec::new();
        for (kind, measured, limits) in [
            ("latency", &self.latency, &budgets.latency),
            ("throughput", &self.throughput, &budgets.throughput),
        ] {
            for (name, (_, value)) in measured {
                match limits.get(name) {
                    None => failures.push(format!("{kind} {name} has no budget")),
                    Some(limit) if value > limit => failures.push(format!(
                        "{kind} {name}: ratio {value:.2} exceeds the budget {limit:.2}"
                    )),
                    Some(_) => {}
                }
            }
            for name in limits.keys().filter(|name| !measured.contains_key(*name)) {
                failures.push(format!("budget {name} was not measured"));
            }
        }
        failures
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(values: &[u64]) -> Vec<Duration> {
        values.iter().copied().map(Duration::from_millis).collect()
    }

    #[test]
    fn percentile_uses_the_nearest_rank() {
        let mut samples = ms(&[5, 1, 4, 2, 3]);
        assert_eq!(percentile(&mut samples, 50), Duration::from_millis(3));
        assert_eq!(percentile(&mut samples, 95), Duration::from_millis(5));
        assert_eq!(percentile(&mut [], 95), Duration::ZERO);
    }

    #[test]
    fn a_burst_in_one_round_does_not_set_the_tail() {
        let mut steady: Vec<u64> = vec![1; 20];
        let mut burst = steady.clone();
        burst.iter_mut().take(4).for_each(|sample| *sample = 50);
        steady.push(2);
        let mut rounds = vec![ms(&burst), ms(&steady), Vec::new()];
        assert_eq!(best_percentile(&mut rounds, 95), Duration::from_millis(1));
    }

    #[test]
    fn a_slower_path_shows_in_every_round() {
        let mut rounds = vec![ms(&[9; 20]), ms(&[10; 20])];
        assert_eq!(best_percentile(&mut rounds, 95), Duration::from_millis(9));
        assert_eq!(best_percentile(&mut [], 95), Duration::ZERO);
    }
}

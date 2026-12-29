use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Sample {
    pub timestamp: u64,
    pub metrics: BTreeMap<String, f64>,
}

pub fn write_snapshot(dir: &Path, snapshot: &Value, sample: &Sample) -> io::Result<()> {
    let tmp = dir.join("snapshot.tmp");
    let mut file = File::create(&tmp)?;
    serde_json::to_writer(&mut file, snapshot)?;
    file.sync_data()?;
    fs::rename(tmp, dir.join("snapshot.json"))?;
    let day = sample.timestamp / 86400;
    let mut history = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("history-{day}.jsonl")))?;
    let mut row = serde_json::to_vec(sample)?;
    row.push(b'\n');
    if history.metadata()?.len().saturating_add(row.len() as u64) <= 64 * 1024 * 1024 {
        history.write_all(&row)?;
    }
    Ok(())
}

pub fn prune(dir: &Path, day: u64, retention_days: u64) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let old = name
            .to_str()
            .and_then(|s| s.strip_prefix("history-"))
            .and_then(|s| s.strip_suffix(".jsonl"))
            .and_then(|s| s.parse::<u64>().ok());
        if old.is_some_and(|d| d.saturating_add(retention_days) <= day)
            && entry.file_type()?.is_file()
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct Bucket {
    sum: f64,
    count: u64,
    low: f64,
    high: f64,
    peak: u64,
}

impl Bucket {
    fn record(&mut self, time: u64, value: f64) {
        if self.count == 0 || value < self.low {
            self.low = value;
        }
        if self.count == 0 || value > self.high || (value == self.high && time < self.peak) {
            self.high = value;
            self.peak = time;
        }
        self.sum += value;
        self.count += 1;
    }
}

pub fn query(
    dir: &Path,
    start: u64,
    end: u64,
    sampling_seconds: u64,
    detail: bool,
) -> io::Result<Value> {
    let step = (end - start).div_ceil(180).max(sampling_seconds).max(5);
    let mut buckets: BTreeMap<u64, BTreeMap<String, Bucket>> = BTreeMap::new();
    for day in start / 86400..=end / 86400 {
        let file = match File::open(dir.join(format!("history-{day}.jsonl"))) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for line in BufReader::new(file).lines() {
            let Ok(line) = line else { continue };
            let Ok(sample) = serde_json::from_str::<Sample>(&line) else {
                continue;
            };
            if sample.timestamp < start || sample.timestamp > end {
                continue;
            }
            let bucket = start + (sample.timestamp - start) / step * step;
            let values = buckets.entry(bucket).or_default();
            for (key, value) in sample.metrics {
                if value.is_finite() {
                    values
                        .entry(key)
                        .or_default()
                        .record(sample.timestamp, value);
                }
            }
        }
    }
    let mut series: BTreeMap<String, Vec<(u64, f64)>> = BTreeMap::new();
    // Details match series by position. Keep the existing API and payload size for other clients.
    let mut stats: BTreeMap<String, Vec<(f64, f64, u64, u64)>> = BTreeMap::new();
    for (time, values) in buckets {
        for (key, bucket) in values {
            if detail {
                stats.entry(key.clone()).or_default().push((
                    bucket.low,
                    bucket.high,
                    bucket.peak,
                    bucket.count,
                ));
            }
            series
                .entry(key)
                .or_default()
                .push((time, bucket.sum / bucket.count as f64));
        }
    }
    let mut result = serde_json::json!({"start":start,"end":end,"step":step,"series":series});
    if detail {
        result["stats"] = serde_json::to_value(stats)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn peaks_across_midnight_and_missing_buckets() {
        let dir = std::env::temp_dir().join(format!("hm-peaks-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (timestamp, value) in [(86395, -2.), (86405, 91.), (86400, 91.), (87400, -3.)] {
            write_snapshot(
                &dir,
                &Value::Null,
                &Sample {
                    timestamp,
                    metrics: BTreeMap::from([("test".into(), value)]),
                },
            )
            .unwrap();
        }
        let result = query(&dir, 86390, 86390 + 86400, 5, true).unwrap();
        assert_eq!(
            result["series"]["test"],
            serde_json::json!([[86390, 60.], [87350, -3.]])
        );
        assert_eq!(
            result["stats"]["test"],
            serde_json::json!([[-2., 91., 86400, 3], [-3., -3., 87400, 1]])
        );
        let zoom = query(&dir, 86400, 86460, 5, true).unwrap();
        assert_eq!(
            zoom["stats"]["test"],
            serde_json::json!([[91., 91., 86400, 1], [91., 91., 86405, 1]])
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_aggregates_and_filters() {
        let dir =
            std::env::temp_dir().join(format!("home-monitor-history-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let time = 200000;
        for (timestamp, number) in [(time - 1200, 100.), (time - 10, 4.), (time - 9, 8.)] {
            let sample = Sample {
                timestamp,
                metrics: BTreeMap::from([("cpu".into(), number)]),
            };
            write_snapshot(&dir, &serde_json::json!({}), &sample).unwrap();
        }
        let result = query(&dir, time - 900, time, 5, false).unwrap();
        assert_eq!(result["series"]["cpu"].as_array().unwrap().len(), 1);
        assert_eq!(result["series"]["cpu"][0][1].as_f64(), Some(6.));
        assert!(result.get("stats").is_none());
        let details = query(&dir, time - 900, time, 5, true).unwrap();
        assert_eq!(details["series"], result["series"]);
        assert_eq!(
            details["stats"]["cpu"],
            serde_json::json!([[4., 8., time - 9, 2]])
        );
        let old = dir.join("history-1.jsonl");
        fs::write(&old, "old").unwrap();
        let current = dir.join("history-100.jsonl");
        File::create(&current)
            .unwrap()
            .set_len(64 * 1024 * 1024)
            .unwrap();
        write_snapshot(
            &dir,
            &serde_json::json!({}),
            &Sample {
                timestamp: 100 * 86400,
                metrics: BTreeMap::new(),
            },
        )
        .unwrap();
        assert_eq!(fs::metadata(&current).unwrap().len(), 64 * 1024 * 1024);
        prune(&dir, 100, 2).unwrap();
        assert!(!old.exists());
        assert!(current.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}

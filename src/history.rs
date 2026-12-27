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

pub fn retention_days() -> u64 {
    std::env::var("HOME_MONITOR_HISTORY_DAYS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2u64)
        .clamp(2, 30)
}

pub fn prune(dir: &Path, day: u64) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let old = name
            .to_str()
            .and_then(|s| s.strip_prefix("history-"))
            .and_then(|s| s.strip_suffix(".jsonl"))
            .and_then(|s| s.parse::<u64>().ok());
        if old.is_some_and(|d| d.saturating_add(retention_days()) <= day)
            && entry.file_type()?.is_file()
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

pub fn query(dir: &Path, minutes: u64, now: u64) -> io::Result<Value> {
    let end = now;
    let start = end.saturating_sub(minutes * 60);
    let step = (minutes * 60 / 180).max(5);
    let mut buckets: BTreeMap<u64, BTreeMap<String, (f64, u64)>> = BTreeMap::new();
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
                    let entry = values.entry(key).or_default();
                    entry.0 += value;
                    entry.1 += 1;
                }
            }
        }
    }
    let mut series: BTreeMap<String, Vec<(u64, f64)>> = BTreeMap::new();
    for (time, values) in buckets {
        for (key, (sum, count)) in values {
            series
                .entry(key)
                .or_default()
                .push((time, sum / count as f64));
        }
    }
    Ok(serde_json::json!({"start":start,"end":end,"step":step,"series":series}))
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let result = query(&dir, 15, time).unwrap();
        assert_eq!(result["series"]["cpu"].as_array().unwrap().len(), 1);
        assert_eq!(result["series"]["cpu"][0][1].as_f64(), Some(6.));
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
        prune(&dir, 100).unwrap();
        assert!(!old.exists());
        assert!(current.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}

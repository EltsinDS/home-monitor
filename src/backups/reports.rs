//! Optional reports from external replication workers. Never read credentials or call cloud APIs.
use super::Archive;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet, fs::OpenOptions, io::Read, os::unix::fs::OpenOptionsExt, path::Path,
};

const SUPPORTED: [&str; 6] = ["yandex", "google-drive", "s3", "sftp", "webdav", "dropbox"];
const MAX_BYTES: u64 = 128 * 1024;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    version: u32,
    checked: u64,
    success: Option<u64>,
    failed: bool,
    verified: Vec<String>,
}

fn read(path: &Path, now: u64) -> Option<Report> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let r: Report = serde_json::from_slice(&bytes).ok()?;
    if r.version != 1
        || r.checked == 0
        || r.checked > now
        || r.success.is_some_and(|s| s == 0 || s > r.checked)
        || (!r.failed && (r.success != Some(r.checked) || r.verified.is_empty()))
        || r.verified.len() > 1024
        || r.verified.iter().any(|id| {
            id.len() != 64
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        })
    {
        return None;
    }
    Some(r)
}

fn archive_id(value: &str) -> String {
    use std::fmt::Write;
    let mut id = String::with_capacity(64);
    for byte in Sha256::digest(value.as_bytes()) {
        let _ = write!(id, "{byte:02x}");
    }
    id
}

fn summarize(provider: &str, report: Option<Report>, now: u64, local: &[Archive]) -> Value {
    let Some(report) = report else {
        return json!({"provider":provider,"state":"unavailable"});
    };
    let verified: HashSet<_> = report.verified.into_iter().collect();
    let matched = local
        .iter()
        .filter(|a| {
            let id = archive_id(&format!("{}/{}", a.root, a.name));
            verified.contains(&id)
        })
        .count();
    let pending = local.len() - matched;
    let state = if now.saturating_sub(report.checked) > 7200 {
        "stale"
    } else if report.failed {
        "failed"
    } else if local.is_empty() {
        "unavailable"
    } else if pending > 0 {
        "pending"
    } else {
        "verified"
    };
    json!({"provider":provider,"state":state,"checked":report.checked,"success":report.success,
        "verified":matched,"pending":pending})
}

pub(super) fn collect(local: &[Archive], now: u64) -> Vec<Value> {
    let enabled = std::env::var("HOME_MONITOR_BACKUP_REPORTS").unwrap_or_default();
    let dir = Path::new("/run/home-monitor-cloud");
    SUPPORTED
        .into_iter()
        .filter(|id| enabled.split(',').any(|s| s.trim() == *id))
        .map(|id| summarize(id, read(&dir.join(format!("{id}.json")), now), now, local))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coverage_requires_matching_archive_ids() {
        let mut a = Archive {
            root: "a".into(),
            name: "file".into(),
            timestamp: 1,
            size: 2,
        };
        let report = |failed| {
            Some(Report {
                version: 1,
                checked: 100,
                success: Some(100),
                failed,
                verified: vec![archive_id("a/file")],
            })
        };
        let status = |r, at, a: &Archive| summarize("s3", r, at, std::slice::from_ref(a));
        assert_eq!(status(None, 110, &a)["state"], "unavailable");
        assert_eq!(status(report(false), 110, &a)["state"], "verified");
        assert_eq!(status(report(true), 110, &a)["state"], "failed");
        assert_eq!(status(report(false), 7301, &a)["state"], "stale");
        a.name = "new".into();
        let data = status(report(false), 110, &a);
        assert_eq!(data["state"], "pending");
        assert_eq!(data["pending"], 1);
        assert!(!data.to_string().contains("file"));
    }
    #[test]
    fn reject_invalid_reports_and_symlinks() {
        use std::{fs, os::unix::fs::symlink};
        let dir =
            std::env::temp_dir().join(format!("hm-cloud-{}-{}", std::process::id(), crate::now()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("sample.json");
        let mut report = json!({"version":1,"checked":10,"failed":true,"verified":[]});
        fs::write(&path, report.to_string()).unwrap();
        assert!(read(&path, 11).is_some());
        assert!(read(&path, 9).is_none());
        symlink(&path, dir.join("link")).unwrap();
        assert!(read(&dir.join("link"), 11).is_none());
        report["token"] = json!("omit");
        fs::write(&path, report.to_string()).unwrap();
        assert!(read(&path, 11).is_none());
        fs::write(&path, vec![0; MAX_BYTES as usize + 1]).unwrap();
        assert!(read(&path, 11).is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}

//! Telegram-only presentation. Keep webhook events and stored history stable.
use super::{Event, retry};
use serde_json::Value;

pub(super) fn include_names() -> bool {
    std::env::var("HOME_MONITOR_TELEGRAM_UNITS").as_deref() == Ok("true")
}

pub(super) fn failed_units(snapshot: &Value) -> Vec<String> {
    snapshot["services"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["active"] == "failed")
        .filter_map(|s| s["unit"].as_str())
        .filter(|name| crate::config::valid_service(name))
        .take(3)
        .map(str::to_owned)
        .collect()
}

fn label(metric: &str, ru: bool) -> (String, &'static str) {
    let pick = |en, local| if ru { local } else { en };
    let (name, unit) = match metric {
        "cpu.temperature" => (pick("CPU temperature", "Температура процессора"), " °C"),
        "cpu.usage" => (pick("CPU usage", "Загрузка процессора"), "%"),
        "memory.usage" => (pick("Memory usage", "Занято памяти"), "%"),
        "services.failed" => (pick("Failed services", "Служб с ошибкой"), ""),
        "collector.stale" => (pick("Stale metrics", "Метрики устарели"), ""),
        _ => {
            for (prefix, suffix, title, unit) in [
                (
                    "filesystem.",
                    ".usage",
                    pick("Disk usage", "Занято на диске"),
                    "%",
                ),
                (
                    "disk.",
                    ".temperature",
                    pick("Disk temperature", "Температура диска"),
                    " °C",
                ),
                (
                    "gpu.",
                    ".temperature",
                    pick("GPU temperature", "Температура видеокарты"),
                    " °C",
                ),
                (
                    "fan.",
                    ".rpm",
                    pick("Fan speed", "Вентилятор"),
                    pick(" RPM", " об/мин"),
                ),
            ] {
                if let Some(id) = metric
                    .strip_prefix(prefix)
                    .and_then(|v| v.strip_suffix(suffix))
                {
                    return (format!("{title} {id}"), unit);
                }
            }
            return (metric.to_owned(), "");
        }
    };
    (name.to_owned(), unit)
}

fn line(event: &Event, ru: bool, names: bool) -> String {
    let pick = |en, local| if ru { local } else { en };
    let state = if event.active {
        pick("🔴 Alert", "🔴 Тревога")
    } else {
        pick("✅ Recovered", "✅ Восстановлено")
    };
    let (name, unit) = label(&event.metric, ru);
    if event.metric == "collector.stale" {
        return format!(
            "{state} · {}",
            if event.value == 0. {
                pick("Metrics are up to date", "Метрики снова обновляются")
            } else {
                &name
            }
        );
    }
    if !event.active && event.metric == "services.failed" && event.value == 0. {
        let mut text = pick("✅ No failed services", "✅ Служб с ошибками больше нет").to_owned();
        if names && !event.units.is_empty() {
            text.push_str(&format!(
                "\n{} — {}",
                pick("Previously failed", "Ранее с ошибкой"),
                event.units.join(", ")
            ));
        }
        return text;
    }
    let mut text = format!(
        "{state} · {name} — {}{unit} ({} {}{unit})",
        event.value,
        pick("threshold", "порог"),
        event.threshold
    );
    if names && event.metric == "services.failed" && !event.units.is_empty() {
        let title = pick("At alert onset", "При срабатывании");
        text.push_str(&format!("\n{title} — {}", event.units.join(", ")));
    }
    text
}

pub(super) fn render(host: &str, events: &[Event], ru: bool, names: bool) -> String {
    let mut text = format!(
        "Home Monitor — {}",
        host.chars().take(128).collect::<String>()
    );
    for e in events.iter().take(retry::BATCH) {
        let detail = line(e, ru, names);
        if text.encode_utf16().count() + detail.encode_utf16().count() > 4000 {
            text.push_str("\n…");
            break;
        }
        text.push('\n');
        text.push_str(&detail);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Event {
        Event {
            timestamp: 10,
            rule: "services".into(),
            metric: "services.failed".into(),
            value: 1.,
            threshold: 1.,
            active: true,
            units: vec!["demo.service".into()],
        }
    }
    #[test]
    fn only_list_safe_failed_units() {
        let snapshot = json!({"services":[
            {"unit":"other.service","active":"active"},
            {"unit":"bad\nname.service","active":"failed"},
            {"unit":"demo.service","description":"private","active":"failed"},
            {"unit":"two.service","active":"failed"},
            {"unit":"three.service","active":"failed"},
            {"unit":"four.service","active":"failed"}]});
        assert_eq!(
            failed_units(&snapshot),
            ["demo.service", "two.service", "three.service"]
        );
        assert!(failed_units(&Value::Null).is_empty());
    }
    #[test]
    fn messages_are_scoped_and_human_readable() {
        let mut e = sample();
        assert!(!line(&e, false, false).contains("demo"));
        assert!(line(&e, true, true).contains("Служб с ошибкой — 1"));
        assert!(line(&e, true, true).contains("demo.service"));
        assert!(!serde_json::to_string(&e).unwrap().contains("demo"));
        e.active = false;
        e.value = 0.;
        assert!(line(&e, true, true).contains("✅ Служб с ошибками больше нет"));
        assert!(line(&e, false, true).contains("Previously failed"));
        e.metric = "cpu.temperature".into();
        assert!(line(&e, true, true).contains("0 °C"));
        assert!(!line(&e, true, true).contains("demo"));
    }
    #[test]
    fn batch_is_bounded() {
        let mut e = sample();
        e.metric = "🔋".repeat(220);
        assert!(
            render("demo", &vec![e; 15], true, false)
                .encode_utf16()
                .count()
                <= 4096
        );
    }
}

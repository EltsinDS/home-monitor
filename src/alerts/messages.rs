//! Human-readable notifications. Keep webhook events and stored history stable.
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

fn clean(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect()
}

fn clock(at: u64) -> String {
    format!("{:02}:{:02} UTC", at / 3600 % 24, at / 60 % 60)
}

fn number(value: f64) -> String {
    if value.fract() == 0. {
        value.to_string()
    } else {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    }
}

fn line(event: &Event, ru: bool, names: bool) -> String {
    let pick = |en, local| if ru { local } else { en };
    let state = if event.active {
        pick("🔴 Alert", "🔴 Тревога")
    } else {
        pick("✅ Recovered", "✅ Восстановлено")
    };
    let (name, unit) = label(&clean(&event.metric), ru);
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
        let mut text = format!(
            "{state} · {}",
            pick("No failed services", "Служб с ошибками больше нет")
        );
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
        number(event.value),
        pick("threshold", "порог"),
        number(event.threshold)
    );
    if names && event.metric == "services.failed" && !event.units.is_empty() {
        let title = pick("Affected services", "Службы при срабатывании");
        text.push_str(&format!("\n{title} — {}", event.units.join(", ")));
    }
    text
}

pub(super) fn render(host: &str, events: &[Event], ru: bool, names: bool, limit: usize) -> String {
    let mut text = format!("Home Monitor · {}", clean(host));
    if events.is_empty() {
        let title = if ru {
            "Тест · Канал уведомлений работает"
        } else {
            "Test · Notifications are working"
        };
        return format!("{text}\n🔔 {title}\n{}", clock(crate::now()));
    }
    for (i, e) in events.iter().enumerate() {
        let detail = format!("\n\n{}\n{}", line(e, ru, names), clock(e.timestamp));
        if i >= retry::BATCH
            || text.encode_utf16().count() + detail.encode_utf16().count() > limit - 32
        {
            let count = events.len() - i;
            text.push_str(&if ru {
                format!("\n… ещё {count}")
            } else {
                format!("\n… {count} more")
            });
            break;
        }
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
        assert!(line(&e, true, true).contains("✅ Восстановлено · Служб с ошибками больше нет"));
        assert!(line(&e, false, true).contains("Previously failed"));
        e.metric = "cpu.temperature".into();
        assert!(line(&e, true, true).contains("0 °C"));
        assert!(!line(&e, true, true).contains("demo"));
    }
    #[test]
    fn stable_card_contract() {
        let mut e = sample();
        e.timestamp = 86400 + 3720;
        assert_eq!(
            render("demo\n", &[e.clone()], true, true, 4000),
            "Home Monitor · demo\n\n🔴 Тревога · Служб с ошибкой — 1 (порог 1)\nСлужбы при срабатывании — demo.service\n01:02 UTC"
        );
        assert!(render("demo", &[], false, false, 1900).contains("🔔 Test"));
        assert!(!render("demo", &[e.clone()], true, false, 1900).contains("demo.service"));
        e.metric = "memory.usage".into();
        e.value = 92.12345;
        assert!(render("demo", &[e], false, false, 1900).contains("92.12%"));
    }
    #[test]
    fn batch_is_bounded() {
        let mut e = sample();
        e.metric = "🔋".repeat(220);
        assert!(
            render("demo", &vec![e; 15], true, false, 4000)
                .encode_utf16()
                .count()
                <= 4096
        );
    }
}

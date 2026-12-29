//! A retry references active state only. It never contains a token, chat or message body.
use super::{Event, Stored};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const BACKOFF: [u64; 3] = [10, 30, 90];
const MAX_AGE: u64 = 600;
const CAPACITY: usize = 256;
pub(super) const BATCH: usize = 15;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Retry {
    since: u64,
    due: u64,
    attempt: usize,
}

impl Stored {
    pub(super) fn schedule(
        &mut self,
        events: &[Event],
        attempt: usize,
        at: u64,
        minimum_delay: u64,
    ) {
        let Some(delay) = BACKOFF.get(attempt) else {
            return;
        };
        let due = at.saturating_add(minimum_delay.max(*delay));
        for event in events.iter().take(BATCH).filter(|e| e.active) {
            let key = format!("{}|{}", event.rule, event.metric);
            let Some(active) = self.active.get(&key) else {
                continue;
            };
            if self.retries.len() >= CAPACITY || due > active.since.saturating_add(MAX_AGE) {
                continue;
            }
            self.retries.entry(key).or_insert(Retry {
                since: active.since,
                due,
                attempt: attempt + 1,
            });
        }
    }

    pub(super) fn trim_retries(&mut self, at: u64) {
        self.retries.retain(|key, retry| {
            self.settings.enabled
                && self.settings.telegram.enabled
                && (1..=BACKOFF.len()).contains(&retry.attempt)
                && retry.since <= at
                && at.saturating_sub(retry.since) <= MAX_AGE
                && self
                    .active
                    .get(key)
                    .is_some_and(|active| active.since == retry.since)
        });
    }

    // Only retry readings observed on this tick. Group by attempt so each alert
    // keeps its own retry budget even when several metrics share a message.
    pub(super) fn take_due(&mut self, at: u64, observed: &HashSet<String>) -> (Vec<Event>, usize) {
        let due = |key: &String, r: &Retry| {
            r.due <= at
                && observed.contains(key)
                && self
                    .active
                    .get(key)
                    .is_some_and(|a| a.recovering_since.is_none())
        };
        let Some(attempt) = self
            .retries
            .iter()
            .filter(|(k, r)| due(k, r))
            .min_by_key(|(_, r)| r.due)
            .map(|(_, r)| r.attempt)
        else {
            return (vec![], 0);
        };
        let mut events = Vec::new();
        self.retries.retain(|key, retry| {
            if events.len() == BATCH || retry.attempt != attempt || !due(key, retry) {
                return true;
            }
            let Some(active) = self.active.get(key) else {
                return false;
            };
            let Some(rule) = self
                .settings
                .rules
                .iter()
                .find(|r| r.enabled && r.id == active.rule)
            else {
                return false;
            };
            events.push(Event {
                units: active.units.clone(),
                timestamp: at,
                rule: active.rule.clone(),
                metric: active.metric.clone(),
                value: active.value,
                threshold: rule.threshold,
                active: true,
            });
            false
        });
        (events, attempt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{Rule, TelegramFailure, evaluate, telegram_response};
    use axum::http::StatusCode;
    use serde_json::json;

    fn alarm() -> (Stored, Vec<Event>, HashSet<String>) {
        let mut data = Stored::default();
        data.settings.telegram.enabled = true;
        data.settings.rules = vec![Rule {
            id: "hot".into(),
            metric: "cpu".into(),
            enabled: true,
            below: false,
            threshold: 80.,
            duration_seconds: 0,
            hysteresis: 3.,
        }];
        let (events, seen) = evaluate(
            &mut data,
            &json!({"timestamp":100,"metrics":{"cpu":90}}),
            100,
        );
        assert_eq!(events.len(), 1);
        (data, events, seen)
    }

    #[test]
    fn only_temporary_failures_are_retryable() {
        for code in [400, 401, 403, 404] {
            assert_eq!(
                telegram_response(StatusCode::from_u16(code).unwrap(), json!({"ok":false})),
                Err(TelegramFailure::Failed)
            );
        }
        assert_eq!(
            telegram_response(StatusCode::OK, json!({"ok":false})),
            Err(TelegramFailure::Failed)
        );
        assert_eq!(
            telegram_response(StatusCode::BAD_GATEWAY, json!(null)),
            Err(TelegramFailure::Retry(0))
        );
        for code in [StatusCode::TOO_MANY_REQUESTS, StatusCode::OK] {
            assert_eq!(
                telegram_response(
                    code,
                    json!({"ok":false,"error_code":429,"parameters":{"retry_after":45}})
                ),
                Err(TelegramFailure::Retry(45))
            );
        }
    }

    #[test]
    fn restart_preserves_backoff_and_retries_never_append_to_history() {
        let (mut data, events, seen) = alarm();
        data.schedule(&events, 0, 100, 45);
        data.schedule(&events, 0, 100, 0);
        data = serde_json::from_slice(&serde_json::to_vec(&data).unwrap()).unwrap();
        for (attempt, at) in [(1, 145), (2, 175), (3, 265)] {
            assert!(data.take_due(at - 1, &seen).0.is_empty());
            let (batch, n) = data.take_due(at, &seen);
            assert_eq!(batch.len(), 1);
            assert_eq!(n, attempt);
            assert!(data.take_due(at, &seen).0.is_empty());
            data.schedule(&batch, n, at, 0);
        }
        assert!(data.retries.is_empty());
        assert_eq!(data.events.len(), 1);
        assert!(
            serde_json::to_value(&data)
                .unwrap()
                .get("retries")
                .is_none()
        );
    }

    #[test]
    fn stale_readings_are_skipped_and_recovery_cancels_the_notice() {
        let (mut data, events, _) = alarm();
        data.schedule(&events, 0, 100, 0);
        let (_, seen) = evaluate(
            &mut data,
            &json!({"timestamp":100,"metrics":{"cpu":90}}),
            150,
        );
        assert!(data.take_due(150, &seen).0.is_empty());
        let (recovered, seen) = evaluate(
            &mut data,
            &json!({"timestamp":151,"metrics":{"cpu":50}}),
            151,
        );
        data.trim_retries(151);
        data.schedule(&recovered, 0, 151, 0);
        assert!(data.take_due(200, &seen).0.is_empty());
        assert!(data.retries.is_empty());
    }

    #[test]
    fn use_fresh_value_and_expire_old_or_disabled_alerts() {
        let (mut data, events, seen) = alarm();
        data.schedule(&events, 0, 100, u64::MAX);
        assert!(data.retries.is_empty());
        data.schedule(&events, 0, 100, 0);
        let mut copy = data.clone();
        let (_, latest) = evaluate(
            &mut copy,
            &json!({"timestamp":110,"metrics":{"cpu":85}}),
            110,
        );
        assert_eq!(copy.take_due(110, &latest).0[0].value, 85.);
        let mut disabled = data.clone();
        disabled.settings.telegram.enabled = false;
        disabled.trim_retries(110);
        assert!(disabled.retries.is_empty());
        data.trim_retries(701);
        assert!(data.take_due(701, &seen).0.is_empty());
        assert!(data.retries.is_empty());
    }

    #[test]
    fn one_retry_batch_cannot_exceed_the_message_limit() {
        let (mut data, events, mut seen) = alarm();
        let mut batch = Vec::new();
        for i in 0..300 {
            let mut active = data.active["hot|cpu"].clone();
            let mut event = events[0].clone();
            event.metric = format!("cpu{i}");
            active.metric = event.metric.clone();
            let key = format!("hot|cpu{i}");
            seen.insert(key.clone());
            data.active.insert(key, active);
            batch.push(event);
        }
        for chunk in batch.chunks(BATCH) {
            data.schedule(chunk, 0, 100, 0);
        }
        assert_eq!(data.retries.len(), CAPACITY);
        assert_eq!(data.take_due(110, &seen).0.len(), BATCH);
        assert_eq!(data.retries.len(), CAPACITY - BATCH);
    }
}

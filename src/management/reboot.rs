//! Optional, broker-local reboot countdown. Restarting control discards pending intent.
use super::{Auth, Reply, process};
use crate::config::Config;
use serde_json::json;
use std::sync::Arc;
use tokio::{
    sync::Mutex,
    time::{Duration, Instant, sleep_until},
};

const DELAY: Duration = Duration::from_secs(60);

pub(crate) fn enabled(config: &Config) -> bool {
    config.access.required
        && config.access.secure_cookie
        && config.management.control_socket.is_some()
        && std::env::var("HOME_MONITOR_REBOOT").as_deref() == Ok("true")
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Waiting(Instant, tokio::task::AbortHandle),
    Submitted,
    Failed,
}

impl State {
    fn status(&self) -> Reply {
        let (status, seconds) = match self {
            Self::Idle => ("idle", 0),
            Self::Waiting(deadline, _) => (
                "waiting",
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs_f64()
                    .ceil() as u64,
            ),
            Self::Submitted => ("submitted", 0),
            Self::Failed => ("failed", 0),
        };
        Reply::success(json!({"status":status,"seconds":seconds}))
    }

    fn cancel(&mut self) -> Reply {
        match self {
            Self::Waiting(deadline, task) if *deadline > Instant::now() => {
                task.abort();
                *self = Self::Idle;
                eprintln!("Home Monitor reboot cancelled");
                self.status()
            }
            _ => Reply::error("rebootNotPending"),
        }
    }

    fn claim(&mut self, deadline: Instant) -> bool {
        if matches!(self, Self::Waiting(expected, _) if *expected == deadline && Instant::now() >= deadline)
        {
            *self = Self::Submitted;
            true
        } else {
            false
        }
    }
}

pub(super) struct Reboot {
    auth: Arc<Auth>,
    state: Arc<Mutex<State>>,
}

impl Reboot {
    pub(super) fn from_config(
        config: &Config,
    ) -> Result<Option<Self>, Box<dyn std::error::Error + Send + Sync>> {
        if !enabled(config) {
            return Ok(None);
        }
        Ok(Some(Self {
            auth: Auth::load(&config.access)?,
            state: Default::default(),
        }))
    }

    pub(super) async fn status(&self) -> Reply {
        self.state.lock().await.status()
    }
    pub(super) async fn cancel(&self) -> Reply {
        self.state.lock().await.cancel()
    }

    pub(super) async fn schedule(&self, key: &str) -> Reply {
        if !self.auth.confirm_owner(key, None) {
            return Reply::error("invalidKey");
        }
        schedule(&self.state, DELAY, || async {
            process(
                "/usr/bin/systemctl",
                &["--no-block", "--no-ask-password", "reboot"],
                10,
            )
            .await
            .is_ok()
        })
        .await
    }
}

async fn schedule<F, Fut>(state: &Arc<Mutex<State>>, delay: Duration, execute: F) -> Reply
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = bool> + Send,
{
    let mut current = state.lock().await;
    if matches!(*current, State::Waiting(..) | State::Submitted) {
        return Reply::error("busy");
    }
    let deadline = Instant::now() + delay;
    let shared = state.clone();
    let task = tokio::spawn(async move {
        sleep_until(deadline).await;
        if !shared.lock().await.claim(deadline) {
            return;
        }
        eprintln!("Home Monitor submitting reboot to systemd");
        if !execute().await {
            eprintln!("Home Monitor reboot request failed");
            *shared.lock().await = State::Failed;
        }
    });
    *current = State::Waiting(deadline, task.abort_handle());
    eprintln!("Home Monitor reboot scheduled");
    current.status()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::time::sleep;

    #[tokio::test]
    async fn cancellation_and_duplicate_requests() {
        let state = Arc::new(Mutex::new(State::Idle));
        let never = || async { panic!("cancelled action executed") };
        let reply = schedule(&state, DELAY, never).await;
        assert!(reply.ok);
        assert_eq!(reply.data["seconds"], 60);
        assert!(!schedule(&state, DELAY, never).await.ok);
        assert!(state.lock().await.cancel().ok);
        assert!(!state.lock().await.cancel().ok);
        assert_eq!(state.lock().await.status().data["status"], "idle");
    }

    #[tokio::test]
    async fn executor_called_once_and_failure_reported() {
        let state = Arc::new(Mutex::new(State::Idle));
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let reply = schedule(&state, Duration::ZERO, move || async move {
            calls.fetch_add(1, Ordering::SeqCst);
            false
        })
        .await;
        assert!(reply.ok);
        assert!(!state.lock().await.cancel().ok);
        for _ in 0..100 {
            if matches!(*state.lock().await, State::Failed) {
                break;
            }
            sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(state.lock().await.status().data["status"], "failed");
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}

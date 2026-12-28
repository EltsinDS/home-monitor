mod agent;
mod alerts;
mod auth;
mod backups;
mod config;
mod files;
mod history;
mod ipc;
mod management;
mod settings;
mod state_file;
mod terminal;
mod web;

use std::{
    env,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn data_dir() -> PathBuf {
    env::var_os("HOME_MONITOR_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/home-monitor"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match env::args().nth(1).as_deref() {
        Some("agent") => agent::run(data_dir(), config::Config::load()?).await,
        Some("web") | None => web::run(data_dir(), config::Config::load()?).await,
        Some("control") => management::run(config::Config::load()?).await,
        Some("terminal") => terminal::run(config::Config::load()?),
        Some("check-config") => {
            let config = config::Config::load()?;
            auth::Auth::load(&config.access)?;
            println!("Configuration valid");
            Ok(())
        }
        Some("--version") => {
            println!("home-monitor {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err("Usage: home-monitor [agent|web|control|terminal|check-config|--version]".into()),
    }
}

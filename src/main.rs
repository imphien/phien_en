use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use phien_en::app::build_app_multiuser;
use phien_en::auth::AuthManager;

/// Loads KEY=VALUE pairs from `.env` if present (does not overwrite existing shell env vars).
fn load_dotenv(path: &str) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || std::env::var_os(key).is_some() {
            continue;
        }
        let mut val = val.trim();
        if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            val = &val[1..val.len() - 1];
        }
        if !val.is_empty() {
            std::env::set_var(key, val);
        }
    }
}

#[tokio::main]
async fn main() {
    load_dotenv(".env");

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info")),
        )
        .init();

    let data_dir = std::env::var("DATA_DIR").unwrap_or_else(|_| "data".to_string());
    let auth_manager = Arc::new(AuthManager::open(&data_dir));
    let app = build_app_multiuser(auth_manager);

    let host: IpAddr = std::env::var("HOST")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(IpAddr::from([0, 0, 0, 0]));
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let addr = SocketAddr::from((host, port));

    let listener = TcpListener::bind(addr)
        .await
        .expect("không thể bind cổng server");

    tracing::info!("phien_en đang chạy tại http://{addr} (DATA_DIR: {data_dir})");
    axum::serve(listener, app)
        .await
        .expect("lỗi khi chạy server Axum");
}

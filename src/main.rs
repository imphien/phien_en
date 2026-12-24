use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use phien_en::app::build_app_full;
use phien_en::cache::memory::InMemoryCache;
use phien_en::listening::store::ListeningStore;
use phien_en::speaking::store::SpeakingStore;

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

    let data_path = std::env::var("VOCAB_DATA_PATH")
        .unwrap_or_else(|_| "data/vocab_state.json".to_string());
    let listening_path = std::env::var("LISTENING_DATA_PATH")
        .unwrap_or_else(|_| "data/listening_lessons.json".to_string());
    let speaking_path = std::env::var("SPEAKING_DATA_PATH")
        .unwrap_or_else(|_| "data/speaking_sessions.json".to_string());

    let cache = Arc::new(InMemoryCache::open_or_seed(&data_path));
    let listening_store = Arc::new(ListeningStore::open_or_seed(&listening_path));
    let speaking_store = Arc::new(SpeakingStore::open_or_create(&speaking_path));
    let app = build_app_full(cache, listening_store, speaking_store);

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr)
        .await
        .expect("không thể bind cổng server");

    tracing::info!("phien_en đang chạy tại http://{addr} (JSON store: {data_path})");
    axum::serve(listener, app)
        .await
        .expect("lỗi khi chạy server Axum");
}

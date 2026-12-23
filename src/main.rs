use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use phien_en::app::build_app;
use phien_en::cache::memory::InMemoryCache;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,tower_http=info")),
        )
        .init();

    let cache = Arc::new(InMemoryCache::with_seed_data());
    let app = build_app(cache);

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr)
        .await
        .expect("không thể bind cổng server");

    tracing::info!("phien_en đang chạy tại http://{addr} (In-Memory Cache mode)");
    axum::serve(listener, app)
        .await
        .expect("lỗi khi chạy server Axum");
}

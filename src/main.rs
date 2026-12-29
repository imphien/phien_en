use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use phien_en::app::build_app_multiuser;
use phien_en::auth::AuthManager;
use phien_en::db;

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
    let db_pool = match std::env::var("DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => {
            let pool = db::connect_and_migrate(&url)
                .await
                .expect("Không thể khởi tạo cơ sở dữ liệu PostgreSQL");
            // Seed missing vocabulary asynchronously so Render binds the HTTP port immediately (prevents startup 502)
            let seed_pool = pool.clone();
            tokio::spawn(async move {
                match db::seeder::seed_all_users_vocab(&seed_pool).await {
                    Ok(reports) => {
                        for (username, r) in reports {
                            if r.decks_added > 0 || r.cards_added > 0 {
                                tracing::info!(
                                    "Seeder từ vựng cho '{username}': thêm {} bộ thẻ, {} từ (tổng: {} bộ, {} từ).",
                                    r.decks_added,
                                    r.cards_added,
                                    r.total_decks,
                                    r.total_cards
                                );
                            }
                        }
                    }
                    Err(err) => {
                        tracing::error!("Cảnh báo lỗi auto-seed từ vựng khi khởi động: {err}");
                    }
                }
            });
            Some(pool)
        }
        _ => {
            tracing::info!(
                "Chưa cấu hình DATABASE_URL — đang dùng lưu trữ JSON cục bộ tại {data_dir}"
            );
            None
        }
    };

    let storage_label = if db_pool.is_some() {
        "Supabase PostgreSQL"
    } else {
        "Local JSON"
    };

    let auth_manager = Arc::new(AuthManager::open_with_db(&data_dir, db_pool).await);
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

    tracing::info!("phien_en đang chạy tại http://{addr} (Storage: {storage_label})");
    axum::serve(listener, app)
        .await
        .expect("lỗi khi chạy server Axum");
}

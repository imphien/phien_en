use std::env;
use std::fs;
use std::process;

use phien_en::db;
use phien_en::db::seeder;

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
        if key.is_empty() || env::var_os(key).is_some() {
            continue;
        }
        let mut val = val.trim();
        if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            val = &val[1..val.len() - 1];
        }
        if !val.is_empty() {
            env::set_var(key, val);
        }
    }
}

#[tokio::main]
async fn main() {
    load_dotenv(".env");

    let args: Vec<String> = env::args().skip(1).collect();

    let database_url = match env::var("DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => url,
        _ => {
            eprintln!("Lỗi: Chưa cấu hình DATABASE_URL trong .env hoặc biến môi trường.");
            process::exit(1);
        }
    };

    let pool = match db::connect_and_migrate(&database_url).await {
        Ok(p) => p,
        Err(err) => {
            eprintln!("Lỗi kết nối Supabase: {err}");
            process::exit(1);
        }
    };

    if args.first().map(String::as_str) == Some("--import-local") {
        let Some(username) = args.get(1) else {
            eprintln!("Cách dùng: cargo run --bin seed -- --import-local <username> [đường_dẫn_json]");
            process::exit(1);
        };
        let json_path = args
            .get(2)
            .map(String::as_str)
            .unwrap_or("data/vocab_state.json");

        match seeder::import_local_vocab_to_user(&pool, username, json_path).await {
            Ok(report) => {
                println!(
                    "✓ Đã import dữ liệu từ '{json_path}' vào tài khoản '{username}': {} bộ thẻ, {} từ vựng.",
                    report.total_decks, report.total_cards
                );
            }
            Err(err) => {
                eprintln!("Lỗi import: {err}");
                process::exit(1);
            }
        }
        return;
    }

    if args.first().map(String::as_str) == Some("--user") {
        let Some(username) = args.get(1) else {
            eprintln!("Cách dùng: cargo run --bin seed -- --user <username>");
            process::exit(1);
        };
        let users = db::queries::load_all_users(&pool).await.unwrap_or_default();
        let Some(user) = users
            .into_iter()
            .find(|u| u.username.eq_ignore_ascii_case(username.trim()))
        else {
            eprintln!("Không tìm thấy user '{username}' trên Supabase.");
            process::exit(1);
        };
        match seeder::seed_user_vocab_if_missing(&pool, user.id).await {
            Ok(r) => {
                println!(
                    "✓ User '{}': đã thêm {} bộ thẻ, {} từ vựng (tổng hiện có: {} bộ, {} từ).",
                    user.username, r.decks_added, r.cards_added, r.total_decks, r.total_cards
                );
            }
            Err(err) => {
                eprintln!("Lỗi seed user '{}': {err}", user.username);
                process::exit(1);
            }
        }
        return;
    }

    match seeder::seed_all_users_vocab(&pool).await {
        Ok(reports) => {
            if reports.is_empty() {
                println!("Chưa có tài khoản nào trong bảng public.users. Khi đăng ký tài khoản mới, thư viện 32 bộ từ (1.390 từ) sẽ tự động được nạp.");
            } else {
                println!("✓ Đã chạy seeder từ vựng cho {} tài khoản:", reports.len());
                for (username, r) in reports {
                    println!(
                        "  - {username}: thêm {} bộ thẻ, {} từ (tổng: {} bộ, {} từ)",
                        r.decks_added, r.cards_added, r.total_decks, r.total_cards
                    );
                }
            }
        }
        Err(err) => {
            eprintln!("Lỗi chạy seeder: {err}");
            process::exit(1);
        }
    }
}

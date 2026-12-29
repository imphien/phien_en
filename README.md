# phien_en — Ứng dụng học Tiếng Anh Fullstack Rust

Ứng dụng web học tiếng Anh đa người dùng xây dựng bằng **Rust (Axum 0.8 + Askama + HTMX + Tailwind CSS + sqlx PostgreSQL)**, tích hợp Gemini AI cho các kỹ năng Nghe, Nói, Viết, Đọc và đọc/ghi trực tiếp trên **Supabase PostgreSQL**.

## Các chức năng chính

- **Từ vựng (`/`, `/review`, `/study`)**:
  - 32 bộ từ vựng chọn lọc theo chủ đề & trình độ A1–C1 (~1.390 từ, nạp từ `data/vocab/batch1..6.json`) + bộ từ cá nhân tự tạo.
  - Ôn từ bằng gõ chính tả, kiểm tra phát âm và lịch hẹn ôn ngắn hạn **1 phút · 1 giờ · 3 giờ · 12 giờ** + đánh dấu **Thành thạo**.
  - Trang **Các từ cần ôn** (`/review`) gom các từ chưa thuộc theo đúng mốc hẹn.
- **Luyện nghe (`/listening`)**:
  - Tạo bài học từ link YouTube (tự lấy phụ đề hoặc dùng AI chép phụ đề theo từng câu).
  - Chế độ **Dictation (Chép chính tả)** so khớp đúng vị trí từng từ, gợi ý từng từ, tra nghĩa & lưu từ mới trực tiếp vào bộ từ cá nhân.
  - Chế độ **Shadowing** thu âm và phân tích lỗi phát âm từng từ bằng AI.
- **Luyện nói (`/speaking`)**: Hội thoại song ngữ Anh–Việt với giáo viên AI, sửa lỗi ngữ pháp/từ vựng/phát âm và gợi ý diễn đạt tự nhiên hơn.
- **Luyện viết (`/writing`)**: AI tạo đoạn văn hoặc hội thoại mạch lạc theo chủ đề & trình độ A1–C1 để luyện dịch Việt–Anh, chấm điểm và nhận xét chi tiết.
- **Luyện đọc (`/reading`)**: AI tạo bài đọc theo chủ đề (A2–C2) hoặc phân tích đoạn văn người dùng dán vào, giải thích đáp án theo từng bước kèm highlight dẫn chứng, tra nghĩa từ theo ngữ cảnh và lưu về bộ từ cá nhân.
- **Tài khoản & Bảo mật**: Đăng ký/đăng nhập đa người dùng độc lập dữ liệu (`PBKDF2-HMAC-SHA256`, cookie `HttpOnly` ký `HMAC-SHA256`, hỗ trợ `INVITE_CODE` và `MAX_USERS`).

## Chạy local

1. Sao chép `.env.example` thành `.env` và điền `GEMINI_API_KEY`, `DATABASE_URL` (tuỳ chọn), `SESSION_SECRET`.
2. Chạy server:
   ```bash
   cargo run
   ```
3. (Tuỳ chọn) Nạp lại thư viện 32 bộ từ mặc định lên PostgreSQL:
   ```bash
   cargo run --bin seed
   ```

## Deploy (Render + Supabase)

- Chạy schema khởi tạo tại `migrations/001_init.sql` trên Supabase SQL Editor.
- Deploy từ GitHub lên Render bằng [render.yaml](render.yaml) và [Dockerfile](Dockerfile).

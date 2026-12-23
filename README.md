# phien_en — Web Học Tiếng Anh bằng Rust

Ứng dụng web học từ vựng tiếng Anh cá nhân tối giản sử dụng **Fullstack Rust SSR** (**Axum + Askama + HTMX + Tailwind CSS**), thuật toán lặp lại ngắt quãng **SRS (SM-2)** và lưu trữ hoàn toàn trên **In-Memory Cache** (kèm Export/Import JSON snapshot).

## Tính năng chính

- **Dashboard tổng quan**: Theo dõi số thẻ cần ôn hôm nay, số lượt đã ôn, độ chính xác, số từ đã thuộc (`interval >= 21 ngày`) và chuỗi ngày học (streak).
- **Quản lý bộ từ & từ vựng (HTMX không reload trang)**: Tạo/xóa bộ từ, thêm từ vựng (kèm IPA, từ loại, nghĩa, ví dụ, ghi chú), tìm kiếm tức thì theo từ khóa & trạng thái SRS, sửa inline, reset tiến độ.
- **Phòng học Flashcard SRS (SM-2)**:
  - Dự đoán sẵn chu kỳ ôn lại trên 4 nút chấm điểm (`Quên`, `Khó`, `Nhớ tốt`, `Rất dễ`).
  - Hỗ trợ phím tắt: `Space` (lật thẻ), `1`–`4` (chấm điểm), `A` (đọc phát âm).
  - Phát âm tiếng Anh giọng **US / UK** trực tiếp qua Web Speech API (không cần API key).
  - Hỗ trợ chế độ **Cram mode** để luyện tập lại toàn bộ từ bất kỳ lúc nào.
- **In-Memory Cache & Sao lưu JSON (`/cache`)**:
  - Khởi chạy kèm sẵn **3 bộ từ mẫu (24 từ)**.
  - Kiến trúc tách lớp qua trait `VocabRepository` giúp dễ dàng thay thế sang SQLite/PostgreSQL về sau.
  - Export/Import JSON snapshot để bảo toàn bộ từ & tiến độ SRS khi tắt/mở server.

## Yêu cầu môi trường (macOS)

1. **Xcode Command Line Tools** (cung cấp trình liên kết C `cc`/`ld`):
   ```bash
   xcode-select --install
   ```
2. **Rust toolchain** (đã cài sẵn qua `rustup`):
   ```bash
   source "$HOME/.cargo/env"
   ```

## Chạy ứng dụng & Kiểm thử

```bash
# Chạy toàn bộ unit test (SM-2, Cache) & integration test (HTTP routes)
cargo test

# Khởi chạy web server tại http://127.0.0.1:3000
cargo run
```

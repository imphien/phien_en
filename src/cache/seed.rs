use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::domain::models::{Card, CardStatus, Deck, SrsState};

pub struct SeedData {
    pub decks: Vec<Deck>,
    pub cards: Vec<Card>,
}

pub fn build_seed_data(now: DateTime<Utc>) -> SeedData {
    let daily_id = Uuid::new_v4();
    let tech_id = Uuid::new_v4();
    let ielts_id = Uuid::new_v4();

    let decks = vec![
        Deck {
            id: daily_id,
            name: "Giao tiếp hằng ngày".to_string(),
            description: "Các từ và cụm từ thực tế dùng thường xuyên trong hội thoại và công việc."
                .to_string(),
            accent_color: "indigo".to_string(),
            created_at: now - Duration::days(3),
        },
        Deck {
            id: tech_id,
            name: "Tiếng Anh Công nghệ & Rust".to_string(),
            description: "Từ vựng đọc tài liệu kỹ thuật, code review và trao đổi trong team dev."
                .to_string(),
            accent_color: "emerald".to_string(),
            created_at: now - Duration::days(2),
        },
        Deck {
            id: ielts_id,
            name: "IELTS Essential".to_string(),
            description: "Từ vựng học thuật thông dụng kèm phiên âm IPA và ví dụ rõ ràng."
                .to_string(),
            accent_color: "amber".to_string(),
            created_at: now - Duration::days(1),
        },
    ];

    let mut cards = Vec::new();

    let daily_words = [
        (
            "straightforward",
            "/ˌstreɪtˈfɔː.wəd/",
            "adj",
            "dễ hiểu, đơn giản, thẳng thắn",
            "The setup instructions are very straightforward.",
            "Hướng dẫn cài đặt rất dễ hiểu và rõ ràng.",
            "Hay dùng khi khen một quy trình hoặc lời giải thích gọn gàng.",
        ),
        (
            "catch up",
            "/kætʃ ʌp/",
            "phrasal verb",
            "bắt kịp; gặp gỡ trò chuyện cập nhật tình hình",
            "Let's grab a coffee this weekend and catch up.",
            "Cuối tuần này đi uống cà phê và hàn huyên nhé.",
            "catch up with someone / catch up on work.",
        ),
        (
            "figure out",
            "/ˈfɪɡ.ər aʊt/",
            "phrasal verb",
            "tìm ra cách giải quyết, hiểu ra vấn đề",
            "I finally figured out why the page loaded slowly.",
            "Cuối cùng tôi cũng tìm ra lý do trang tải chậm.",
            "Thường dùng tự nhiên hơn 'solve' trong văn nói.",
        ),
        (
            "convenient",
            "/kənˈviː.ni.ənt/",
            "adj",
            "tiện lợi, thuận tiện",
            "Learning flashcards for five minutes on the bus is super convenient.",
            "Học flashcard 5 phút trên xe buýt cực kỳ tiện lợi.",
            "Trái nghĩa: inconvenient.",
        ),
        (
            "hesitate",
            "/ˈhez.ɪ.teɪt/",
            "verb",
            "do dự, ngập ngừng",
            "Don't hesitate to reach out if you need any help.",
            "Đừng ngần ngại liên hệ nếu bạn cần hỗ trợ nhé.",
            "Cụm rất hay dùng trong email: Don't hesitate to...",
        ),
        (
            "keep track of",
            "/kiːp træk əv/",
            "idiom",
            "theo dõi sát sao, ghi nhớ tiến độ",
            "Spaced repetition helps you keep track of every word you learn.",
            "Lặp lại ngắt quãng giúp bạn theo dõi mọi từ đã học.",
            "Trái nghĩa: lose track of (quên mất, mất dấu).",
        ),
        (
            "worthwhile",
            "/ˌwɜːθˈwaɪl/",
            "adj",
            "đáng giá, bõ công",
            "Practicing English every morning is truly worthwhile.",
            "Luyện tiếng Anh mỗi sáng thực sự rất đáng công.",
            "It is worthwhile to do something.",
        ),
        (
            "compromise",
            "/ˈkɒm.prə.maɪz/",
            "noun / verb",
            "thỏa hiệp, sự nhượng bộ; làm suy giảm",
            "We shouldn't compromise on code readability.",
            "Chúng ta không nên đánh đổi khả năng dễ đọc của mã nguồn.",
            "compromise on something = nhân nhượng về điều gì.",
        ),
    ];

    let tech_words = [
        (
            "concurrency",
            "/kənˈkʌr.ən.si/",
            "noun",
            "tính đồng thời (xử lý nhiều tác vụ xen kẽ)",
            "Rust guarantees fearless concurrency at compile time.",
            "Rust đảm bảo lập trình đồng thời an toàn ngay tại lúc biên dịch.",
            "Phân biệt với parallelism (song song cùng lúc trên nhiều lõi CPU).",
        ),
        (
            "immutable",
            "/ɪˈmjuː.tə.bəl/",
            "adj",
            "bất biến, không thể thay đổi sau khi tạo",
            "Variables in Rust are immutable by default.",
            "Biến trong Rust mặc định là bất biến.",
            "Trái nghĩa: mutable (từ khóa mut trong Rust).",
        ),
        (
            "idempotent",
            "/ˌaɪ.demˈpəʊ.tənt/",
            "adj",
            "lũy đẳng (gọi nhiều lần cho cùng kết quả như gọi 1 lần)",
            "PUT requests should be designed to be idempotent.",
            "Các yêu cầu PUT nên được thiết kế có tính lũy đẳng.",
            "Rất phổ biến khi thiết kế REST API và hệ thống phân tán.",
        ),
        (
            "bottleneck",
            "/ˈbɒt.əl.nek/",
            "noun",
            "nút thắt cổ chai (điểm gây chậm hệ thống)",
            "Keeping hot data in an in-memory cache removes the database bottleneck.",
            "Giữ dữ liệu nóng trên cache RAM giúp loại bỏ nút thắt cơ sở dữ liệu.",
            "performance bottleneck = điểm nghẽn hiệu năng.",
        ),
        (
            "abstraction",
            "/æbˈstræk.ʃən/",
            "noun",
            "sự trừu tượng hóa",
            "Traits provide a zero-cost abstraction in Rust.",
            "Trait mang lại sự trừu tượng hóa không tốn chi phí thực thi trong Rust.",
            "Dùng trait VocabRepository để trừu tượng hóa lớp lưu trữ.",
        ),
        (
            "maintainable",
            "/meɪnˈteɪ.nə.bəl/",
            "adj",
            "dễ bảo trì, dễ nâng cấp",
            "Small, focused modules keep the web app maintainable.",
            "Các module nhỏ gọn và tập trung giúp ứng dụng web dễ bảo trì.",
            "Danh từ: maintainability.",
        ),
        (
            "latency",
            "/ˈleɪ.tən.si/",
            "noun",
            "độ trễ (thời gian chờ phản hồi)",
            "Server-side rendering with Axum delivers sub-millisecond latency.",
            "Render phía server với Axum đạt độ trễ dưới một mili-giây.",
            "low latency = độ trễ thấp.",
        ),
        (
            "resilient",
            "/rɪˈzɪl.jənt/",
            "adj",
            "kiên cường, có khả năng chống chịu và phục hồi tốt",
            "Clear error handling makes the service resilient to invalid input.",
            "Xử lý lỗi rõ ràng giúp dịch vụ chống chịu tốt trước dữ liệu đầu vào sai.",
            "Danh từ: resilience.",
        ),
    ];

    let ielts_words = [
        (
            "ubiquitous",
            "/juːˈbɪk.wɪ.təs/",
            "adj",
            "có mặt ở khắp mọi nơi, phổ biến rộng rãi",
            "Smartphones have become ubiquitous in modern daily life.",
            "Điện thoại thông minh đã trở nên phổ biến ở khắp mọi nơi trong đời sống hiện đại.",
            "Từ ăn điểm cao cho chủ đề Technology trong IELTS Writing.",
        ),
        (
            "mitigate",
            "/ˈmɪt.ɪ.ɡeɪt/",
            "verb",
            "giảm nhẹ, làm dịu bớt (rủi ro, tác động xấu)",
            "Planting urban trees helps mitigate the effects of heatwaves.",
            "Trồng cây xanh đô thị giúp giảm nhẹ tác động của các đợt nắng nóng.",
            "Collocation: mitigate risks / mitigate climate change.",
        ),
        (
            "substantial",
            "/səbˈstæn.ʃəl/",
            "adj",
            "đáng kể, lớn về số lượng hoặc giá trị",
            "Daily review leads to a substantial improvement in vocabulary retention.",
            "Ôn tập hằng ngày mang lại sự cải thiện đáng kể về khả năng nhớ từ.",
            "Đồng nghĩa mạnh hơn: significant, considerable.",
        ),
        (
            "ephemeral",
            "/ɪˈfem.ər.əl/",
            "adj",
            "ngắn ngủi, chóng tàn, chỉ tồn tại tạm thời",
            "In-memory cache data is ephemeral unless exported to a snapshot.",
            "Dữ liệu trong cache RAM chỉ mang tính tạm thời trừ khi được xuất ra bản sao lưu.",
            "Rất hợp ngữ cảnh khi mô tả dữ liệu cache!",
        ),
        (
            "coherent",
            "/kəʊˈhɪə.rənt/",
            "adj",
            "mạch lạc, chặt chẽ, nhất quán",
            "She presented a coherent argument supported by clear evidence.",
            "Cô ấy trình bày một lập luận mạch lạc với dẫn chứng rõ ràng.",
            "Tiêu chí chấm điểm IELTS Writing: Coherence and Cohesion.",
        ),
        (
            "foster",
            "/ˈfɒs.tər/",
            "verb",
            "thúc đẩy, nuôi dưỡng (thói quen, sự phát triển)",
            "Short daily sessions foster a sustainable learning habit.",
            "Những phiên học ngắn mỗi ngày nuôi dưỡng thói quen học tập bền vững.",
            "Collocation: foster innovation / foster a habit.",
        ),
        (
            "pragmatic",
            "/præɡˈmæt.ɪk/",
            "adj",
            "thực tế, thực dụng theo hướng giải quyết vấn đề",
            "Starting with an in-memory cache is a pragmatic choice for an MVP.",
            "Bắt đầu bằng cache trên RAM là một lựa chọn thực tế cho bản MVP.",
            "Đối lập với idealistic (lý tưởng hóa).",
        ),
        (
            "versatile",
            "/ˈvɜː.sə.taɪl/",
            "adj",
            "đa năng, linh hoạt trong nhiều tình huống",
            "HTMX is a versatile tool for building interactive server-rendered apps.",
            "HTMX là một công cụ linh hoạt để xây dựng ứng dụng render phía server có tính tương tác cao.",
            "Dùng được cho cả người (đa tài) và công cụ (đa năng).",
        ),
    ];

    let mut offset_secs = 0i64;
    for (deck_id, list) in [
        (daily_id, daily_words.as_slice()),
        (tech_id, tech_words.as_slice()),
        (ielts_id, ielts_words.as_slice()),
    ] {
        for (idx, (word, phonetic, pos, meaning, example, example_vi, notes)) in
            list.iter().enumerate()
        {
            offset_secs += 10;
            let mut srs = SrsState::new_card(now);
            // Give a couple of sample cards realistic progress so the dashboard immediately looks rich.
            if idx == 0 {
                srs.repetitions = 4;
                srs.interval_days = 24;
                srs.ease_factor = 2.6;
                srs.status = CardStatus::Mastered;
                srs.due_at = now + Duration::days(14);
            } else if idx == 1 {
                srs.repetitions = 2;
                srs.interval_days = 6;
                srs.ease_factor = 2.5;
                srs.status = CardStatus::Review;
                srs.due_at = now - Duration::hours(2); // due now!
            }

            cards.push(Card {
                id: Uuid::new_v4(),
                deck_id,
                word: (*word).to_string(),
                phonetic: (*phonetic).to_string(),
                part_of_speech: (*pos).to_string(),
                meaning: (*meaning).to_string(),
                example: (*example).to_string(),
                example_translation: (*example_vi).to_string(),
                notes: (*notes).to_string(),
                srs,
                created_at: now - Duration::seconds(1000 - offset_secs),
            });
        }
    }

    SeedData { decks, cards }
}

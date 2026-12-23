use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use phien_en::app::build_app;
use phien_en::cache::memory::InMemoryCache;
use phien_en::cache::VocabRepository;
use phien_en::domain::models::CacheSnapshot;

async fn body_to_string(body: Body) -> String {
    let bytes = body.collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn dashboard_renders_seeded_decks() {
    let repo = Arc::new(InMemoryCache::with_seed_data());
    let app = build_app(repo);

    let response = app
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let html = body_to_string(response.into_body()).await;
    assert!(html.contains("Giao tiếp hằng ngày"));
    assert!(html.contains("Tiếng Anh Công nghệ &amp; Rust"));
    assert!(html.contains("IELTS Essential"));
}

#[tokio::test]
async fn create_deck_and_card_and_search_via_htmx_endpoints() {
    let repo = Arc::new(InMemoryCache::new_empty());
    let app = build_app(repo.clone());

    let create_deck_req = Request::builder()
        .method(Method::POST)
        .uri("/decks")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(
            "name=Interview+English&description=Prep&accent_color=emerald",
        ))
        .unwrap();

    let resp = app.clone().oneshot(create_deck_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let deck_html = body_to_string(resp.into_body()).await;
    assert!(deck_html.contains("Interview English"));

    let decks = repo.list_deck_summaries(chrono::Utc::now());
    assert_eq!(decks.len(), 1);
    let deck_id = decks[0].deck.id;

    let create_card_req = Request::builder()
        .method(Method::POST)
        .uri(format!("/decks/{deck_id}/cards"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(
            "word=articulate&phonetic=%2F%C9%91%CB%90%CB%88t%C9%AAk.j%CA%8A.l%C9%99t%2F&part_of_speech=adj&meaning=r%C3%B5+r%C3%A0ng%2C+l%C6%B0u+lo%C3%A1t&example=She+is+an+articulate+speaker.",
        ))
        .unwrap();

    let resp = app.clone().oneshot(create_card_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let card_html = body_to_string(resp.into_body()).await;
    assert!(card_html.contains("articulate"));

    let search_req = Request::builder()
        .uri(format!("/decks/{deck_id}/cards?q=artic"))
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(search_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let list_html = body_to_string(resp.into_body()).await;
    assert!(list_html.contains("articulate"));
}

#[tokio::test]
async fn study_session_and_srs_review_flow() {
    let repo = Arc::new(InMemoryCache::with_seed_data());
    let app = build_app(repo.clone());

    let study_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/study")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(study_resp.status(), StatusCode::OK);
    let study_html = body_to_string(study_resp.into_body()).await;
    assert!(study_html.contains("Hiện đáp án"));

    let queue = repo.study_queue(None, false, &[], chrono::Utc::now());
    let first_id = queue[0].id;

    let review_req = Request::builder()
        .method(Method::POST)
        .uri("/study/review")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!(
            "card_id={first_id}&rating=good&deck_id=&cram=false&reviewed_count=0&seen_ids="
        )))
        .unwrap();

    let review_resp = app.oneshot(review_req).await.unwrap();
    assert_eq!(review_resp.status(), StatusCode::OK);
    let next_html = body_to_string(review_resp.into_body()).await;
    assert!(next_html.contains("Tuyệt vời!"));

    let updated = repo.get_card(first_id).unwrap();
    assert!(updated.srs.repetitions >= 1);
}

#[tokio::test]
async fn cache_export_returns_valid_snapshot_json() {
    let repo = Arc::new(InMemoryCache::with_seed_data());
    let app = build_app(repo);

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/cache/export")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_to_string(resp.into_body()).await;
    let snapshot: CacheSnapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(snapshot.version, 1);
    assert_eq!(snapshot.decks.len(), 3);
    assert_eq!(snapshot.cards.len(), 24);
}

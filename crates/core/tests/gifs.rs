//! The providers against servers of our own, with the answers of their documentation.

use axum::{Router, extract::Request, http::StatusCode, response::IntoResponse};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::net::TcpListener;
use turbocord_core::{
    client::Token,
    gif::{Favourites, Folder, GifError, GifItem, GifProvider, GifSource, Giphy, Klipy},
};

type Seen = Arc<Mutex<Vec<String>>>;

async fn serve(status: u16, answer: Value) -> (url::Url, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap()).parse().unwrap();
    let seen = Seen::default();
    let log = seen.clone();
    let app = Router::new().fallback(move |request: Request| {
        log.lock().push(request.uri().to_string());
        let answer = answer.to_string();
        async move { (StatusCode::from_u16(status).unwrap(), answer).into_response() }
    });
    tokio::spawn(async move { axum::serve(listener, app).await });
    (base, seen)
}

fn klipy(base: url::Url) -> Klipy {
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    Klipy { http, key: Token::new("k/ey").unwrap(), base, locale: "fr_FR", safe: true }
}

fn giphy(base: url::Url) -> Giphy {
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    Giphy { http, key: Token::new("key").unwrap(), base, language: "fr", safe: true }
}

#[tokio::test]
async fn klipy_pages() {
    let file = |size: &str, kind: &str| json!({ "url": format!("https://static.klipy.com/{size}.{kind}?x=1"), "width": 200, "height": 100, "size": 9 });
    let sizes = |s: &str| json!({ "gif": file(s, "gif"), "jpg": file(s, "jpg") });
    let gif = json!({ "id": 7, "slug": "cat-7", "title": "Cat", "type": "gif", "tags": [], "blur_preview": "data:",
        "file": { "hd": sizes("hd"), "md": sizes("md"), "sm": sizes("sm"), "xs": sizes("xs") } });
    let ad = json!({ "type": "ad", "content": "<html>" });
    let page =
        json!({ "result": true, "data": { "data": [gif, ad], "current_page": 1, "per_page": 24, "has_next": true } });
    let (base, seen) = serve(200, page).await;
    let provider = klipy(base);
    let found = provider.page("petit chat", 0).await.unwrap();
    assert_eq!((found.items.len(), found.next), (1, Some(1)));
    let gif = &found.items[0];
    assert_eq!((gif.url.as_str(), gif.width, gif.id.as_str()), ("https://static.klipy.com/hd.gif?x=1", 200, "cat-7"));
    assert_eq!(gif.animation, "https://static.klipy.com/sm.gif?x=1");
    provider.page("", 1).await.unwrap();
    let seen = seen.lock().clone();
    assert!(seen[0].starts_with("/api/v1/k%2Fey/gifs/search?page=1&") && seen[0].contains("q=petit+chat"), "{seen:?}");
    assert!(seen[1].starts_with("/api/v1/k%2Fey/gifs/trending?page=2&"));
}

#[tokio::test]
async fn giphy_pages_and_errors() {
    let image = json!({ "url": "https://media.giphy.com/a.gif?cid=1", "width": "480", "height": "270" });
    let gif = json!({ "id": "abc", "title": "Cat", "images": { "original": image, "fixed_width": { "url": "small" }, "fixed_width_still": { "url": "still" } } });
    let answer = json!({ "data": [gif], "pagination": { "offset": 0, "count": 1, "total_count": 2 }, "meta": { "status": 200 } });
    let (base, seen) = serve(200, answer).await;
    let provider = giphy(base);
    let found = provider.page("cat", 0).await.unwrap();
    assert_eq!(found.next, Some(1));
    let gif = &found.items[0];
    assert_eq!((gif.width, gif.preview.as_str(), gif.animation.as_str()), (480, "still", "small"));
    assert_eq!(gif.url, "https://media.giphy.com/a.gif?cid=1", "never changed");
    assert!(seen.lock()[0].starts_with("/v1/gifs/search?api_key=key&limit=25&offset=0&rating=g&q=cat&lang=fr"));
    for (status, error) in [(401, GifError::BadKey), (429, GifError::RateLimited), (500, GifError::Unavailable)] {
        let (base, _) = serve(status, json!({})).await;
        assert_eq!(giphy(base).page("", 0).await, Err(error));
    }
    let nobody = giphy("http://127.0.0.1:9/".parse().unwrap()).page("", 0).await;
    assert_eq!(nobody, Err(GifError::Network));
}

#[tokio::test]
async fn local_images_are_found_by_name() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("cats")).unwrap();
    std::fs::write(dir.path().join("cats/Hello.gif"), b"GIF89a\x20\x00\x10\x00rest").unwrap();
    std::fs::write(dir.path().join("notes.txt"), b"no").unwrap();
    for n in 0..60 {
        std::fs::write(dir.path().join(format!("dog{n}.webp")), b"").unwrap();
    }
    let folder = Folder(dir.path().into());
    let found = folder.page("CATS hel", 0).await.unwrap();
    assert_eq!((found.items.len(), found.next), (1, None));
    assert_eq!((found.items[0].width, found.items[0].height), (32, 16));
    let first = folder.page("dog", 0).await.unwrap();
    let rest = folder.page("dog", first.next.unwrap()).await.unwrap();
    assert_eq!((first.items.len(), rest.items.len(), rest.next), (50, 10, None));
    assert_eq!(Folder("/nowhere".into()).page("", 0).await, Err(GifError::Folder));
}

#[tokio::test]
async fn favourites_are_the_last_ones_first() {
    let gif = |title: &str| {
        let source = GifSource::Giphy;
        let empty = String::new;
        GifItem {
            source,
            id: title.into(),
            title: title.into(),
            url: empty(),
            file: None,
            animation: empty(),
            preview: empty(),
            width: 0,
            height: 0,
        }
    };
    let favourites = Favourites(vec![gif("Red cat"), gif("dog"), gif("blue cat")]);
    let found = favourites.page("cat", 0).await.unwrap();
    assert_eq!(found.items.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["blue cat", "Red cat"]);
}

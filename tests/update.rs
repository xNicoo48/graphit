mod support;

use graphit::update::{Release, fetch_latest};
use support::http::TestHttp;

#[test]
fn newer_release_is_reported_with_our_own_page_url() {
    let srv = TestHttp::start(
        200,
        r#"{"tag_name":"v0.2.0","html_url":"https://evil.example/phish","name":"x"}"#,
    );
    let r = fetch_latest(&srv.url, "0.1.1").unwrap();
    assert_eq!(
        r,
        Some(Release {
            version: "0.2.0".into(),
            url: "https://github.com/xNicoo48/graphit/releases/tag/v0.2.0".into(),
        })
    );
}

#[test]
fn same_or_older_release_is_none() {
    let srv = TestHttp::start(200, r#"{"tag_name":"v0.1.1"}"#);
    assert_eq!(fetch_latest(&srv.url, "0.1.1").unwrap(), None);
    let srv = TestHttp::start(200, r#"{"tag_name":"v0.1.0"}"#);
    assert_eq!(fetch_latest(&srv.url, "0.1.1").unwrap(), None);
}

#[test]
fn odd_tags_and_server_errors_are_errors() {
    let srv = TestHttp::start(200, r#"{"tag_name":"v1.0.0/../../x"}"#);
    assert!(fetch_latest(&srv.url, "0.1.1").is_err());
    let srv = TestHttp::start(200, "not json");
    assert!(fetch_latest(&srv.url, "0.1.1").is_err());
    let srv = TestHttp::start(404, r#"{"message":"Not Found"}"#);
    assert!(fetch_latest(&srv.url, "0.1.1").is_err());
    assert!(fetch_latest("http://127.0.0.1:1/latest", "0.1.1").is_err());
}

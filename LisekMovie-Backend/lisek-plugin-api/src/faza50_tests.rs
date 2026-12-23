use serde::Deserialize;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::*;

#[tokio::test]
async fn an_error_never_shows_the_address_with_the_key() {
    // Nothing listens on port 9: the request fails with the URL in it.
    let err = net::client()
        .get("http://127.0.0.1:9/3/search?api_key=SECRETKEY123")
        .send()
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("SECRETKEY123"),
        "reqwest itself prints the whole URL"
    );
    let shown = net::request_error(err);
    assert!(
        !format!("{shown} {shown:?}").contains("SECRETKEY123"),
        "{shown:?}"
    );
    assert_eq!(
        net::mask("bad key SECRETKEY123!", "SECRETKEY123"),
        "bad key ***!"
    );
    assert_eq!(net::mask("nothing to hide", ""), "nothing to hide");
}

#[tokio::test]
async fn statuses_become_errors_with_the_providers_own_pause() {
    let server = MockServer::start().await;
    for (at, answer) in [
        ("/ok", ResponseTemplate::new(200).set_body_string("{}")),
        ("/none", ResponseTemplate::new(404)),
        ("/key", ResponseTemplate::new(401)),
        (
            "/slow",
            ResponseTemplate::new(429).insert_header("Retry-After", "60"),
        ),
        (
            "/slow-date",
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "Wed, 21 Oct 2026 07:28:00 GMT"),
        ),
        ("/down", ResponseTemplate::new(503)),
        (
            "/big",
            ResponseTemplate::new(200).set_body_string("x".repeat(2000)),
        ),
        (
            "/html",
            ResponseTemplate::new(200).set_body_string("<html>maintenance SECRET</html>"),
        ),
        (
            "/away",
            ResponseTemplate::new(302).insert_header("Location", "http://localhost:9/inside"),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(answer)
            .mount(&server)
            .await;
    }
    let http = net::client();
    let get = |at: &str| {
        let request = http.get(format!("{}{at}", server.uri()));
        async move { net::check(request.send().await.unwrap()) }
    };
    assert!(get("/ok").await.unwrap().is_some());
    assert!(
        get("/none").await.unwrap().is_none(),
        "not found is no failure"
    );
    assert!(matches!(
        get("/key").await,
        Err(ProviderError::Unauthorized)
    ));
    let pause = |r: Result<_, ProviderError>| match r {
        Err(ProviderError::RateLimited { retry_after }) => retry_after,
        _ => panic!("not a rate limit"),
    };
    assert_eq!(
        pause(get("/slow").await.map(|_| ())),
        Some(Duration::from_secs(60))
    );
    assert_eq!(pause(get("/slow-date").await.map(|_| ())), None);
    assert!(matches!(get("/down").await, Err(ProviderError::Request(m)) if m == "HTTP 503"));
    let big = get("/big").await.unwrap().unwrap();
    assert!(net::body(big, 1000).await.is_err(), "the size limit holds");
    let html = get("/html").await.unwrap().unwrap();
    let err = net::json::<serde_json::Value>(html).await.unwrap_err();
    assert!(!err.to_string().contains("SECRET"), "{err}");
    // A redirect to another host is not followed.
    assert!(matches!(get("/away").await, Err(ProviderError::Request(m)) if m == "HTTP 302"));
}

#[test]
fn odd_types_do_not_cost_the_whole_answer() {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default, deserialize_with = "lenient::text")]
        name: Option<String>,
        #[serde(default, deserialize_with = "lenient::int")]
        year: Option<i32>,
        #[serde(default, deserialize_with = "lenient::float")]
        score: Option<f64>,
        #[serde(default, deserialize_with = "lenient::list")]
        ids: Vec<u32>,
        #[serde(default, deserialize_with = "lenient::object")]
        inner: Option<std::collections::HashMap<String, String>>,
        #[serde(default, deserialize_with = "lenient::boolean")]
        adult: bool,
    }
    let raw: Raw = net::parse(
        br#"{"name": 1917, "year": "2019", "score": "8.5", "ids": [1, "x", 3], "inner": [], "adult": 1}"#,
    )
    .unwrap();
    assert_eq!(
        (raw.name.as_deref(), raw.year, raw.score, raw.ids),
        (Some("1917"), Some(2019), Some(8.5), vec![1, 3])
    );
    assert!(raw.inner.is_none() && raw.adult);
    let raw: Raw =
        net::parse(br#"{"name": null, "year": 99999999999, "score": "N/A", "ids": null}"#).unwrap();
    assert!(raw.name.is_none() && raw.year.is_none() && raw.score.is_none() && raw.ids.is_empty());
}

#[test]
fn provider_text_is_plain_text() {
    assert_eq!(
        clean::plain(
            "Zażółć <b>gęślą</b> jaźń<br>druga &amp; &quot;linia&quot;",
            100
        ),
        "Zażółć gęślą jaźń\ndruga & \"linia\""
    );
    assert_eq!(
        clean::plain(
            "a<script>alert(1)</script>b<img src=x onerror=alert(1)>c",
            100
        ),
        "abc"
    );
    assert_eq!(clean::plain("5 < 6 and I <3 it", 100), "5 < 6 and I <3 it");
    assert_eq!(
        clean::plain("a\u{0}\u{1b}[31mb\u{202e}c\r\nd", 100),
        "a[31mbc\nd"
    );
    assert_eq!(clean::plain("ąęść", 2), "ąę", "cut at a character");
    assert_eq!(clean::plain("unclosed <a href=\"x", 100), "unclosed");
    assert_eq!(clean::plain("&#x202e;&#0;&nope; &", 100), "&nope; &");
    assert_eq!(clean::line("two\nlines\t here"), "two lines here");
}

#[test]
fn only_web_links_pass() {
    for bad in [
        "javascript:alert(1)",
        "data:image/svg+xml,<svg/>",
        "file:///etc/passwd",
        "//x/y",
        "http://",
        "http://u:p@h/x",
        "https://a b/c",
        "ftp://h/x",
    ] {
        assert_eq!(clean::url(bad), None, "{bad}");
    }
    assert_eq!(
        clean::url(" https://image.tmdb.org/t/p/w500/a.jpg ").as_deref(),
        Some("https://image.tmdb.org/t/p/w500/a.jpg")
    );
    let mut matched = ProviderMatch {
        fields: serde_json::json!({
            "title": "A\nB", "overview": "<p>x</p>y", "collection": {"poster_url": "javascript:1"}, "tags": ["<b>t</b>"]
        }),
        poster_url: Some("data:x".into()),
        ..ProviderMatch::default()
    };
    clean::clean_match(&mut matched);
    assert_eq!(
        matched.fields,
        serde_json::json!({"title": "A B", "overview": "x\ny", "collection": {"poster_url": null}, "tags": ["t"]})
    );
    assert_eq!(matched.poster_url, None);
}

#[test]
fn a_loose_query_takes_only_a_title_that_resembles_the_scanned_one() {
    let wanted = "The Office Christmas Special Collection";
    let results = vec![
        (vec!["The Office"], Some(2005)),
        (vec!["The Office Party"], Some(2010)),
    ];
    assert_eq!(matching::best(wanted, None, "the office", &results), None);
    let results = vec![
        (vec!["The Office"], None),
        (vec!["The Office Christmas Special"], None),
    ];
    assert_eq!(
        matching::best(wanted, None, "the office", &results),
        Some(1)
    );
    // The full title: the provider's order, it knows other titles too.
    let results = vec![(vec!["Blade Runner"], Some(1982))];
    assert_eq!(
        matching::best("Łowca androidów", None, "łowca androidów", &results),
        Some(0)
    );
    assert_eq!(matching::best("x", None, "x", &[]), None);
}

#[test]
fn a_remake_is_told_apart_by_its_year_and_an_exact_title_beats_the_order() {
    let results = vec![
        (vec!["Dune: Part Two"], Some(2024)),
        (vec!["Dune"], Some(1984)),
        (vec!["Dune"], Some(2021)),
    ];
    assert_eq!(
        matching::best("Dune", Some(2021), "dune", &results),
        Some(2)
    );
    assert_eq!(
        matching::best("Dune", Some(1984), "dune", &results),
        Some(1)
    );
    assert_eq!(matching::best("Dune", None, "dune", &results), Some(1));
    // Original and Polish titles, without diacritics.
    let results = vec![
        (vec!["Other"], None),
        (vec!["Znachor", "The Quack"], None),
        (vec!["Miś"], None),
    ];
    assert_eq!(matching::best("Mis", None, "mis", &results), Some(2));
}

#[test]
fn extra_data_travels_in_the_match_and_is_taken_out() {
    let mut fields = serde_json::json!({"tmdb_id": 1});
    extended::attach(
        &mut fields,
        "videos",
        serde_json::json!([{"key": "abc", "name": null}]),
    );
    extended::attach(&mut fields, "empty", serde_json::json!({"a": [], "b": ""}));
    assert_eq!(
        extended::take(&mut fields),
        vec![("videos".to_owned(), serde_json::json!([{"key": "abc"}]))]
    );
    assert_eq!(fields, serde_json::json!({"tmdb_id": 1}));
    assert!(extended::take(&mut fields).is_empty());
}

#[test]
fn a_translated_title_needs_the_year_and_another_shared_word() {
    use crate::matching::best;
    let wanted = "Asterix i Obelix W Służbie Jej Królewskiej Mości";
    let found = [
        (vec!["Asterix Conquers America"], Some(2012)),
        (vec!["Asterix and Obelix: God Save Britannia"], Some(2012)),
    ];
    assert_eq!(best(wanted, Some(2012), "asterix i", &found), Some(1));
    assert_eq!(
        best(wanted, Some(1999), "asterix i", &found),
        None,
        "another year"
    );
    assert_eq!(
        best(wanted, None, "asterix i", &found),
        None,
        "no year to go by"
    );
}

#[test]
fn the_cache_forgets_by_age_and_by_size() {
    use crate::cache::Cache;
    let cache = Cache::new(Duration::from_secs(60), 2);
    for key in ["a", "b", "c"] {
        cache.put(key, key.to_owned());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        (cache.get("a"), cache.get("c")),
        (None, Some("c".to_owned()))
    );
    let short = Cache::new(Duration::ZERO, 2);
    short.put("a", 1);
    assert_eq!(short.get("a"), None);
}

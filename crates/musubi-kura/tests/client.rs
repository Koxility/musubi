use musubi_domain::{KuraLanguage, KuraOrder, KuraOrdered, KuraPick, KuraSite, RequestAction};
use musubi_kura::{Client, Error};
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "kura_secret";

fn client(server: &MockServer) -> Client {
    Client::new(&server.uri(), KEY.to_owned().into()).unwrap()
}

fn order() -> KuraOrder {
    KuraOrder {
        site: KuraSite::aniworld(),
        slug: "frieren".into(),
        pick: KuraPick {
            seasons: vec![1],
            ..KuraPick::default()
        },
        language: Some(KuraLanguage::GermanSub),
    }
}

#[tokio::test]
async fn the_key_is_sent_and_names_the_account() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .and(header("Authorization", "Bearer kura_secret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user": {"id": 1, "name": "eden", "role": "admin"},
            "sites": ["aniworld", "serienstream"], "version": "1.9.4",
        })))
        .mount(&server)
        .await;

    let status = client(&server).status().await.unwrap();

    assert_eq!(status.account.name, "eden");
    assert!(status.account.admin);
    assert_eq!(status.sites.len(), 2);
}

#[tokio::test]
async fn a_wrong_key_and_a_wrong_address_are_told_apart() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"error": "log in"})))
        .mount(&server)
        .await;
    assert!(matches!(
        client(&server).status().await,
        Err(Error::Unauthorized)
    ));

    let other = MockServer::start().await;
    Mock::given(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&other)
        .await;
    assert!(matches!(client(&other).status().await, Err(Error::NotKura)));

    for bad in ["kura.local:8080", "ftp://kura", ""] {
        assert!(matches!(
            Client::new(bad, KEY.to_owned().into()),
            Err(Error::InvalidUrl(_))
        ));
    }
}

#[tokio::test]
async fn addresses_with_a_path_or_the_api_prefix_work() {
    for (input, base) in [
        ("https://home.example/kura/", "https://home.example/kura"),
        (" https://kura.example/api/v1 ", "https://kura.example"),
    ] {
        let client = Client::new(input, KEY.to_owned().into()).unwrap();
        assert_eq!(client.base_url(), base);
    }
}

#[tokio::test]
async fn users_ask_and_admins_queue() {
    let server = MockServer::start().await;
    let body = json!({
        "site": "aniworld", "slug": "frieren", "all": false, "seasons": [1], "episodes": [],
        "language": "german_sub",
    });
    Mock::given(method("POST"))
        .and(path("/api/v1/requests"))
        .and(body_json(&body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 4})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/queue"))
        .and(body_json(&body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"queued": 28})))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);

    assert_eq!(
        client.order(&order(), false).await.unwrap(),
        KuraOrdered::Requested
    );
    assert_eq!(
        client.order(&order(), true).await.unwrap(),
        KuraOrdered::Queued(28)
    );
}

#[tokio::test]
async fn slugs_stay_inside_their_path_and_errors_keep_their_text() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/requests/7/cancel"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/series/aniworld/..%2Fqueue"))
        .respond_with(
            ResponseTemplate::new(502).set_body_json(json!({"error": "AniWorld did not answer"})),
        )
        .mount(&server)
        .await;
    let client = client(&server);

    client.decide(7, RequestAction::Cancel).await.unwrap();
    let error = client
        .series(&KuraSite::aniworld(), "../queue")
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "Kura: AniWorld did not answer");
}

#[tokio::test]
async fn covers_come_through_the_server() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/cover"))
        .and(query_param("url", "https://aniworld.to/a b.jpg"))
        .and(header("Authorization", "Bearer kura_secret"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2, 3]))
        .mount(&server)
        .await;
    let bytes = client(&server)
        .cover("https://aniworld.to/a b.jpg")
        .await
        .unwrap();
    assert_eq!(bytes, [1, 2, 3]);
}

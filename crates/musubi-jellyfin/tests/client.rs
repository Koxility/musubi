use musubi_domain::{ItemKind, LibraryQuery, Segment, SegmentKind};
use musubi_jellyfin::{Client, Error, Identity, PlayMethod, ProgressReport};
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;
use wiremock::matchers::{body_partial_json, header_regex, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn identity() -> Identity {
    Identity {
        client: "Musubi".into(),
        device: "test".into(),
        device_id: "dev-1".into(),
        version: "0.1.0".into(),
    }
}

fn client(server: &MockServer) -> Client {
    Client::new(&server.uri(), identity())
        .unwrap()
        .with_token(SecretString::from("tok"))
}

#[tokio::test]
async fn authenticates_with_identity_header() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .and(header_regex(
            "authorization",
            r#"^MediaBrowser Client="Musubi".*DeviceId="dev-1""#,
        ))
        .and(body_partial_json(json!({"Username": "eden", "Pw": "pw"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AccessToken": "abc", "User": {"Id": "u1", "Name": "eden"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::new(&server.uri(), identity()).unwrap();
    let auth = client
        .authenticate("eden", &SecretString::from("pw"))
        .await
        .unwrap();
    assert_eq!(auth.token.expose_secret(), "abc");
    assert_eq!(auth.user_id, "u1");
}

#[tokio::test]
async fn wrong_token_maps_to_unauthorized() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/UserViews"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    assert!(matches!(
        client(&server).libraries("u").await,
        Err(Error::Unauthorized)
    ));
}

#[tokio::test]
async fn items_send_filters_and_pages_until_complete() {
    let server = MockServer::start().await;
    let item = |id: &str| {
        json!({
            "Id": id, "Name": id, "Type": "Series", "ProductionYear": 2020,
            "ProviderIds": {"AniList": "123", "Nope": null},
            "ImageTags": {"Primary": "x"},
            "UserData": {"Played": false, "UnplayedItemCount": 4}
        })
    };
    Mock::given(method("GET"))
        .and(path("/Items"))
        .and(query_param("userId", "u"))
        // Every name a server may use for the genre.
        .and(query_param(
            "genres",
            "Action|Action & Adventure|Drama, Tragic",
        ))
        .and(query_param("years", "2019,2020"))
        .and(query_param("seriesStatus", "Ended"))
        .and(query_param("startIndex", "0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [item("a")], "TotalRecordCount": 2
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items"))
        .and(query_param("startIndex", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [item("b")], "TotalRecordCount": 2
        })))
        .expect(1)
        .mount(&server)
        .await;

    let query = LibraryQuery {
        genres: vec!["Action".into(), "Drama, Tragic".into()],
        years: vec![2019, 2020],
        status: Some("Ended".into()),
        ..LibraryQuery::default()
    };
    let items = client(&server).all_items("u", &query).await.unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].kind, ItemKind::Series);
    assert_eq!(items[0].provider_id(&["anilist"]), Some("123"));
    assert_eq!(items[0].unplayed_count, Some(4));
    assert!(items[0].has_poster);
}

#[tokio::test]
async fn episodes_are_sorted_with_specials_last() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Shows/s/Episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [
            {"Id": "sp", "Name": "Special", "ParentIndexNumber": 0, "IndexNumber": 1},
            {"Id": "e2", "Name": "Two", "ParentIndexNumber": 1, "IndexNumber": 2,
             "RunTimeTicks": 14_400_000_000u64,
             "UserData": {"Played": true, "PlaybackPositionTicks": 50_000_000}},
            {"Id": "e1", "Name": "One", "ParentIndexNumber": 1, "IndexNumber": 1},
        ]})))
        .mount(&server)
        .await;
    let episodes = client(&server).episodes("u", "s").await.unwrap();
    let ids: Vec<_> = episodes.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["e1", "e2", "sp"]);
    assert_eq!(episodes[1].runtime_secs, Some(1440));
    assert_eq!(episodes[1].position_secs, 5);
    assert!(episodes[1].played);
}

#[tokio::test]
async fn direct_stream_is_preferred_and_token_stays_out_of_the_url() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/Items/i/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "PlaySessionId": "ps",
            "MediaSources": [{
                "Id": "ms", "ETag": "tag", "SupportsDirectStream": true,
                "MediaStreams": [
                    {"Type": "Subtitle", "Index": 3, "Codec": "subrip", "IsExternal": true,
                     "Language": "ger", "DisplayTitle": "German"},
                    {"Type": "Subtitle", "Index": 4, "Codec": "ass", "IsExternal": false},
                    {"Type": "Subtitle", "Index": 5, "Codec": "subrip", "IsExternal": false}
                ]
            }]
        })))
        .mount(&server)
        .await;
    let client = client(&server);
    let target = client.playback_target("u", "i", None).await.unwrap();
    assert_eq!(target.play_method, PlayMethod::DirectStream);
    let url = target.url.expose_secret();
    assert!(
        url.contains("/Videos/i/stream?static=true&mediaSourceId=ms"),
        "{url}"
    );
    assert!(!url.contains("tok"));
    assert_eq!(target.subtitles.len(), 1);
    // The second track inside the file; the styled one before it is left to the player.
    assert_eq!(target.embedded_text.len(), 1);
    assert_eq!(target.embedded_text[0].track, 1);
    assert!(
        target.embedded_text[0]
            .url
            .expose_secret()
            .ends_with("/Videos/i/ms/Subtitles/5/Stream.srt")
    );
    assert!(
        target.subtitles[0]
            .url
            .expose_secret()
            .ends_with("/Videos/i/ms/Subtitles/3/Stream.srt")
    );
    assert_eq!(
        client.stream_auth_header().unwrap().expose_secret(),
        "Authorization: MediaBrowser Token=\"tok\""
    );
}

#[tokio::test]
async fn transcode_is_the_fallback() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/Items/i/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaSources": [{"Id": "ms", "TranscodingUrl": "/videos/i/master.m3u8?x=1"}]
        })))
        .mount(&server)
        .await;
    let target = client(&server)
        .playback_target("u", "i", Some(4_000_000))
        .await
        .unwrap();
    assert_eq!(target.play_method, PlayMethod::Transcode);
    assert!(
        target
            .url
            .expose_secret()
            .ends_with("/videos/i/master.m3u8?x=1")
    );
}

#[tokio::test]
async fn progress_uses_ticks() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/Items/i/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "PlaySessionId": "ps", "MediaSources": [{"Id": "ms", "SupportsDirectPlay": true}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Sessions/Playing/Progress"))
        .and(body_partial_json(json!({
            "ItemId": "i", "MediaSourceId": "ms", "PlaySessionId": "ps",
            "PositionTicks": 125_000_000u64, "IsPaused": true
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);
    let target = client.playback_target("u", "i", None).await.unwrap();
    client
        .report_progress(ProgressReport {
            target: &target,
            position_secs: 12.5,
            paused: true,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn set_played_uses_post_and_delete() {
    let server = MockServer::start().await;
    for verb in ["POST", "DELETE"] {
        Mock::given(method(verb))
            .and(path("/UserPlayedItems/i"))
            .and(query_param("userId", "u"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = client(&server);
    client.set_played("u", "i", true).await.unwrap();
    client.set_played("u", "i", false).await.unwrap();
}

#[test]
fn rejects_non_http_urls() {
    assert!(matches!(
        Client::new("ftp://x", identity()),
        Err(Error::InvalidUrl(_))
    ));
    assert!(matches!(
        Client::new("not a url", identity()),
        Err(Error::InvalidUrl(_))
    ));
}

#[tokio::test]
async fn shelves_use_current_endpoints_and_map_episodes() {
    let server = MockServer::start().await;
    let episode = json!({
        "Id": "e3", "Name": "Pilot", "Type": "Episode", "SeriesId": "s", "SeriesName": "Show",
        "ParentIndexNumber": 2, "IndexNumber": 3, "RunTimeTicks": 12_000_000_000u64,
        "ImageTags": {"Primary": "tag"},
        "UserData": {"PlaybackPositionTicks": 6_000_000_000u64}
    });
    Mock::given(method("GET"))
        .and(path("/UserItems/Resume"))
        .and(query_param("userId", "u"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "Items": [episode.clone()] })),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items/Latest"))
        .and(query_param("groupItems", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"Id": "m", "Name": "Movie", "Type": "Movie"},
            {"Id": "x", "Name": "Season", "Type": "Season"},
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let resume = client.resume("u", 10).await.unwrap();
    assert_eq!(resume.len(), 1);
    assert_eq!(resume[0].library_id, "s");
    assert_eq!(resume[0].title, "Show");
    assert_eq!(resume[0].subtitle.as_deref(), Some("S2:E3 · Pilot"));
    assert_eq!(resume[0].progress(), Some(0.5));

    let latest = client.latest("u", 10).await.unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(latest[0].library_id, "m");
    assert!(!latest[0].is_episode);
}

#[tokio::test]
async fn seasons_carry_their_own_provider_ids() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Shows/s1/Seasons"))
        .and(query_param("fields", "ProviderIds,ProductionYear"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [
            {"Id": "a", "Name": "Season 1", "IndexNumber": 1, "ProductionYear": 2019,
             "ProviderIds": {"AniList": "101", "Tvdb": null}},
            {"Id": "b", "Name": "Season 2", "IndexNumber": 2}
        ]})))
        .mount(&server)
        .await;

    let seasons = client(&server).seasons("u1", "s1").await.unwrap();

    assert_eq!(seasons[0].provider_id(&["anilist"]), Some("101"));
    assert_eq!(seasons[0].year, Some(2019));
    assert!(seasons[1].provider_ids.is_empty());
}

// Downloads -------------------------------------------------------------------------------

async fn read_all(mut body: musubi_jellyfin::DownloadBody) -> Vec<u8> {
    let mut bytes = Vec::new();
    while let Some(chunk) = body.chunk().await.unwrap() {
        bytes.extend_from_slice(chunk.as_ref());
    }
    bytes
}

#[tokio::test]
async fn media_file_tells_size_container_and_external_subtitles() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Items/i1/PlaybackInfo"))
        .and(query_param("userId", "u1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaSources": [{
                "Id": "ms1", "Size": 1234, "Container": "mkv",
                "MediaStreams": [
                    {"Type": "Subtitle", "Index": 2, "Codec": "subrip", "Language": "eng", "IsExternal": true},
                    {"Type": "Subtitle", "Index": 3, "Codec": "ass"}
                ]
            }]
        })))
        .mount(&server)
        .await;

    let file = client(&server).media_file("u1", "i1").await.unwrap();

    assert_eq!(file.size, Some(1234));
    assert_eq!(file.container.as_deref(), Some("mkv"));
    assert_eq!(
        file.subtitles.len(),
        1,
        "embedded subtitles come with the video"
    );
    let subtitle = &file.subtitles[0];
    assert_eq!(subtitle.format, "srt");
    assert_eq!(
        subtitle.url.expose_secret(),
        &format!("{}/Videos/i1/ms1/Subtitles/2/Stream.srt", server.uri())
    );
}

#[tokio::test]
async fn a_fresh_download_gets_the_whole_file_and_its_version() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Items/i1/Download"))
        .and(header_regex("authorization", r#"Token="tok""#))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"v1\"")
                .set_body_bytes(b"0123456789".to_vec()),
        )
        .mount(&server)
        .await;

    let body = client(&server).download("i1", 0, None).await.unwrap();

    assert_eq!((body.start, body.total), (0, Some(10)));
    assert_eq!(body.validator.as_deref(), Some("\"v1\""));
    assert_eq!(read_all(body).await, b"0123456789");
    let request = &server.received_requests().await.unwrap()[0];
    assert!(request.headers.get("range").is_none());
}

#[tokio::test]
async fn a_resume_asks_for_the_rest_of_the_same_version() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Items/i1/Download"))
        .and(wiremock::matchers::header("range", "bytes=4-"))
        .and(wiremock::matchers::header("if-range", "\"v1\""))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("Content-Range", "bytes 4-9/10")
                .insert_header("ETag", "\"v1\"")
                .set_body_bytes(b"456789".to_vec()),
        )
        .mount(&server)
        .await;

    let body = client(&server)
        .download("i1", 4, Some("\"v1\""))
        .await
        .unwrap();

    assert_eq!((body.start, body.total), (4, Some(10)));
    assert_eq!(read_all(body).await, b"456789");
}

#[tokio::test]
async fn a_changed_file_starts_over() {
    let server = MockServer::start().await;
    // The file has a new version, so the server ignores the range and sends it all.
    Mock::given(method("GET"))
        .and(path("/Items/i1/Download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"v2\"")
                .set_body_bytes(b"abcdef".to_vec()),
        )
        .mount(&server)
        .await;

    let body = client(&server)
        .download("i1", 4, Some("\"v1\""))
        .await
        .unwrap();

    assert_eq!(body.start, 0);
    assert_eq!(body.validator.as_deref(), Some("\"v2\""));
}

#[tokio::test]
async fn a_resume_at_the_wrong_byte_is_refused() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Items/i1/Download"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("Content-Range", "bytes 0-9/10")
                .set_body_bytes(b"0123456789".to_vec()),
        )
        .mount(&server)
        .await;

    let error = client(&server).download("i1", 4, None).await.unwrap_err();

    assert!(error.to_string().contains("byte 0"), "{error}");
}

#[tokio::test]
async fn a_forbidden_download_says_downloads_are_disabled_not_that_the_login_failed() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Items/i1/Download"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items/gone/Download"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let client = client(&server);
    let error = client.download("i1", 0, None).await.unwrap_err();
    assert!(matches!(error, Error::DownloadNotAllowed), "{error}");
    assert!(error.to_string().contains("Allow media downloading"));
    let error = client.download("gone", 0, None).await.unwrap_err();
    assert!(matches!(error, Error::Http { status: 404, .. }), "{error}");
}

#[tokio::test]
async fn subtitles_are_only_fetched_from_the_server_itself() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/Videos/i1/ms1/Subtitles/2/Stream.srt"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"1\n00:00".to_vec()))
        .mount(&server)
        .await;
    let subtitle = |url: String| musubi_jellyfin::ExternalSubtitle {
        url: SecretString::from(url),
        title: None,
        language: None,
        format: "srt".into(),
    };

    let client = client(&server);
    let own = subtitle(format!(
        "{}/Videos/i1/ms1/Subtitles/2/Stream.srt",
        server.uri()
    ));
    assert_eq!(client.subtitle_file(&own).await.unwrap(), b"1\n00:00");
    let foreign = subtitle("https://elsewhere.example/sub.srt".into());
    assert!(client.subtitle_file(&foreign).await.is_err());
}

#[tokio::test]
async fn previews_use_the_default_version_in_a_small_size() {
    let server = MockServer::start().await;
    let info = |width: u32| {
        json!({"Width": width, "Height": width / 16 * 9, "TileWidth": 10, "TileHeight": 10,
               "ThumbnailCount": 142, "Interval": 10_000, "Bandwidth": 1})
    };
    Mock::given(method("GET"))
        .and(path("/Items/e1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Id": "e1", "Type": "Episode",
            "Trickplay": {
                "a-directors-cut": {"320": info(320)},
                "e1": {"160": info(160), "320": info(320), "1280": info(1280)},
            },
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items/e2"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"Id": "e2", "Type": "Episode"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Videos/e1/Trickplay/320/1.jpg"))
        .and(query_param("mediaSourceId", "e1"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"jpg".to_vec()))
        .mount(&server)
        .await;
    let client = client(&server);

    let previews = client.previews("u1", "e1").await.unwrap().unwrap();
    assert_eq!((previews.width, previews.height), (320, 180));
    assert_eq!((previews.count, previews.interval), (142, 10.0));
    assert_eq!(client.preview_sheet(&previews, 1).await.unwrap(), b"jpg");
    assert_eq!(client.previews("u1", "e2").await.unwrap(), None);
}

#[tokio::test]
async fn segments_keep_only_what_can_be_skipped() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/MediaSegments/e1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [
            {"Type": "Recap", "StartTicks": 0, "EndTicks": 455_000_000},
            {"Type": "Commercial", "StartTicks": 500_000_000, "EndTicks": 600_000_000},
            {"Type": "Outro", "StartTicks": 900_000_000, "EndTicks": 900_000_000},
        ], "TotalRecordCount": 3, "StartIndex": 0})))
        .mount(&server)
        .await;

    let segments = client(&server).segments("e1").await.unwrap();

    let recap = Segment {
        kind: SegmentKind::Recap,
        start: 0.0,
        end: 45.5,
    };
    assert_eq!(segments, vec![recap]);
    // A server before 10.10 answers 404 for everything there.
    assert!(client(&server).segments("e2").await.unwrap().is_empty());
}

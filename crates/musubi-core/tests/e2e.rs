//! Durchstich gegen Mock-Server für Jellyfin und AniList und einen Player nach Drehbuch.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use musubi_core::domain::{
    EntryPatch, ItemKind, KuraOrder, KuraOrdered, KuraPick, KuraSite, LibraryItem, ListEntry,
    ListStatus, Mapping, MappingSource, MediaKind, Previews, Segment, SegmentKind, Trailer,
    resolve_episode,
};
use musubi_core::{
    Config, Core, CoreError, CoreEvent, CoreOptions, EndReason, InstallKind, MatchOutcome,
    OpenRequest, Paths, PlayItem, PlayerBackend, PlayerCommand, PlayerError, PlayerEvent,
    PlayerSession, Service, SessionHandle, SyncDirection, UpdateOutcome, Version,
};
use secrecy::ExposeSecret;
use secrecy::SecretString;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;
use wiremock::matchers::{body_partial_json, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const JELLYFIN_TOKEN: &str = "jf-secret-token";

fn episode(id: &str, number: u32, played: bool, position_ticks: u64) -> Value {
    json!({
        "Id": id, "Name": format!("Ep {number}"), "SeriesName": "Show",
        "ParentIndexNumber": 1, "IndexNumber": number, "RunTimeTicks": 40_000_000u64,
        "UserData": {"Played": played, "PlaybackPositionTicks": position_ticks}
    })
}

fn media(id: i64) -> Value {
    json!({
        "id": id, "type": "ANIME", "title": {"romaji": "Show"}, "format": "TV",
        "episodes": 12, "status": "FINISHED"
    })
}

fn saved_entry(media_id: i64, progress: u32) -> Value {
    json!({
        "id": 900, "status": "CURRENT", "score": 0, "progress": progress,
        "media": media(media_id)
    })
}

async fn mock_jellyfin() -> MockServer {
    let server = MockServer::start().await;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    let routes = [
        (
            "GET",
            "/System/Info/Public",
            ok(json!({"ServerName": "Mock"})),
        ),
        (
            "POST",
            "/Users/AuthenticateByName",
            ok(json!({"AccessToken": JELLYFIN_TOKEN, "User": {"Id": "u1", "Name": "eden"}})),
        ),
        (
            "POST",
            "/Items/e1/PlaybackInfo",
            ok(
                json!({"PlaySessionId": "ps1", "MediaSources": [{"Id": "ms1", "SupportsDirectStream": true}]}),
            ),
        ),
        (
            "POST",
            "/Items/e2/PlaybackInfo",
            ok(
                json!({"PlaySessionId": "ps2", "MediaSources": [{"Id": "ms2", "SupportsDirectStream": true}]}),
            ),
        ),
    ];
    for (verb, route, response) in routes {
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    for route in [
        "/Sessions/Playing",
        "/Sessions/Playing/Progress",
        "/Sessions/Playing/Stopped",
    ] {
        Mock::given(method("POST"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/Shows/s1/Episodes"))
        .respond_with(ok(json!({"Items": [episode("e1", 1, false, 10_000_000)]})))
        .mount(&server)
        .await;
    server
}

/// AniList-Mock, der anhand des Query-Texts antwortet. `progress` ist der Stand auf der Liste.
async fn mock_anilist(entries: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let query = body["query"].as_str().unwrap();
            let data = if query.contains("SaveMediaListEntry") {
                let vars = &body["variables"];
                json!({"SaveMediaListEntry": saved_entry(
                    vars["mediaId"].as_i64().unwrap(),
                    vars["progress"].as_u64().unwrap_or(0) as u32,
                )})
            } else if query.contains("Viewer") {
                json!({"Viewer": {"id": 7, "name": "eden",
                    "mediaListOptions": {"scoreFormat": "POINT_100"}}})
            } else if query.contains("MediaListCollection") {
                json!({"MediaListCollection": {"hasNextChunk": false,
                    "lists": [{"entries": entries.clone()}]}})
            } else {
                json!({"Media": media(body["variables"]["id"].as_i64().unwrap_or(101))})
            };
            ResponseTemplate::new(200)
                .insert_header("X-RateLimit-Limit", "90")
                .set_body_json(json!({"data": data}))
        })
        .mount(&server)
        .await;
    server
}

async fn core(root: &Path, anilist: &MockServer) -> Core {
    core_with_player(root, anilist, None).await
}

async fn core_with_player(
    root: &Path,
    anilist: &MockServer,
    player: Option<Arc<dyn PlayerBackend>>,
) -> Core {
    let paths = Paths::under(root).unwrap();
    Config::default().save(&paths.config_file()).unwrap();
    let options = CoreOptions {
        anilist_endpoint: Some(anilist.uri()),
        player,
        ..CoreOptions::default()
    };
    Core::open(paths, options).await.unwrap()
}

/// The segments a session was given, with the index of their playlist item.
type SegmentLog = Arc<Mutex<Vec<(usize, Vec<Segment>)>>>;

/// Plays an episode by a fixed script instead of opening a video: starts at the resume
/// position, pauses on the first toggle and ends on the second.
#[derive(Default)]
struct ScriptedPlayer {
    opened: Mutex<Vec<OpenRequest>>,
    segments: SegmentLog,
}

struct ScriptedSession {
    events: mpsc::Sender<PlayerEvent>,
    toggles: Mutex<u32>,
    segments: SegmentLog,
}

#[async_trait]
impl PlayerBackend for ScriptedPlayer {
    async fn open(
        &self,
        request: OpenRequest,
    ) -> Result<(SessionHandle, mpsc::Receiver<PlayerEvent>), PlayerError> {
        let start = request.first.start_secs.unwrap_or(0.0);
        self.opened.lock().unwrap().push(request);
        let (events, receiver) = mpsc::channel(32);
        for event in [
            PlayerEvent::Started { index: 0 },
            PlayerEvent::Position {
                position: start,
                duration: Some(4.0),
                paused: false,
            },
        ] {
            events.send(event).await.unwrap();
        }
        let session = ScriptedSession {
            events,
            toggles: Mutex::new(0),
            segments: Arc::clone(&self.segments),
        };
        Ok((Arc::new(session), receiver))
    }
}

#[async_trait]
impl PlayerSession for ScriptedSession {
    async fn append(&self, _item: PlayItem) -> Result<(), PlayerError> {
        Ok(())
    }

    async fn set_segments(&self, index: usize, segments: Vec<Segment>) -> Result<(), PlayerError> {
        self.segments.lock().unwrap().push((index, segments));
        Ok(())
    }

    async fn set_previews(&self, _index: usize, _: Previews) -> Result<(), PlayerError> {
        Ok(())
    }

    async fn command(&self, command: PlayerCommand) -> Result<(), PlayerError> {
        let script = match command {
            PlayerCommand::TogglePause => {
                let toggles = {
                    let mut count = self.toggles.lock().unwrap();
                    *count += 1;
                    *count
                };
                if toggles == 1 {
                    vec![PlayerEvent::Paused(true)]
                } else {
                    vec![
                        PlayerEvent::Paused(false),
                        PlayerEvent::Position {
                            position: 4.0,
                            duration: Some(4.0),
                            paused: false,
                        },
                        PlayerEvent::Ended {
                            index: 0,
                            reason: EndReason::Eof,
                        },
                        PlayerEvent::Exited,
                    ]
                }
            }
            PlayerCommand::Stop => vec![
                PlayerEvent::Ended {
                    index: 0,
                    reason: EndReason::Quit,
                },
                PlayerEvent::Exited,
            ],
            _ => Vec::new(),
        };
        for event in script {
            self.events
                .send(event)
                .await
                .map_err(|_| PlayerError::Disconnected)?;
        }
        Ok(())
    }
}

fn series() -> LibraryItem {
    LibraryItem {
        id: "s1".into(),
        kind: ItemKind::Series,
        name: "Show".into(),
        overview: None,
        year: Some(2020),
        status: None,
        genres: vec![],
        community_rating: None,
        runtime_secs: None,
        provider_ids: Default::default(),
        has_poster: false,
        has_backdrop: false,
        played: false,
        unplayed_count: None,
        position_secs: 1,
        favorite: false,
        german: None,
    }
}

fn mapping() -> Mapping {
    Mapping {
        jellyfin_id: "s1".into(),
        season: 1,
        ep_start: 1,
        ep_end: Some(12),
        media_id: 101,
        offset: 0,
        source: MappingSource::Manual,
        confidence: 1.0,
        title: "Show".into(),
    }
}

async fn wait_event(
    events: &mut broadcast::Receiver<CoreEvent>,
    mut matches: impl FnMut(&CoreEvent) -> bool,
) -> CoreEvent {
    timeout(Duration::from_secs(30), async {
        loop {
            match events.recv().await {
                Ok(event) if matches(&event) => return event,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(e) => panic!("event stream closed: {e}"),
            }
        }
    })
    .await
    .expect("timed out waiting for core event")
}

fn saves(requests: &[Request]) -> Vec<Value> {
    requests
        .iter()
        .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
        .filter(|b| {
            b["query"]
                .as_str()
                .is_some_and(|q| q.contains("SaveMediaListEntry"))
        })
        .map(|b| b["variables"].clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn playback_reports_to_jellyfin_and_syncs_to_anilist() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let anilist = mock_anilist(json!([])).await;
    let player = Arc::new(ScriptedPlayer::default());
    let core = core_with_player(dir.path(), &anilist, Some(player.clone())).await;
    let mut events = core.subscribe();

    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.login_anilist_pin("anilist-token").await.unwrap();
    core.set_mappings("s1", vec![mapping()]).await.unwrap();

    let credentials = std::fs::read_to_string(core.paths().credentials_file()).unwrap();
    assert!(credentials.contains(JELLYFIN_TOKEN));
    assert!(!credentials.contains("pw\""), "password must not be stored");

    core.play(&series(), None).await.unwrap();

    let first = wait_event(&mut events, |e| matches!(e, CoreEvent::Playback(_))).await;
    let CoreEvent::Playback(state) = first else {
        unreachable!()
    };
    assert!(
        state.position >= 0.9,
        "resume position ignored: {}",
        state.position
    );
    assert_eq!(state.item_id, "e1");
    assert_eq!((state.library_id, state.name), ("s1".into(), "Show".into()));
    assert!(state.episode.is_some_and(|e| e.starts_with("S1:E1")));
    assert!(!state.has_previous);

    {
        let opened = player.opened.lock().unwrap();
        let request = &opened[0];
        assert_eq!(request.first.start_secs, Some(1.0), "resume position");
        assert!(
            request
                .http_headers
                .iter()
                .any(|h| h.expose_secret().contains(JELLYFIN_TOKEN)),
            "stream requests carry the Jellyfin login"
        );
        assert!(
            !request.first.url.expose_secret().contains(JELLYFIN_TOKEN),
            "the token stays out of the stream URL"
        );
    }

    core.player_command(PlayerCommand::TogglePause)
        .await
        .unwrap();
    wait_event(
        &mut events,
        |e| matches!(e, CoreEvent::Playback(s) if s.paused),
    )
    .await;
    core.player_command(PlayerCommand::TogglePause)
        .await
        .unwrap();

    wait_event(&mut events, |e| matches!(e, CoreEvent::PlaybackEnded)).await;
    assert!(!core.is_playing());

    let requests = jellyfin.received_requests().await.unwrap();
    let count = |p: &str| requests.iter().filter(|r| r.url.path() == p).count();
    assert_eq!(count("/Sessions/Playing"), 1);
    assert!(count("/Sessions/Playing/Progress") >= 1);
    assert_eq!(count("/Sessions/Playing/Stopped"), 1);

    let started = requests
        .iter()
        .find(|r| r.url.path() == "/Sessions/Playing")
        .unwrap();
    let body: Value = serde_json::from_slice(&started.body).unwrap();
    assert_eq!(body["PositionTicks"], 10_000_000);
    assert_eq!(body["PlaySessionId"], "ps1");

    timeout(Duration::from_secs(10), async {
        loop {
            if core.pending_writes().await.unwrap().is_empty()
                && !saves(&anilist.received_requests().await.unwrap()).is_empty()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("AniList write never completed");

    let saved = saves(&anilist.received_requests().await.unwrap());
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0]["mediaId"], 101);
    assert_eq!(saved[0]["progress"], 1);
    assert_eq!(saved[0]["status"], "CURRENT");
    assert!(saved[0]["startedAt"]["year"].is_number());

    let entry = core.entry_for(101).unwrap();
    assert_eq!(
        (entry.id, entry.progress),
        (900, 1),
        "placeholder must be replaced"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn new_episodes_on_the_server_are_reported_once() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    // What the server has, newest first: series, episode, watched.
    let library = Arc::new(Mutex::new(vec![("s1", 1, false)]));
    let shown = Arc::clone(&library);
    Mock::given(method("GET"))
        .and(path("/Items"))
        .and(query_param("includeItemTypes", "Episode"))
        .respond_with(move |_: &Request| {
            let items: Vec<Value> = shown
                .lock()
                .unwrap()
                .iter()
                .map(|(series, number, played)| {
                    let mut item = episode(&format!("{series}-{number}"), *number, *played, 0);
                    item["SeriesId"] = json!(series);
                    item
                })
                .collect();
            ResponseTemplate::new(200).set_body_json(json!({"Items": items}))
        })
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([saved_entry(101, 1)])).await;
    let core = core(dir.path(), &anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.login_anilist_pin("anilist-token").await.unwrap();
    core.refresh_list(MediaKind::Anime).await.unwrap();
    core.map_manually(&series(), 101, false).await.unwrap();

    assert!(core.new_arrivals().await.unwrap().is_empty(), "takes stock");
    // Episode 4 is watched already and nobody watches the other series.
    library.lock().unwrap().splice(
        0..0,
        [
            ("other", 9, false),
            ("s1", 4, true),
            ("s1", 3, false),
            ("s1", 2, false),
        ],
    );
    let arrivals = core.new_arrivals().await.unwrap();
    assert_eq!(arrivals.len(), 1, "{arrivals:?}");
    assert_eq!(arrivals[0].series, "Show");
    assert_eq!(
        (arrivals[0].first.as_str(), arrivals[0].count),
        ("S1:E2", 2)
    );
    assert!(core.new_arrivals().await.unwrap().is_empty(), "only once");

    core.update_config(|c| c.notifications.on_server = false)
        .unwrap();
    library.lock().unwrap().insert(0, ("s1", 5, false));
    assert!(core.new_arrivals().await.unwrap().is_empty());
    core.update_config(|c| c.notifications.on_server = true)
        .unwrap();
    assert!(
        core.new_arrivals().await.unwrap().is_empty(),
        "starts afresh"
    );
}

/// Watches the only episode of a one-episode work and returns the entry it completed, if the
/// core says so.
async fn finish_title(score: u32, ask: bool) -> Option<ListEntry> {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let mut entry = saved_entry(101, 0);
    entry["media"]["episodes"] = json!(1);
    entry["score"] = json!(score);
    let anilist = mock_anilist(json!([entry])).await;
    let player = Arc::new(ScriptedPlayer::default());
    let core = core_with_player(dir.path(), &anilist, Some(player.clone())).await;
    core.update_config(|c| c.sync.ask_for_score = ask).unwrap();
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.login_anilist_pin("anilist-token").await.unwrap();
    core.refresh_list(MediaKind::Anime).await.unwrap();
    core.map_manually(&series(), 101, false).await.unwrap();
    let mut events = core.subscribe();

    core.play(&series(), None).await.unwrap();
    wait_event(&mut events, |e| matches!(e, CoreEvent::Playback(_))).await;
    for _ in 0..2 {
        core.player_command(PlayerCommand::TogglePause)
            .await
            .unwrap();
    }

    let mut finished = None;
    wait_event(&mut events, |e| {
        if let CoreEvent::Finished(entry) = e {
            finished = Some((**entry).clone());
        }
        matches!(e, CoreEvent::PlaybackEnded)
    })
    .await;
    assert_eq!(core.entry_for(101).unwrap().progress, 1);
    finished
}

#[tokio::test(flavor = "multi_thread")]
async fn completing_a_title_asks_for_a_score_unless_it_has_one() {
    let (unscored, scored, switched_off) = tokio::join!(
        finish_title(0, true),
        finish_title(80, true),
        finish_title(0, false),
    );
    let entry = unscored.expect("the core reports the finished title");
    assert_eq!(entry.media.id, 101);
    assert_eq!(entry.status, ListStatus::Completed);
    assert!(scored.is_none());
    assert!(switched_off.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_player_learns_which_parts_can_be_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    Mock::given(method("GET"))
        .and(path("/MediaSegments/e1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [
            {"Type": "Intro", "StartTicks": 600_000_000u64, "EndTicks": 1_500_000_000u64},
        ]})))
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([])).await;
    let player = Arc::new(ScriptedPlayer::default());
    let core = core_with_player(dir.path(), &anilist, Some(player.clone())).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();

    core.play(&series(), None).await.unwrap();

    segments_arrive(&player, 1).await;
    let intro = Segment {
        kind: SegmentKind::Intro,
        start: 60.0,
        end: 150.0,
    };
    assert_eq!(*player.segments.lock().unwrap(), vec![(0, vec![intro])]);
}

async fn segments_arrive(player: &ScriptedPlayer, count: usize) {
    timeout(Duration::from_secs(10), async {
        while player.segments.lock().unwrap().len() < count {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the segments never arrived");
}

/// Logs in to `jellyfin` with a scripted player and `skip_times` in the place of TheIntroDB.
async fn skip_core(
    dir: &Path,
    jellyfin: &MockServer,
    skip_times: &MockServer,
) -> (Core, Arc<ScriptedPlayer>) {
    let paths = Paths::under(dir).unwrap();
    Config::default().save(&paths.config_file()).unwrap();
    let player = Arc::new(ScriptedPlayer::default());
    let options = CoreOptions {
        player: Some(player.clone()),
        skip_times_endpoint: Some(skip_times.uri()),
        ..CoreOptions::default()
    };
    let core = Core::open(paths, options).await.unwrap();
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    (core, player)
}

fn series_with_tvdb_id() -> LibraryItem {
    let mut item = series();
    item.provider_ids.insert("Tvdb".into(), "267440".into());
    item
}

#[tokio::test(flavor = "multi_thread")]
async fn times_missing_on_the_server_are_looked_up_online_once() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let skip_times = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/media"))
        .and(query_param("tvdb_id", "267440"))
        .and(query_param("season", "1"))
        .and(query_param("episode", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "tvdb_id": 267440, "type": "tv", "season": 1, "episode": 1,
            "intro": [{"start_ms": 1000, "end_ms": 3000}],
        })))
        .expect(1)
        .mount(&skip_times)
        .await;
    let (core, player) = skip_core(dir.path(), &jellyfin, &skip_times).await;

    core.play(&series_with_tvdb_id(), None).await.unwrap();
    segments_arrive(&player, 1).await;
    core.play(&series_with_tvdb_id(), None).await.unwrap();
    segments_arrive(&player, 2).await;

    let intro = Segment {
        kind: SegmentKind::Intro,
        start: 1.0,
        end: 3.0,
    };
    let expected = (0, vec![intro]);
    assert_eq!(
        *player.segments.lock().unwrap(),
        vec![expected.clone(), expected]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_looked_up_online_when_jellyfin_knows_or_the_user_objects() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let skip_times = MockServer::start().await;
    let (core, player) = skip_core(dir.path(), &jellyfin, &skip_times).await;

    core.update_config(|c| c.player.skip_times_online = false)
        .unwrap();
    core.play(&series_with_tvdb_id(), None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(player.segments.lock().unwrap().is_empty());

    core.update_config(|c| c.player.skip_times_online = true)
        .unwrap();
    Mock::given(method("GET"))
        .and(path("/MediaSegments/e1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [
            {"Type": "Intro", "StartTicks": 600_000_000u64, "EndTicks": 1_500_000_000u64},
        ]})))
        .mount(&jellyfin)
        .await;
    core.play(&series_with_tvdb_id(), None).await.unwrap();
    segments_arrive(&player, 1).await;

    assert!(skip_times.received_requests().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_lookup_is_repeated_but_an_unknown_episode_is_not() {
    for (status, requests) in [(500, 2), (404, 1)] {
        let dir = tempfile::tempdir().unwrap();
        let jellyfin = mock_jellyfin().await;
        let skip_times = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/media"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&skip_times)
            .await;
        let (core, player) = skip_core(dir.path(), &jellyfin, &skip_times).await;

        for _ in 0..2 {
            core.play(&series_with_tvdb_id(), None).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
        }

        assert_eq!(
            skip_times.received_requests().await.unwrap().len(),
            requests,
            "status {status}"
        );
        assert!(player.segments.lock().unwrap().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn quick_connect_logs_in_once_the_code_is_approved() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    let state = |approved| json!({"Secret": "sec", "Code": "482913", "Authenticated": approved});
    let get = |route: &str| Mock::given(method("GET")).and(path(route));
    get("/QuickConnect/Enabled")
        .respond_with(ok(json!(true)))
        .mount(&jellyfin)
        .await;
    Mock::given(method("POST"))
        .and(path("/QuickConnect/Initiate"))
        .respond_with(ok(state(false)))
        .mount(&jellyfin)
        .await;
    // Not approved on the first look, approved on the second, unknown after that.
    for approved in [false, true] {
        get("/QuickConnect/Connect")
            .and(query_param("secret", "sec"))
            .respond_with(ok(state(approved)))
            .up_to_n_times(1)
            .mount(&jellyfin)
            .await;
    }
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateWithQuickConnect"))
        .and(body_partial_json(json!({"Secret": "sec"})))
        .respond_with(ok(
            json!({"AccessToken": JELLYFIN_TOKEN, "User": {"Id": "u1", "Name": "eden"}}),
        ))
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([])).await;
    let core = core(dir.path(), &anilist).await;

    let login = core.start_quick_connect(&jellyfin.uri()).await.unwrap();
    assert_eq!(login.code(), "482913");
    assert!(core.auth_status().jellyfin_user.is_none());
    assert_eq!(
        core.finish_quick_connect(login.clone()).await.unwrap(),
        "eden"
    );
    assert_eq!(core.auth_status().jellyfin_user.as_deref(), Some("eden"));

    // The mock no longer knows the code, like a server that let it expire.
    let expired = core.finish_quick_connect(login).await.unwrap_err();
    assert!(expired.to_string().contains("expired"), "{expired}");
}

#[tokio::test]
async fn quick_connect_says_when_the_server_has_it_off() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    Mock::given(method("GET"))
        .and(path("/QuickConnect/Enabled"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!(false)))
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([])).await;
    let core = core(dir.path(), &anilist).await;
    let error = core.start_quick_connect(&jellyfin.uri()).await.unwrap_err();
    assert!(error.to_string().contains("switched off"), "{error}");
}

#[tokio::test]
async fn without_a_player_playback_fails_with_a_hint() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let anilist = mock_anilist(json!([])).await;
    let core = core(dir.path(), &anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();

    let error = core.play(&series(), None).await.unwrap_err();

    assert!(
        matches!(error, CoreError::Player(PlayerError::Unavailable(_))),
        "{error}"
    );
    assert!(error.to_string().contains("GStreamer"), "{error}");
    assert!(!core.is_playing());
}

#[tokio::test]
async fn favorites_are_read_from_and_written_to_jellyfin() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    Mock::given(method("GET"))
        .and(path("/Items/s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Id": "s1", "Name": "Show", "Type": "Series", "UserData": {"IsFavorite": true}
        })))
        .mount(&jellyfin)
        .await;
    Mock::given(path("/UserFavoriteItems/s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"IsFavorite": false})))
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([])).await;
    let core = core(dir.path(), &anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    assert!(core.library_item("s1").await.unwrap().favorite);

    let mut events = core.subscribe();
    core.set_favorite("s1", false).await.unwrap();
    wait_event(&mut events, |e| *e == CoreEvent::LibraryChanged).await;
    core.set_favorite("s1", true).await.unwrap();

    let calls: Vec<(String, String)> = jellyfin
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().starts_with("/UserFavoriteItems/"))
        .map(|r| {
            let call = format!("{} {}", r.method, r.url.path());
            (call, r.url.query().unwrap_or_default().to_owned())
        })
        .collect();
    assert_eq!(
        calls,
        [
            (
                "DELETE /UserFavoriteItems/s1".to_owned(),
                "userId=u1".to_owned()
            ),
            (
                "POST /UserFavoriteItems/s1".to_owned(),
                "userId=u1".to_owned()
            ),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_writes_stay_queued_and_expired_tokens_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let anilist = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(|request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            if body["query"].as_str().unwrap().contains("Viewer") {
                return ResponseTemplate::new(200).set_body_json(json!({"data": {"Viewer": {
                    "id": 7, "name": "eden"
                }}}));
            }
            let media_id = body["variables"]["mediaId"].as_i64();
            if media_id == Some(1) {
                ResponseTemplate::new(503).set_body_string("down")
            } else {
                ResponseTemplate::new(400).set_body_json(json!({
                    "data": null, "errors": [{"message": "Invalid token", "status": 400}]
                }))
            }
        })
        .mount(&anilist)
        .await;
    let core = core(dir.path(), &anilist).await;
    let mut events = core.subscribe();
    core.login_anilist_pin("tok").await.unwrap();

    core.save_entry(EntryPatch {
        progress: Some(3),
        ..EntryPatch::new(1)
    })
    .await
    .unwrap();
    timeout(Duration::from_secs(10), async {
        loop {
            let pending = core.pending_writes().await.unwrap();
            if pending.first().is_some_and(|p| p.attempts == 1) {
                assert!(pending[0].last_error.as_deref().unwrap().contains("503"));
                assert!(!pending[0].failed, "a server error must be retried");
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("write was not attempted");

    core.save_entry(EntryPatch {
        progress: Some(1),
        ..EntryPatch::new(2)
    })
    .await
    .unwrap();
    let event = wait_event(&mut events, |e| matches!(e, CoreEvent::AuthRequired(_))).await;
    assert_eq!(event, CoreEvent::AuthRequired(Service::AniList));
    assert_eq!(
        core.pending_writes().await.unwrap().len(),
        2,
        "nothing may be lost"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let anilist = mock_anilist(json!([])).await;
    {
        let core = core(dir.path(), &anilist).await;
        // Ohne Login nimmt der Kern keine Änderung an.
        assert!(core.save_entry(EntryPatch::new(1)).await.is_err());
        core.login_anilist_pin("tok").await.unwrap();
    }
    let core = core(dir.path(), &anilist).await;
    assert!(
        core.auth_status().anilist_logged_in,
        "token must be restored"
    );
    assert_eq!(core.auth_status().anilist_user.as_deref(), Some("eden"));
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_sync_pushes_and_pulls() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = MockServer::start().await;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    Mock::given(method("GET"))
        .and(path("/System/Info/Public"))
        .respond_with(ok(json!({})))
        .mount(&jellyfin)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .respond_with(ok(
            json!({"AccessToken": "t", "User": {"Id": "u1", "Name": "eden"}}),
        ))
        .mount(&jellyfin)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items"))
        .respond_with(ok(json!({"TotalRecordCount": 2, "Items": [
            {"Id": "ahead", "Name": "Ahead", "Type": "Series"},
            {"Id": "behind", "Name": "Behind", "Type": "Series"}
        ]})))
        .mount(&jellyfin)
        .await;
    Mock::given(method("GET"))
        .and(path("/Shows/ahead/Episodes"))
        .respond_with(ok(json!({"Items": [
            episode("a1", 1, true, 0), episode("a2", 2, true, 0), episode("a3", 3, false, 0)
        ]})))
        .mount(&jellyfin)
        .await;
    Mock::given(method("GET"))
        .and(path("/Shows/behind/Episodes"))
        .respond_with(ok(json!({"Items": [
            episode("b1", 1, true, 0), episode("b2", 2, false, 0), episode("b3", 3, false, 0)
        ]})))
        .mount(&jellyfin)
        .await;
    Mock::given(method("POST"))
        .and(wiremock::matchers::path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&jellyfin)
        .await;

    let entry = |id: i64, media_id: i64, progress: u32| json!({"id": id, "status": "CURRENT", "progress": progress, "media": media(media_id)});
    let anilist = mock_anilist(json!([entry(1, 501, 1), entry(2, 502, 2)])).await;
    let core = core(dir.path(), &anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.login_anilist_pin("tok").await.unwrap();
    core.refresh_list(MediaKind::Anime).await.unwrap();

    let map = |series: &str, media_id: i64| Mapping {
        jellyfin_id: series.into(),
        media_id,
        ..mapping()
    };
    core.set_mappings("ahead", vec![map("ahead", 501)])
        .await
        .unwrap();
    core.set_mappings("behind", vec![map("behind", 502)])
        .await
        .unwrap();

    let rows = core.sync_diff().await.unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    let ahead = rows.iter().find(|r| r.series_id == "ahead").unwrap();
    assert_eq!((ahead.jellyfin_progress, ahead.anilist_progress), (2, 1));
    assert_eq!(ahead.direction, SyncDirection::Push);
    assert_eq!(ahead.status, Some(ListStatus::Current));
    let behind = rows.iter().find(|r| r.series_id == "behind").unwrap();
    assert_eq!(behind.direction, SyncDirection::Pull);

    let report = core.apply_sync(&rows).await.unwrap();
    assert_eq!((report.pushed, report.pulled, report.failed), (1, 1, 0));

    let played: Vec<String> = jellyfin
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().starts_with("/UserPlayedItems/"))
        .map(|r| r.url.path().to_owned())
        .collect();
    assert_eq!(
        played,
        ["/UserPlayedItems/b2"],
        "only the missing episode is marked"
    );

    timeout(Duration::from_secs(10), async {
        loop {
            if !saves(&anilist.received_requests().await.unwrap()).is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("push never reached AniList");
    let saved = saves(&anilist.received_requests().await.unwrap());
    assert_eq!(
        (saved[0]["mediaId"].as_i64(), saved[0]["progress"].as_u64()),
        (Some(501), Some(2))
    );
}

async fn mock_search(candidate_title: &'static str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let query = body["query"].as_str().unwrap();
            let candidate = json!({
                "id": 500, "type": "ANIME", "format": "MOVIE", "episodes": 1,
                "title": {"romaji": candidate_title}, "seasonYear": 2020, "genres": []
            });
            let data = if query.contains("Viewer") {
                json!({"Viewer": {"id": 7, "name": "eden",
                    "mediaListOptions": {"scoreFormat": "POINT_100"}}})
            } else if query.contains("Page") {
                json!({"Page": {"media": [candidate]}})
            } else {
                json!({"Media": candidate})
            };
            ResponseTemplate::new(200)
                .insert_header("X-RateLimit-Limit", "90")
                .set_body_json(json!({"data": data}))
        })
        .mount(&server)
        .await;
    server
}

fn movie() -> LibraryItem {
    LibraryItem {
        id: "m1".into(),
        kind: ItemKind::Movie,
        name: "Garden of Words".into(),
        ..series()
    }
}

#[tokio::test]
async fn weak_matches_are_guessed_kept_changeable_and_confirmable() {
    let dir = tempfile::tempdir().unwrap();
    let anilist = mock_search("The Gardens of Wonder").await;
    let core = core(dir.path(), &anilist).await;
    core.login_anilist_pin("token").await.unwrap();

    let outcome = core.auto_match(&movie()).await.unwrap();

    assert_eq!(outcome, MatchOutcome::Unsure);
    let guessed = core.mappings_for("m1").await.unwrap();
    assert_eq!(guessed[0].source, MappingSource::Guess);
    assert_eq!(guessed[0].media_id, 500);
    let reviews = core.reviews().await.unwrap();
    assert_eq!(reviews[0].candidates[0].media_id, 500);

    core.confirm_mapping("m1").await.unwrap();

    let confirmed = core.mappings_for("m1").await.unwrap();
    assert_eq!(confirmed[0].source, MappingSource::Manual);
    assert_eq!(confirmed[0].confidence, 1.0);
}

#[tokio::test]
async fn hopeless_candidates_stay_unmapped_but_count_as_tried() {
    let dir = tempfile::tempdir().unwrap();
    let anilist = mock_search("Zzyzx").await;
    let core = core(dir.path(), &anilist).await;
    core.login_anilist_pin("token").await.unwrap();

    let outcome = core.auto_match(&movie()).await.unwrap();

    assert_eq!(outcome, MatchOutcome::NoMatch);
    assert!(core.mappings_for("m1").await.unwrap().is_empty());
    assert_eq!(core.reviews().await.unwrap().len(), 1);
}

#[tokio::test]
async fn removing_a_mapping_keeps_the_title_from_being_matched_again() {
    let dir = tempfile::tempdir().unwrap();
    let anilist = mock_search("Garden of Words").await;
    let core = core(dir.path(), &anilist).await;
    core.login_anilist_pin("token").await.unwrap();
    core.auto_match(&movie()).await.unwrap();

    core.unmap("m1").await.unwrap();

    assert!(core.mappings_for("m1").await.unwrap().is_empty());
    assert_eq!(core.reviews().await.unwrap()[0].jellyfin_id, "m1");
}

fn anime(id: i64, title: &str, format: &str, episodes: u32, year: i32) -> Value {
    json!({
        "id": id, "type": "ANIME", "format": format, "episodes": episodes,
        "title": {"romaji": title}, "seasonYear": year, "genres": [], "status": "FINISHED"
    })
}

/// AniList mit Staffel 1 (1), einem Film dazwischen (2) und Staffel 2 (3).
async fn mock_franchise() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let query = body["query"].as_str().unwrap();
            let id = body["variables"]["id"].as_i64().unwrap_or(0);
            let by_id = |id: i64| match id {
                1 => anime(1, "Show", "TV", 12, 2020),
                2 => anime(2, "Show the Movie", "MOVIE", 1, 2021),
                3 => anime(3, "Show 2nd Season", "TV", 12, 2022),
                other => anime(other, "Something Else", "TV", 12, 2010),
            };
            let edge =
                |relation: &str, node: Value| json!({"relationType": relation, "node": node});
            let data = if query.contains("Viewer") {
                json!({"Viewer": {"id": 7, "name": "eden",
                    "mediaListOptions": {"scoreFormat": "POINT_100"}}})
            } else if query.contains("MediaListCollection") {
                json!({"MediaListCollection": {"hasNextChunk": false, "lists": []}})
            } else if query.contains("Page") {
                json!({"Page": {"media": [by_id(1), by_id(3)]}})
            } else if query.contains("relations") {
                let edges = match id {
                    1 => vec![edge("SEQUEL", by_id(2))],
                    2 => vec![edge("PREQUEL", by_id(1)), edge("SEQUEL", by_id(3))],
                    _ => vec![],
                };
                let mut media = by_id(id);
                media["relations"] = json!({"edges": edges});
                json!({"Media": media})
            } else {
                json!({"Media": by_id(id)})
            };
            ResponseTemplate::new(200)
                .insert_header("X-RateLimit-Limit", "90")
                .set_body_json(json!({"data": data}))
        })
        .mount(&server)
        .await;
    server
}

/// Jellyfin mit einer Serie aus zwei Staffeln zu je zwölf Folgen.
async fn mock_two_seasons() -> MockServer {
    let server = MockServer::start().await;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    Mock::given(method("GET"))
        .and(path("/System/Info/Public"))
        .respond_with(ok(json!({})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .respond_with(ok(
            json!({"AccessToken": "t", "User": {"Id": "u1", "Name": "eden"}}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items"))
        .respond_with(ok(json!({"TotalRecordCount": 1, "Items": [
            {"Id": "s1", "Name": "Show", "Type": "Series", "ProductionYear": 2020}
        ]})))
        .mount(&server)
        .await;
    let episodes: Vec<Value> = (1..=2)
        .flat_map(|season| {
            (1..=12).map(move |number| {
                json!({"Id": format!("e{season}x{number}"), "Name": "Ep", "SeriesName": "Show",
                    "ParentIndexNumber": season, "IndexNumber": number})
            })
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/Shows/s1/Episodes"))
        .respond_with(ok(json!({ "Items": episodes })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Shows/s1/Seasons"))
        .respond_with(ok(json!({"Items": [
            {"Id": "x1", "Name": "Season 1", "IndexNumber": 1},
            {"Id": "x2", "Name": "Season 2", "IndexNumber": 2}
        ]})))
        .mount(&server)
        .await;
    server
}

fn season_media(mappings: &[Mapping], season: u32) -> Vec<(i64, MappingSource)> {
    mappings
        .iter()
        .filter(|m| m.season == season)
        .map(|m| (m.media_id, m.source))
        .collect()
}

async fn franchise_core(dir: &Path) -> (Core, MockServer, MockServer) {
    let jellyfin = mock_two_seasons().await;
    let anilist = mock_franchise().await;
    let core = core(dir, &anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.login_anilist_pin("token").await.unwrap();
    (core, jellyfin, anilist)
}

#[tokio::test]
async fn every_season_gets_its_own_entry_even_across_a_movie() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _jellyfin, _anilist) = franchise_core(dir.path()).await;

    let outcome = core.auto_match(&series()).await.unwrap();

    assert_eq!(outcome, MatchOutcome::Mapped);
    let mappings = core.mappings_for("s1").await.unwrap();
    assert_eq!(season_media(&mappings, 1), vec![(1, MappingSource::Title)]);
    assert_eq!(season_media(&mappings, 2), vec![(3, MappingSource::Title)]);
    let s2 = mappings.iter().find(|m| m.season == 2).unwrap();
    assert_eq!((s2.ep_start, s2.offset), (1, 0));
}

#[tokio::test]
async fn one_season_can_be_changed_without_touching_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _jellyfin, _anilist) = franchise_core(dir.path()).await;
    core.auto_match(&series()).await.unwrap();

    core.map_season_manually(&series(), Some(2), 77, false)
        .await
        .unwrap();
    core.unmap_season("s1", 1).await.unwrap();

    let mappings = core.mappings_for("s1").await.unwrap();
    assert!(season_media(&mappings, 1).is_empty());
    assert_eq!(
        season_media(&mappings, 2),
        vec![(77, MappingSource::Manual)]
    );
}

#[tokio::test]
async fn old_mappings_are_replanned_once_and_manual_seasons_stay() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _jellyfin, _anilist) = franchise_core(dir.path()).await;
    // Stand einer älteren Version: Staffel 1 sicher, Staffel 2 landete auf dem Film.
    let old = |season: u32, media_id: i64, source: MappingSource| Mapping {
        season,
        media_id,
        source,
        confidence: 0.9,
        ..mapping()
    };
    core.set_mappings(
        "s1",
        vec![
            old(1, 1, MappingSource::Title),
            old(2, 2, MappingSource::Guess),
        ],
    )
    .await
    .unwrap();

    core.match_all(false).await.unwrap();

    let mappings = core.mappings_for("s1").await.unwrap();
    assert_eq!(season_media(&mappings, 1), vec![(1, MappingSource::Title)]);
    assert_eq!(season_media(&mappings, 2), vec![(3, MappingSource::Title)]);

    // Ein zweiter Lauf plant nicht noch einmal neu.
    core.set_mappings(
        "s1",
        vec![
            old(1, 50, MappingSource::Manual),
            old(2, 2, MappingSource::Guess),
        ],
    )
    .await
    .unwrap();
    core.match_all(false).await.unwrap();
    let mappings = core.mappings_for("s1").await.unwrap();
    assert_eq!(season_media(&mappings, 2), vec![(2, MappingSource::Guess)]);
}

#[tokio::test]
async fn a_manual_season_survives_the_upgrade_and_the_next_season_searches_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _jellyfin, _anilist) = franchise_core(dir.path()).await;
    let manual = Mapping {
        media_id: 50,
        ..mapping()
    };
    let wrong = Mapping {
        season: 2,
        media_id: 2,
        source: MappingSource::Title,
        ..mapping()
    };
    core.set_mappings("s1", vec![manual, wrong]).await.unwrap();

    core.match_all(false).await.unwrap();

    let mappings = core.mappings_for("s1").await.unwrap();
    assert_eq!(
        season_media(&mappings, 1),
        vec![(50, MappingSource::Manual)]
    );
    assert_eq!(season_media(&mappings, 2), vec![(3, MappingSource::Title)]);
}

#[tokio::test]
async fn profile_statistics_are_fetched_cached_and_cleared_on_logout() {
    let dir = tempfile::tempdir().unwrap();
    let anilist = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(|request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let data = if body["query"].as_str().unwrap().contains("statistics") {
                json!({"Viewer": {
                    "name": "eden", "siteUrl": "https://anilist.co/user/eden",
                    "bannerImage": null, "avatar": {"large": "https://img.example/a.png"},
                    "mediaListOptions": {"scoreFormat": "POINT_10"},
                    "statistics": {
                        "anime": {
                            "count": 3, "meanScore": 81.5, "standardDeviation": 6.0,
                            "minutesWatched": 2880, "episodesWatched": 120,
                            "statuses": [{"status": "COMPLETED", "count": 2},
                                {"status": "CURRENT", "count": 1}],
                            "scores": [{"score": 8, "count": 3}, {"score": 10, "count": 1},
                                {"score": 3, "count": 2}],
                            "formats": [{"format": "TV", "count": 3, "meanScore": 81.5,
                                "minutesWatched": 2880}],
                            "genres": [{"genre": "Drama", "count": 2, "meanScore": 84.0,
                                "minutesWatched": 1900}, null],
                            "releaseYears": [{"releaseYear": 2019, "count": 3, "meanScore": 81.5,
                                "minutesWatched": 2880}]
                        },
                        "manga": {"count": 1, "chaptersRead": 40, "volumesRead": 4,
                            "genres": [{"genre": "Fantasy", "count": 1, "chaptersRead": 40}]}
                    }
                }})
            } else {
                json!({"Viewer": {"id": 7, "name": "eden",
                    "mediaListOptions": {"scoreFormat": "POINT_100"}}})
            };
            ResponseTemplate::new(200)
                .insert_header("X-RateLimit-Limit", "90")
                .set_body_json(json!({"data": data}))
        })
        .mount(&anilist)
        .await;
    let core = core(dir.path(), &anilist).await;
    core.login_anilist_pin("token").await.unwrap();
    assert!(core.cached_profile().await.unwrap().is_none());

    let profile = core.refresh_profile().await.unwrap();

    assert_eq!(profile.name, "eden");
    assert_eq!(
        profile.avatar_url.as_deref(),
        Some("https://img.example/a.png")
    );
    assert_eq!(profile.anime.count, 3);
    assert_eq!(profile.anime.days_watched(), 2.0);
    assert_eq!(profile.anime.status_count(ListStatus::Completed), 2);
    // AniList reports the buckets on the user's 1 to 10 scale.
    assert_eq!(profile.anime.score_counts()[7], (80, 3));
    assert_eq!(profile.anime.score_counts()[9], (100, 1));
    assert_eq!(profile.anime.score_counts()[2], (30, 2));
    assert_eq!(profile.anime.genres[0].key, "Drama");
    assert_eq!(profile.anime.genres.len(), 1);
    assert_eq!(profile.anime.release_years[0].key, "2019");
    assert_eq!(profile.manga.genres[0].amount, 40);
    assert!(profile.fetched_at > 0);

    // Die letzte Kopie liegt im Cache und ist ohne weiteren Abruf lesbar.
    assert_eq!(core.cached_profile().await.unwrap(), Some(profile));

    // Beim Abmelden verschwindet sie mit den übrigen AniList-Daten.
    core.logout_anilist().await.unwrap();
    assert!(core.cached_profile().await.unwrap().is_none());
}

#[tokio::test]
async fn matches_show_english_titles_and_can_be_added_to_a_list() {
    let dir = tempfile::tempdir().unwrap();
    let anilist = MockServer::start().await;
    let frieren = json!({
        "id": 101, "type": "ANIME", "format": "TV", "episodes": 28, "status": "FINISHED",
        "title": {"romaji": "Sousou no Frieren", "english": "Frieren: Beyond Journey's End",
            "native": "葬送のフリーレン"}
    });
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let query = body["query"].as_str().unwrap();
            let data = if query.contains("SaveMediaListEntry") {
                json!({"SaveMediaListEntry": {"id": 900, "status": body["variables"]["status"],
                    "score": 0, "progress": 0, "media": frieren.clone()}})
            } else if query.contains("Viewer") {
                json!({"Viewer": {"id": 7, "name": "eden",
                    "mediaListOptions": {"scoreFormat": "POINT_100"}}})
            } else if query.contains("id_in") {
                json!({"Page": {"media": [frieren.clone()]}})
            } else {
                json!({"Media": frieren.clone()})
            };
            ResponseTemplate::new(200)
                .insert_header("X-RateLimit-Limit", "90")
                .set_body_json(json!({"data": data}))
        })
        .mount(&anilist)
        .await;
    let core = core(dir.path(), &anilist).await;
    core.login_anilist_pin("tok").await.unwrap();

    // A match stored by an older version carries the Romaji title.
    let old = Mapping {
        title: "Sousou no Frieren".into(),
        ..mapping()
    };
    core.set_mappings("s1", vec![old]).await.unwrap();
    core.refresh_mapping_titles().await.unwrap();
    let stored = core.mappings_for("s1").await.unwrap();
    assert_eq!(stored[0].title, "Frieren: Beyond Journey's End");

    // The matched work is not on the list yet and gets added by its ID.
    assert!(core.entry_for(101).is_none());
    let title = core
        .add_media_to_list(101, ListStatus::Planning)
        .await
        .unwrap();
    assert_eq!(title, "Frieren: Beyond Journey's End");
    let entry = core.entry_for(101).expect("the entry shows at once");
    assert_eq!(entry.status, ListStatus::Planning);
    assert_eq!(
        entry.media.title.preferred(),
        "Frieren: Beyond Journey's End"
    );
}

/// Jellyfin with one series. Each season is `(number, episodes, AniList ID on the season)`.
async fn mock_seasons(seasons: &[(u32, u32, Option<&str>)]) -> MockServer {
    mock_seasons_without(seasons, &[]).await
}

/// Like [`mock_seasons`], but the `(season, episode)` pairs in `missing` are not in the library.
async fn mock_seasons_without(
    seasons: &[(u32, u32, Option<&str>)],
    missing: &[(u32, u32)],
) -> MockServer {
    let server = MockServer::start().await;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    Mock::given(method("GET"))
        .and(path("/System/Info/Public"))
        .respond_with(ok(json!({})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .respond_with(ok(
            json!({"AccessToken": "t", "User": {"Id": "u1", "Name": "eden"}}),
        ))
        .mount(&server)
        .await;
    let episodes: Vec<Value> = seasons
        .iter()
        .flat_map(|&(season, count, _)| (1..=count).map(move |number| (season, number)))
        .filter(|episode| !missing.contains(episode))
        .map(|(season, number)| {
            {
                json!({"Id": format!("e{season}x{number}"), "Name": "Ep", "SeriesName": "Show",
                    "ParentIndexNumber": season, "IndexNumber": number})
            }
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/Shows/s1/Episodes"))
        .respond_with(ok(json!({ "Items": episodes })))
        .mount(&server)
        .await;
    let metas: Vec<Value> = seasons
        .iter()
        .map(|&(season, _, id)| {
            json!({"Id": format!("x{season}"), "Name": format!("Season {season}"),
                "IndexNumber": season, "ProviderIds": {"AniList": id}})
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/Shows/s1/Seasons"))
        .respond_with(ok(json!({ "Items": metas })))
        .mount(&server)
        .await;
    server
}

/// AniList with a chain of TV entries `(id, title, episodes)`, each the sequel of the one
/// before. The search finds the first.
async fn mock_chain(works: &'static [(i64, &'static str, u32)]) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let query = body["query"].as_str().unwrap();
            let id = body["variables"]["id"].as_i64().unwrap_or(0);
            let position = works.iter().position(|w| w.0 == id);
            let node =
                |&(id, title, episodes): &(i64, &str, u32)| anime(id, title, "TV", episodes, 2020);
            let by_id = || match position {
                Some(index) => node(&works[index]),
                None => anime(id, "Something Else", "TV", 12, 2010),
            };
            let data = if query.contains("Viewer") {
                json!({"Viewer": {"id": 7, "name": "eden",
                    "mediaListOptions": {"scoreFormat": "POINT_100"}}})
            } else if query.contains("MediaListCollection") {
                json!({"MediaListCollection": {"hasNextChunk": false, "lists": []}})
            } else if query.contains("Page") {
                json!({"Page": {"media": [node(&works[0])]}})
            } else if query.contains("relations") {
                let edges: Vec<Value> = position
                    .and_then(|index| works.get(index + 1))
                    .map(|next| json!({"relationType": "SEQUEL", "node": node(next)}))
                    .into_iter()
                    .collect();
                let mut media = by_id();
                media["relations"] = json!({"edges": edges});
                json!({"Media": media})
            } else {
                json!({"Media": by_id()})
            };
            ResponseTemplate::new(200)
                .insert_header("X-RateLimit-Limit", "90")
                .set_body_json(json!({"data": data}))
        })
        .mount(&server)
        .await;
    server
}

async fn chain_core(dir: &Path, jellyfin: &MockServer, anilist: &MockServer) -> Core {
    let core = core(dir, anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.login_anilist_pin("token").await.unwrap();
    core
}

#[tokio::test]
async fn one_long_entry_spans_many_seasons_despite_wrong_season_ids() {
    let dir = tempfile::tempdir().unwrap();
    // The plugin put the sequel's ID on season 2 and one unrelated ID on seasons 3 and 4.
    let jellyfin = mock_seasons(&[
        (1, 10, Some("100")),
        (2, 10, Some("200")),
        (3, 10, Some("300")),
        (4, 12, Some("300")),
    ])
    .await;
    let anilist = mock_chain(&[(100, "Show", 30), (200, "Show Final Arc", 12)]).await;
    let core = chain_core(dir.path(), &jellyfin, &anilist).await;

    let outcome = core.auto_match(&series()).await.unwrap();

    assert_eq!(outcome, MatchOutcome::Mapped);
    let mappings = core.mappings_for("s1").await.unwrap();
    assert_eq!(resolve_episode(&mappings, 1, 1), Some((100, 1)));
    assert_eq!(resolve_episode(&mappings, 2, 1), Some((100, 11)));
    assert_eq!(resolve_episode(&mappings, 3, 10), Some((100, 30)));
    assert_eq!(resolve_episode(&mappings, 4, 1), Some((200, 1)));
    assert_eq!(resolve_episode(&mappings, 4, 12), Some((200, 12)));
}

#[tokio::test]
async fn a_two_part_season_skips_the_episode_zero_kept_in_specials() {
    let dir = tempfile::tempdir().unwrap();
    // A later season follows, so the two-part season is complete and not just short.
    let jellyfin = mock_seasons(&[(0, 1, None), (1, 24, None), (2, 12, None)]).await;
    let anilist = mock_chain(&[
        (1, "Show", 13),
        (2, "Show Part 2", 12),
        (3, "Show Season 2", 12),
    ])
    .await;
    let core = chain_core(dir.path(), &jellyfin, &anilist).await;

    let outcome = core.auto_match(&series()).await.unwrap();

    assert_eq!(outcome, MatchOutcome::Mapped);
    let mappings = core.mappings_for("s1").await.unwrap();
    assert_eq!(resolve_episode(&mappings, 1, 1), Some((1, 2)));
    assert_eq!(resolve_episode(&mappings, 1, 12), Some((1, 13)));
    assert_eq!(resolve_episode(&mappings, 1, 13), Some((2, 1)));
    assert_eq!(resolve_episode(&mappings, 1, 24), Some((2, 12)));
    assert_eq!(resolve_episode(&mappings, 2, 1), Some((3, 1)));
}

/// The layout of a real library: a classic run split into sixteen seasons that AniList keeps
/// as one entry, then one season holding four sequel entries, its last two episodes not in
/// the library yet. The metadata plugin wrote sequel IDs on the classic seasons.
#[tokio::test]
async fn many_seasons_share_one_entry_and_one_season_splits_over_four() {
    let dir = tempfile::tempdir().unwrap();
    const CLASSIC: [u32; 16] = [
        20, 21, 22, 28, 18, 22, 20, 16, 22, 16, 7, 17, 36, 51, 26, 24,
    ];
    let wrong = ["269", "116674", "159322", "169755", "185874"];
    let mut seasons = vec![(0, 4, Some("834"))];
    for (index, count) in CLASSIC.into_iter().enumerate() {
        let id = match index {
            0..5 => wrong[index],
            _ if index % 2 == 1 => "169755",
            _ => "185874",
        };
        seasons.push((index as u32 + 1, count, Some(id)));
    }
    seasons.push((17, 48, Some("185874")));
    let jellyfin = mock_seasons(&seasons).await;
    let anilist = mock_chain(&[
        (269, "Show", 366),
        (116674, "Show: War", 13),
        (159322, "Show: War 2", 13),
        (169755, "Show: War 3", 14),
        (185874, "Show: War 4", 10),
    ])
    .await;
    let core = chain_core(dir.path(), &jellyfin, &anilist).await;

    let outcome = core.auto_match(&series()).await.unwrap();

    assert_eq!(outcome, MatchOutcome::Mapped);
    let mappings = core.mappings_for("s1").await.unwrap();
    assert!(mappings.iter().all(|m| m.source != MappingSource::Manual));
    // Many seasons, one entry: the earlier seasons add up.
    assert_eq!(resolve_episode(&mappings, 1, 1), Some((269, 1)));
    assert_eq!(resolve_episode(&mappings, 2, 1), Some((269, 21)));
    assert_eq!(resolve_episode(&mappings, 14, 1), Some((269, 266)));
    assert_eq!(resolve_episode(&mappings, 16, 24), Some((269, 366)));
    // One season, four entries, counted from the first episode of the first.
    assert_eq!(resolve_episode(&mappings, 17, 1), Some((116674, 1)));
    assert_eq!(resolve_episode(&mappings, 17, 13), Some((116674, 13)));
    assert_eq!(resolve_episode(&mappings, 17, 14), Some((159322, 1)));
    assert_eq!(resolve_episode(&mappings, 17, 27), Some((169755, 1)));
    assert_eq!(resolve_episode(&mappings, 17, 41), Some((185874, 1)));
    assert_eq!(resolve_episode(&mappings, 17, 48), Some((185874, 8)));
}

#[tokio::test]
async fn an_episode_missing_inside_a_season_does_not_shift_the_next_season() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_seasons_without(&[(1, 10, None), (2, 10, None)], &[(1, 4)]).await;
    let anilist = mock_chain(&[(100, "Show", 20)]).await;
    let core = chain_core(dir.path(), &jellyfin, &anilist).await;

    core.auto_match(&series()).await.unwrap();

    let mappings = core.mappings_for("s1").await.unwrap();
    assert_eq!(resolve_episode(&mappings, 1, 10), Some((100, 10)));
    assert_eq!(resolve_episode(&mappings, 2, 1), Some((100, 11)));
}

#[tokio::test]
async fn new_matching_rules_get_one_go_at_titles_left_without_a_match() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _jellyfin, _anilist) = franchise_core(dir.path()).await;
    // Marked as tried by an earlier version, which found nothing.
    core.unmap("s1").await.unwrap();

    core.match_all(false).await.unwrap();

    assert!(!core.mappings_for("s1").await.unwrap().is_empty());

    // With the rules unchanged, a removed match stays removed.
    core.unmap("s1").await.unwrap();
    core.match_all(false).await.unwrap();
    assert!(core.mappings_for("s1").await.unwrap().is_empty());
}

/// A core that asks `github` about updates and takes itself to be installed as `install`.
async fn update_core(root: &Path, github: &MockServer, install: InstallKind) -> Core {
    let paths = Paths::under(&root.join("profile")).unwrap();
    Config::default().save(&paths.config_file()).unwrap();
    let options = CoreOptions {
        update_endpoint: Some(github.uri()),
        install_kind: Some(install),
        ..CoreOptions::default()
    };
    Core::open(paths, options).await.unwrap()
}

async fn mock_release(github: &MockServer, release: Value) {
    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release))
        .mount(github)
        .await;
}

fn release(tag: &str) -> Value {
    json!({
        "tag_name": tag,
        "html_url": format!("https://example.org/releases/{tag}"),
        "assets": [],
    })
}

#[tokio::test]
async fn only_a_newer_release_counts_as_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let current = Version::current().to_string();
    for (tag, expected) in [
        ("v99.0.0", Some("99.0.0")),
        (&*format!("v{current}"), None),
        ("v0.0.1", None),
        ("nightly", None),
    ] {
        let github = MockServer::start().await;
        mock_release(&github, release(tag)).await;
        let core = update_core(dir.path(), &github, InstallKind::Other).await;

        let update = core.check_for_update().await.unwrap();

        assert_eq!(
            update.as_ref().map(|u| u.version.to_string()).as_deref(),
            expected,
            "{tag}"
        );
        if let Some(update) = update {
            assert_eq!(update.page, "https://example.org/releases/v99.0.0");
            // Nothing can be installed for an unknown kind of copy: the user gets the page.
            assert_eq!(
                core.install_update(&update).await.unwrap(),
                UpdateOutcome::Manual {
                    command: None,
                    page: update.page.clone()
                }
            );
        }
    }
}

#[tokio::test]
async fn a_failing_update_check_is_an_error_not_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&github)
        .await;
    let core = update_core(dir.path(), &github, InstallKind::Other).await;

    assert!(matches!(
        core.check_for_update().await,
        Err(CoreError::Download(_))
    ));
}

/// The release tag carries a PKGBUILD of its version, so a pacman copy needs nothing beyond
/// the release itself.
#[tokio::test]
async fn a_pacman_copy_is_offered_the_release() {
    let dir = tempfile::tempdir().unwrap();
    let github = MockServer::start().await;
    mock_release(&github, release("v99.0.0")).await;
    let pacman = InstallKind::Pacman {
        package: "musubi".to_owned(),
    };
    let core = update_core(dir.path(), &github, pacman).await;

    let update = core.check_for_update().await.unwrap();

    assert_eq!(
        update.map(|u| u.version.to_string()).as_deref(),
        Some("99.0.0")
    );
}

/// Packs a release archive whose `install.sh` only records the prefix it was given, and
/// serves it with `checksum` as its published checksum (`None` for the real one).
async fn mock_archive(root: &Path, github: &MockServer, checksum: Option<&str>) {
    let name = "musubi-99.0.0-x86_64-linux";
    let tree = root.join("tree").join(name);
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(
        tree.join("install.sh"),
        "#!/bin/sh\nset -eu\n[ \"$1\" = --prefix ]\nmkdir -p \"$2\"\necho new > \"$2/installed\"\n",
    )
    .unwrap();
    let archive = root.join("archive.tar.gz");
    let run = |program: &str, args: &[&std::ffi::OsStr]| {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{program} failed");
        String::from_utf8(output.stdout).unwrap()
    };
    run(
        "tar",
        &[
            "-czf".as_ref(),
            archive.as_ref(),
            "-C".as_ref(),
            root.join("tree").as_ref(),
            name.as_ref(),
        ],
    );
    let real = run("sha256sum", &[archive.as_ref()]);
    let real = real.split_whitespace().next().unwrap().to_owned();
    let file = format!("{name}.tar.gz");
    mock_release(
        github,
        json!({
            "tag_name": "v99.0.0",
            "html_url": "https://example.org/releases/v99.0.0",
            "assets": [
                { "name": file, "browser_download_url": format!("{}/dl/{file}", github.uri()) },
                {
                    "name": format!("{file}.sha256"),
                    "browser_download_url": format!("{}/dl/{file}.sha256", github.uri()),
                },
            ],
        }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path(format!("/dl/{file}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(std::fs::read(&archive).unwrap()))
        .mount(github)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/dl/{file}.sha256")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!("{}  {file}\n", checksum.unwrap_or(&real))),
        )
        .mount(github)
        .await;
}

#[tokio::test]
async fn a_script_install_updates_itself_from_the_release_archive() {
    let dir = tempfile::tempdir().unwrap();
    let github = MockServer::start().await;
    mock_archive(dir.path(), &github, None).await;
    // A prefix with a space, as install.sh has to cope with.
    let prefix = dir.path().join("my apps");
    let install = InstallKind::Script {
        prefix: prefix.clone(),
    };
    let core = update_core(dir.path(), &github, install).await;

    let update = core.check_for_update().await.unwrap().expect("an update");
    let outcome = core.install_update(&update).await.unwrap();

    assert_eq!(outcome, UpdateOutcome::Installed);
    assert_eq!(
        std::fs::read_to_string(prefix.join("installed")).unwrap(),
        "new\n"
    );
}

#[tokio::test]
async fn an_archive_that_fails_its_checksum_is_not_installed() {
    let dir = tempfile::tempdir().unwrap();
    let github = MockServer::start().await;
    mock_archive(dir.path(), &github, Some(&"0".repeat(64))).await;
    let prefix = dir.path().join("prefix");
    let install = InstallKind::Script {
        prefix: prefix.clone(),
    };
    let core = update_core(dir.path(), &github, install).await;

    let update = core.check_for_update().await.unwrap().expect("an update");
    let result = core.install_update(&update).await;

    assert!(matches!(result, Err(CoreError::Update(_))), "{result:?}");
    assert!(!prefix.join("installed").exists());
}

// Downloads -------------------------------------------------------------------------------

use musubi_core::domain::{Download, DownloadState, Episode};

/// SHA-256 of `0123456789`.
const DIGITS_SHA256: &str = "84d89877f0d4041efb6bf91a16f0248f2fd573e6af05c19f96bedb9f882f7882";

fn show_episode(id: &str, number: u32) -> Episode {
    Episode {
        id: id.into(),
        series_id: "s1".into(),
        series_name: "Show".into(),
        season_number: 1,
        number,
        name: format!("Ep {number}"),
        overview: None,
        runtime_secs: None,
        played: false,
        position_secs: 0,
        has_image: false,
        german: None,
    }
}

/// Jellyfin that describes `e1` as a 10-byte `mkv` with one external subtitle.
async fn download_server() -> MockServer {
    let jellyfin = mock_jellyfin().await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaSources": [{
                "Id": "ms1", "Size": 10, "Container": "mkv",
                "MediaStreams": [
                    {"Type": "Subtitle", "Index": 2, "Codec": "ass", "Language": "eng", "IsExternal": true}
                ]
            }]
        })))
        .mount(&jellyfin)
        .await;
    Mock::given(method("GET"))
        .and(path("/Videos/e1/ms1/Subtitles/2/Stream.ass"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"[Script Info]".to_vec()))
        .mount(&jellyfin)
        .await;
    jellyfin
}

async fn download_core(dir: &Path, jellyfin: &MockServer) -> (Core, MockServer) {
    let anilist = mock_anilist(json!([])).await;
    let core = core(dir, &anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    (core, anilist)
}

/// Waits until the download of `e1` satisfies `done`.
async fn wait_download(core: &Core, done: impl Fn(&Download) -> bool) -> Download {
    timeout(Duration::from_secs(15), async {
        loop {
            if let Some(found) = core
                .downloads()
                .await
                .unwrap()
                .into_iter()
                .find(|d| d.item_id == "e1")
                .filter(|d| done(d))
            {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("download never got there")
}

fn ranges(requests: &[Request]) -> Vec<Option<String>> {
    requests
        .iter()
        .filter(|r| r.url.path() == "/Items/e1/Download")
        .map(|r| {
            r.headers
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        })
        .collect()
}

#[tokio::test]
async fn a_download_lands_complete_with_checksum_and_subtitles() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"v1\"")
                .set_body_bytes(b"0123456789".to_vec()),
        )
        .mount(&jellyfin)
        .await;
    let (core, _anilist) = download_core(dir.path(), &jellyfin).await;

    let queued = core
        .download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    assert_eq!(queued, 1);
    let done = wait_download(&core, |d| d.state == DownloadState::Done).await;

    let expected = core
        .download_folder()
        .join("Show/Season 01/Show - S01E01 - Ep 1.mkv");
    assert_eq!(done.path, expected);
    assert_eq!(std::fs::read(&done.path).unwrap(), b"0123456789");
    assert!(!done.part_path().exists());
    assert_eq!(done.sha256.as_deref(), Some(DIGITS_SHA256));
    assert_eq!((done.size, done.received), (Some(10), 10));
    assert_eq!(done.subtitles.len(), 1);
    assert_eq!(
        done.subtitles[0].path,
        expected.with_file_name("Show - S01E01 - Ep 1.eng.ass")
    );
    assert_eq!(
        std::fs::read(&done.subtitles[0].path).unwrap(),
        b"[Script Info]"
    );
    assert!(core.verify_download("e1").await.unwrap());

    // Asking again for a file that is already here changes nothing.
    let again = core
        .download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    assert_eq!(again, 0);
}

#[tokio::test]
async fn a_broken_off_download_continues_where_it_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    // The first attempt breaks off after six of the ten bytes.
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"v1\"")
                .set_body_bytes(b"012345".to_vec()),
        )
        .up_to_n_times(1)
        .mount(&jellyfin)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .and(wiremock::matchers::header("range", "bytes=6-"))
        .and(wiremock::matchers::header("if-range", "\"v1\""))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("Content-Range", "bytes 6-9/10")
                .insert_header("ETag", "\"v1\"")
                .set_body_bytes(b"6789".to_vec()),
        )
        .mount(&jellyfin)
        .await;
    let (core, _anilist) = download_core(dir.path(), &jellyfin).await;

    core.download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    let waiting = wait_download(&core, |d| matches!(d.state, DownloadState::Retrying { .. })).await;
    assert_eq!(waiting.received, 6, "the partial file is kept");
    assert_eq!(waiting.fraction(), Some(0.6));

    // Retrying by hand skips the wait.
    core.resume_download("e1").await.unwrap();
    let done = wait_download(&core, |d| d.state == DownloadState::Done).await;

    assert_eq!(std::fs::read(&done.path).unwrap(), b"0123456789");
    assert_eq!(
        done.sha256.as_deref(),
        Some(DIGITS_SHA256),
        "the checksum covers the bytes from both attempts"
    );
    let requests = jellyfin.received_requests().await.unwrap();
    assert_eq!(ranges(&requests), [None, Some("bytes=6-".to_owned())]);
}

#[tokio::test]
async fn a_file_that_changed_on_the_server_is_fetched_whole_again() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"v1\"")
                .set_body_bytes(b"012345".to_vec()),
        )
        .up_to_n_times(1)
        .mount(&jellyfin)
        .await;
    // The resume finds a new version, so the server ignores the range.
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"v2\"")
                .set_body_bytes(b"abcdefghij".to_vec()),
        )
        .mount(&jellyfin)
        .await;
    let (core, _anilist) = download_core(dir.path(), &jellyfin).await;

    core.download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    wait_download(&core, |d| matches!(d.state, DownloadState::Retrying { .. })).await;
    core.resume_download("e1").await.unwrap();
    let done = wait_download(&core, |d| d.state == DownloadState::Done).await;

    assert_eq!(std::fs::read(&done.path).unwrap(), b"abcdefghij");
    assert_eq!(done.etag.as_deref(), Some("\"v2\""));
}

#[tokio::test]
async fn disabled_downloads_and_the_size_limit_stop_with_a_reason() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&jellyfin)
        .await;
    let (core, _anilist) = download_core(dir.path(), &jellyfin).await;

    core.download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    let failed = wait_download(&core, |d| matches!(d.state, DownloadState::Failed(_))).await;
    let DownloadState::Failed(reason) = failed.state else {
        unreachable!()
    };
    assert!(reason.contains("Allow media downloading"), "{reason}");

    // A limit below the file's size stops it before the server is even asked.
    core.set_download_limit(Some(5)).unwrap();
    core.resume_download("e1").await.unwrap();
    let failed = wait_download(
        &core,
        |d| matches!(&d.state, DownloadState::Failed(r) if !r.contains("Allow")),
    )
    .await;
    assert!(
        matches!(&failed.state, DownloadState::Failed(r) if r.contains("limit")),
        "{:?}",
        failed.state
    );
}

#[tokio::test]
async fn a_running_download_pauses_and_is_removed_with_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(30))
                .set_body_bytes(b"0123456789".to_vec()),
        )
        .mount(&jellyfin)
        .await;
    let (core, _anilist) = download_core(dir.path(), &jellyfin).await;

    core.download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    wait_download(&core, |d| d.state == DownloadState::Active).await;
    core.pause_download("e1").await.unwrap();
    let paused = wait_download(&core, |d| d.state == DownloadState::Paused).await;

    core.remove_download("e1").await.unwrap();
    assert!(core.downloads().await.unwrap().is_empty());
    assert!(!paused.part_path().exists());
    assert!(
        !core.download_folder().join("Show").exists(),
        "empty folders go too"
    );
}

#[tokio::test]
async fn a_damaged_file_is_caught_by_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
        .mount(&jellyfin)
        .await;
    let (core, _anilist) = download_core(dir.path(), &jellyfin).await;
    core.download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    let done = wait_download(&core, |d| d.state == DownloadState::Done).await;

    std::fs::write(&done.path, b"0123456780").unwrap();

    assert!(!core.verify_download("e1").await.unwrap());
    let damaged = wait_download(&core, |d| matches!(d.state, DownloadState::Failed(_))).await;
    assert!(
        matches!(&damaged.state, DownloadState::Failed(r) if r.contains("damaged")),
        "{:?}",
        damaged.state
    );
}

#[tokio::test]
async fn watched_downloads_can_be_cleared_in_one_go() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
        .mount(&jellyfin)
        .await;
    let (core, _anilist) = download_core(dir.path(), &jellyfin).await;
    core.download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    let done = wait_download(&core, |d| d.state == DownloadState::Done).await;

    // Not watched yet: nothing goes.
    assert_eq!(core.remove_watched_downloads().await.unwrap(), 0);
    Mock::given(method("GET"))
        .and(path("/Shows/s1/Episodes"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"Items": [episode("e1", 1, true, 0)]})),
        )
        .with_priority(1)
        .mount(&jellyfin)
        .await;

    assert_eq!(core.remove_watched_downloads().await.unwrap(), 1);
    assert!(core.downloads().await.unwrap().is_empty());
    assert!(!done.path.exists());
}

/// Downloads `e1` and waits until it is complete.
async fn downloaded_core(
    dir: &Path,
    jellyfin: &MockServer,
    anilist: &MockServer,
) -> (Core, Arc<ScriptedPlayer>) {
    Mock::given(method("GET"))
        .and(path("/Items/e1/Download"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
        .mount(jellyfin)
        .await;
    let player = Arc::new(ScriptedPlayer::default());
    let core = core_with_player(dir, anilist, Some(player.clone())).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.download_episodes(&series(), &[show_episode("e1", 1)])
        .await
        .unwrap();
    wait_download(&core, |d| d.state == DownloadState::Done).await;
    (core, player)
}

/// Plays to the end with the scripted player: pause, then go on to the end.
async fn watch_to_the_end(core: &Core) {
    let mut events = core.subscribe();
    core.player_command(PlayerCommand::TogglePause)
        .await
        .unwrap();
    wait_event(
        &mut events,
        |e| matches!(e, CoreEvent::Playback(s) if s.paused),
    )
    .await;
    core.player_command(PlayerCommand::TogglePause)
        .await
        .unwrap();
    wait_event(&mut events, |e| matches!(e, CoreEvent::PlaybackEnded)).await;
}

fn user_data(requests: &[Request]) -> Vec<Value> {
    requests
        .iter()
        .filter(|r| r.url.path() == "/UserItems/e1/UserData")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[tokio::test]
async fn a_downloaded_episode_plays_from_disk_and_still_counts() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    Mock::given(method("POST"))
        .and(path("/UserItems/e1/UserData"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([])).await;
    let (core, player) = downloaded_core(dir.path(), &jellyfin, &anilist).await;
    core.login_anilist_pin("anilist-token").await.unwrap();
    core.set_mappings("s1", vec![mapping()]).await.unwrap();
    let mut events = core.subscribe();

    core.play(&series(), Some("e1")).await.unwrap();
    wait_event(&mut events, |e| matches!(e, CoreEvent::Playback(_))).await;
    {
        let opened = player.opened.lock().unwrap();
        let first = &opened[0].first;
        let url = first.url.expose_secret();
        assert!(url.starts_with("file:///"), "{url}");
        assert!(url.ends_with("Show%20-%20S01E01%20-%20Ep%201.mkv"), "{url}");
        assert_eq!(first.subtitles.len(), 1);
        assert!(first.subtitles[0].url.expose_secret().ends_with(".eng.ass"));
    }
    watch_to_the_end(&core).await;

    let sent = timeout(Duration::from_secs(10), async {
        loop {
            let sent = user_data(&jellyfin.received_requests().await.unwrap());
            if sent.iter().any(|b| b["Played"] == true) {
                return sent;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("Jellyfin never heard that the episode was watched");
    assert_eq!(sent.last().unwrap()["PlaybackPositionTicks"], 0);

    let requests = jellyfin.received_requests().await.unwrap();
    let count = |p: &str| requests.iter().filter(|r| r.url.path() == p).count();
    assert_eq!(
        count("/Items/e1/PlaybackInfo"),
        1,
        "only asked once, to download"
    );
    assert_eq!(
        count("/Sessions/Playing"),
        0,
        "a local file is not streamed"
    );

    // AniList counts the episode as always.
    timeout(Duration::from_secs(10), async {
        while saves(&anilist.received_requests().await.unwrap()).is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("AniList was never updated");
    assert_eq!(
        saves(&anilist.received_requests().await.unwrap())[0]["progress"],
        1
    );
}

#[tokio::test]
async fn without_the_server_downloads_play_and_progress_waits_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = download_server().await;
    let anilist = mock_anilist(json!([])).await;
    let (core, player) = downloaded_core(dir.path(), &jellyfin, &anilist).await;
    // The library was loaded once while online, so it is cached.
    Mock::given(method("GET"))
        .and(path("/Items"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "TotalRecordCount": 1,
            "Items": [{"Id": "s1", "Name": "Show", "Type": "Series"}]
        })))
        .mount(&jellyfin)
        .await;
    core.library(&musubi_core::domain::LibraryQuery::default())
        .await
        .unwrap();

    // The server goes away: everything answers 503 from now on.
    jellyfin.reset().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&jellyfin)
        .await;

    let rows = core.episodes("s1").await.unwrap();
    assert_eq!(rows.len(), 1, "the title page shows the downloaded episode");
    let title = core.library_item("s1").await.unwrap();
    assert_eq!(title.name, "Show", "the title page opens from the cache");
    assert!(
        core.library_item("s9").await.is_err(),
        "an unknown title stays unknown"
    );
    assert_eq!(rows[0].episode.id, "e1");
    let local = core.downloaded_titles().await.unwrap();
    let names: Vec<&str> = local.iter().map(|r| r.item.name.as_str()).collect();
    assert_eq!(names, ["Show"], "one title, however many episodes");

    let mut events = core.subscribe();
    core.play(&series(), None).await.unwrap();
    wait_event(&mut events, |e| matches!(e, CoreEvent::Playback(_))).await;
    assert!(
        player.opened.lock().unwrap()[0]
            .first
            .url
            .expose_secret()
            .starts_with("file:///")
    );
    watch_to_the_end(&core).await;
    assert!(
        core.send_offline_progress().await.is_err(),
        "still unreachable"
    );
    let rows = core.episodes("s1").await.unwrap();
    assert!(rows[0].episode.played, "watched offline shows as watched");

    // Back online, the state goes out and is forgotten.
    jellyfin.reset().await;
    Mock::given(method("POST"))
        .and(path("/UserItems/e1/UserData"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&jellyfin)
        .await;
    assert_eq!(core.send_offline_progress().await.unwrap(), 1);
    let sent = user_data(&jellyfin.received_requests().await.unwrap());
    assert_eq!(sent.last().unwrap()["Played"], true);
    assert_eq!(core.send_offline_progress().await.unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn release_notes_reach_from_the_last_seen_version_to_this_one() {
    let dir = tempfile::tempdir().unwrap();
    let github = MockServer::start().await;
    let current = Version::current().to_string();
    Mock::given(method("GET"))
        .and(path("/releases"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"tag_name": "v0.1.0", "body": "old"},
            {"tag_name": "v99.0.0", "body": "future"},
            {"tag_name": format!("v{current}"), "body": "now"},
            {"tag_name": "v0.2.0", "body": null},
            {"tag_name": "nightly", "body": "no version"},
        ])))
        .mount(&github)
        .await;
    let core = update_core(dir.path(), &github, InstallKind::Other).await;

    let texts = |notes: Vec<musubi_core::ReleaseNotes>| -> Vec<(String, String)> {
        notes
            .into_iter()
            .map(|n| (n.version.to_string(), n.text))
            .collect()
    };
    let now = (current, "now".to_owned());
    let since = Version::parse("0.1.0");
    assert_eq!(
        texts(core.release_notes(since).await.unwrap()),
        [now.clone(), ("0.2.0".to_owned(), String::new())]
    );
    assert_eq!(texts(core.release_notes(None).await.unwrap()), [now]);
}

#[tokio::test]
async fn kura_is_connected_by_key_and_remembered() {
    let server = MockServer::start().await;
    let status = |role: &str| {
        ResponseTemplate::new(200).set_body_json(json!({
            "user": {"id": 1, "name": "eden", "role": role}, "sites": ["aniworld"],
        }))
    };
    let first = Mock::given(path("/api/v1/status"))
        .respond_with(status("user"))
        .mount_as_scoped(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/requests"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 1})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"queued": 3})))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let open = || async {
        Core::open(Paths::under(dir.path()).unwrap(), CoreOptions::default())
            .await
            .unwrap()
    };
    let core = open().await;
    let account = core
        .connect_kura(&server.uri(), &SecretString::from(" kura_key "))
        .await
        .unwrap();
    assert!(!account.admin);
    let config = std::fs::read_to_string(core.paths().config_file()).unwrap();
    assert!(!config.contains("kura_key"), "the key is no setting");

    // The next start knows the account without asking.
    let core = open().await;
    assert_eq!(core.auth_status().kura, Some(account));
    let order = KuraOrder {
        site: KuraSite::aniworld(),
        slug: "show".into(),
        pick: KuraPick {
            all: true,
            ..KuraPick::default()
        },
        language: None,
    };
    assert_eq!(
        core.kura_order(&order).await.unwrap(),
        KuraOrdered::Requested
    );

    // Made an admin meanwhile: downloads start without a request.
    drop(first);
    Mock::given(path("/api/v1/status"))
        .respond_with(status("admin"))
        .mount(&server)
        .await;
    core.kura_sites().await.unwrap();
    assert_eq!(
        core.kura_order(&order).await.unwrap(),
        KuraOrdered::Queued(3)
    );

    core.disconnect_kura().await.unwrap();
    assert_eq!(open().await.auth_status().kura, None);
    assert!(matches!(
        core.kura_queue().await,
        Err(CoreError::NotLoggedIn(Service::Kura))
    ));
}

#[tokio::test]
async fn a_refused_kura_key_is_not_kept() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::under(dir.path()).unwrap(), CoreOptions::default())
        .await
        .unwrap();
    let result = core
        .connect_kura(&server.uri(), &SecretString::from("wrong"))
        .await;
    assert!(result.is_err());
    assert!(core.auth_status().kura.is_none());
    assert!(core.config().kura.url.is_none());
}

fn show_item(id: &str, extra: Value) -> Value {
    let mut item = json!({
        "Id": id, "Name": id, "Type": "Series", "Genres": ["Animation", "Drama"],
        "BackdropImageTags": ["b"], "ChildCount": 2, "RecursiveItemCount": 24
    });
    item.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    item
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trailer_plays_without_telling_jellyfin_or_anilist() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    Mock::given(path("/Items/s1/LocalTrailers"))
        .respond_with(ok(
            json!([{"Id": "t1", "Name": "Trailer", "Type": "Trailer"}]),
        ))
        .mount(&jellyfin)
        .await;
    Mock::given(path("/Items/s2/LocalTrailers"))
        .respond_with(ok(json!([])))
        .mount(&jellyfin)
        .await;
    Mock::given(path("/Items/t1/PlaybackInfo"))
        .respond_with(ok(
            json!({"MediaSources": [{"Id": "ms", "SupportsDirectStream": true}]}),
        ))
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([])).await;
    let player = Arc::new(ScriptedPlayer::default());
    let core = core_with_player(dir.path(), &anilist, Some(player.clone())).await;
    let mut events = core.subscribe();
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();
    core.set_mappings("s1", vec![mapping()]).await.unwrap();

    assert!(core.play_trailer("s2", "Other").await.is_err());
    assert!(!core.is_playing());

    core.play_trailer("s1", "Show").await.unwrap();
    assert!(core.is_playing());
    {
        let opened = player.opened.lock().unwrap();
        assert_eq!(opened[0].first.title, "Show · Trailer");
        assert!(opened[0].first.url.expose_secret().contains("/Videos/t1/"));
    }
    // The script pauses, then plays to the very end.
    for _ in 0..2 {
        core.player_command(PlayerCommand::TogglePause)
            .await
            .unwrap();
    }
    wait_event(&mut events, |e| matches!(e, CoreEvent::PlaybackEnded)).await;
    assert!(!core.is_playing());

    let reports = jellyfin
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| {
            let path = r.url.path();
            path.starts_with("/Sessions/") || path.starts_with("/UserPlayedItems/")
        })
        .count();
    assert_eq!(reports, 0);
    assert!(core.pending_writes().await.unwrap().is_empty());
}

#[tokio::test]
async fn home_shows_its_shelves_even_without_the_favorites_or_a_genre() {
    let dir = tempfile::tempdir().unwrap();
    let jellyfin = mock_jellyfin().await;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    let next = json!({"Id": "e1", "Type": "Episode", "SeriesId": "s1", "SeriesName": "Show"});
    for (route, body) in [
        (
            "/UserViews",
            json!({"Items": [{"Id": "films", "Name": "Filme"}, {"Id": "ani", "Name": "Anime"}]}),
        ),
        ("/UserItems/Resume", json!({"Items": []})),
        ("/Shows/NextUp", json!({"Items": [next]})),
        ("/Items/Latest", json!([show_item("s1", json!({}))])),
    ] {
        Mock::given(path(route))
            .respond_with(ok(body))
            .mount(&jellyfin)
            .await;
    }
    Mock::given(path("/Items"))
        .and(query_param("sortBy", "Random"))
        .respond_with(ok(json!({"Items": [
            show_item("s1", json!({"LocalTrailerCount": 1, "RemoteTrailers": [{"Url": "https://y/1"}]})),
            show_item("s2", json!({"RemoteTrailers": [{"Url": "file:///etc"}, {"Url": "https://y/2"}]})),
            show_item("s3", json!({"Type": "Movie"})),
        ]})))
        .mount(&jellyfin)
        .await;
    // Favorites and genres.
    Mock::given(path("/Items"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&jellyfin)
        .await;
    let anilist = mock_anilist(json!([])).await;
    let core = core(dir.path(), &anilist).await;
    core.login_jellyfin(&jellyfin.uri(), "eden", &SecretString::from("pw"))
        .await
        .unwrap();

    let shelves = core.home().await.unwrap();
    assert_eq!(shelves.continue_watching.len(), 1);
    assert_eq!(shelves.latest.len(), 1);
    assert!(shelves.favorites.is_empty());

    let showcase = core.showcase().await.unwrap();
    assert!(showcase.genres.is_empty());
    let trailers: Vec<Option<Trailer>> =
        showcase.banner.iter().map(|f| f.trailer.clone()).collect();
    assert_eq!(
        trailers,
        [
            Some(Trailer::File),
            Some(Trailer::Web("https://y/2".into())),
            None
        ]
    );
    let counts: Vec<_> = showcase
        .banner
        .iter()
        .map(|f| (f.seasons, f.episodes))
        .collect();
    assert_eq!(
        counts,
        [(Some(2), Some(24)), (Some(2), Some(24)), (None, None)]
    );
    let requests = jellyfin.received_requests().await.unwrap();
    let draw = requests
        .iter()
        .find(|r| r.url.query().is_some_and(|q| q.contains("sortBy=Random")))
        .unwrap();
    assert!(draw.url.query().unwrap().contains("parentId=ani"));
}

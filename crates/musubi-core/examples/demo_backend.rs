//! Lokale Attrappen von Jellyfin und AniList, um die GUI ohne echte Server zu starten.
//!
//! ```text
//! cargo run -p musubi-core --example demo_backend
//! ```
//! Gibt die URLs aus und läuft, bis es beendet wird. Jedes Passwort wird akzeptiert.
//!
//! Mit `--login` meldet es zusätzlich das Profil unter den üblichen XDG-Pfaden an beiden Attrappen
//! an. Zusammen mit eigenen `XDG_*`-Verzeichnissen startet die GUI so direkt mit Inhalt, etwa für
//! Bildschirmfotos.
//!
//! With `--update` it also stands in for GitHub and announces a newer release. Point
//! `MUSUBI_DEV_UPDATE_ENDPOINT` at the printed `UPDATE` URL to see the update button.
//!
//! With `--large` the library lists its shows a hundred times over, for scrolling and speed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const SHOWS: [(&str, &str, i32, u32, &str); 6] = [
    (
        "s-frieren",
        "Frieren: Beyond Journey's End",
        2023,
        28,
        "Ended",
    ),
    ("s-mob", "Mob Psycho 100", 2016, 12, "Ended"),
    ("s-apoth", "The Apothecary Diaries", 2023, 24, "Continuing"),
    ("s-hxh", "Hunter x Hunter", 2011, 148, "Ended"),
    ("s-bocchi", "Bocchi the Rock!", 2022, 12, "Ended"),
    (
        "s-unknown",
        "A Very Obscure Local Recording",
        2001,
        3,
        "Ended",
    ),
];

/// Adresse der Jellyfin-Attrappe, die auch die Cover für AniList ausliefert.
static IMAGE_BASE: OnceLock<String> = OnceLock::new();

/// Titles marked as Jellyfin favorites; the heart on a title page changes them.
static FAVORITES: LazyLock<Mutex<BTreeSet<String>>> =
    LazyLock::new(|| Mutex::new(BTreeSet::from(["s-frieren".to_owned()])));

fn is_favorite(id: &str) -> bool {
    FAVORITES
        .lock()
        .is_ok_and(|favorites| favorites.contains(id))
}

/// Episodes and movies the user marked, over what the demo starts with.
static PLAYED: LazyLock<Mutex<BTreeMap<String, bool>>> = LazyLock::new(Mutex::default);

fn is_played(id: &str, at_first: bool) -> bool {
    let marked = PLAYED.lock().ok().and_then(|all| all.get(id).copied());
    marked.unwrap_or(at_first)
}

/// Unkomprimiertes PNG, damit die Attrappe ohne Bildbibliothek auskommt.
fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (!(crc & 1)).wrapping_add(1));
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((width * height * 3 + height) as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend(pixel(x, y));
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        zlib.extend((block.len() as u16).to_le_bytes());
        zlib.extend((!(block.len() as u16)).to_le_bytes());
        zlib.extend(block);
    }
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Erfundenes Titelbild: Verlauf, Lichtkreis und Horizont, je Titel in eigenen Farben.
fn artwork(seed: &str, width: u32, height: u32) -> Vec<u8> {
    let hash = seed.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    let hue = |shift: u32| -> [f32; 3] {
        let h = ((hash >> shift) % 360) as f32 / 60.0;
        let x = 1.0 - (h % 2.0 - 1.0).abs();
        match h as u32 {
            0 => [1.0, x, 0.0],
            1 => [x, 1.0, 0.0],
            2 => [0.0, 1.0, x],
            3 => [0.0, x, 1.0],
            4 => [x, 0.0, 1.0],
            _ => [1.0, 0.0, x],
        }
    };
    let (top, bottom) = (hue(0), hue(9));
    let (cx, cy) = (
        0.25 + (hash % 50) as f32 / 100.0,
        0.2 + ((hash >> 5) % 30) as f32 / 100.0,
    );
    let horizon = 0.58 + ((hash >> 12) % 20) as f32 / 100.0;
    png(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let aspect = width as f32 / height as f32;
        let distance = (((u - cx) * aspect).powi(2) + (v - cy).powi(2)).sqrt();
        let glow = (1.0 - distance / 0.42).clamp(0.0, 1.0).powi(2) * 0.55;
        let ground = if v > horizon + (u * 9.0).sin() * 0.03 {
            0.45
        } else {
            1.0
        };
        let mut rgb = [0u8; 3];
        for i in 0..3 {
            let sky = top[i] * (1.0 - v) * 0.55 + bottom[i] * v * 0.5 + 0.10;
            rgb[i] = (((sky + glow) * ground).clamp(0.0, 1.0) * 255.0) as u8;
        }
        rgb
    })
}

/// Twelve pictures, each with its own colour and as many bars as its number on the sheet.
fn preview_sheet(seed: &str) -> Vec<u8> {
    let base = seed.bytes().map(u32::from).sum::<u32>() * 40;
    png(1280, 540, |x, y| {
        let number = y / 180 * 4 + x / 320;
        let (x, y) = (x % 320, y % 180);
        if y > 80 && y < 100 && x > 20 && x < 20 + (number + 1) * 22 && x % 22 > 8 {
            return [255; 3];
        }
        [
            (base + number * 17) as u8,
            (number * 13 + y / 3) as u8,
            (180 - number * 11) as u8,
        ]
    })
}

fn image_response(request: &Request) -> ResponseTemplate {
    let path = request.url.path();
    let seed = path.split('/').nth(2).unwrap_or("x");
    // Like most servers for some titles: no picture of the name.
    if path.ends_with("Logo") {
        return ResponseTemplate::new(404);
    }
    let (width, height) = if path.ends_with("Primary") && !seed.contains("-e") {
        (240, 360)
    } else if path.ends_with("Square") {
        (160, 160)
    } else {
        (640, 360)
    };
    // The bar has to stay readable over the brightest and the darkest picture.
    let plain = |light: f32| {
        png(width, height, |x, _| {
            let stripe = if x / 40 % 2 == 0 { light } else { light * 0.8 };
            [stripe * 255.0, stripe * 245.0, stripe * 190.0].map(|c| c as u8)
        })
    };
    let picture = match (path.contains("Backdrop"), seed) {
        (true, "s-bocchi") => plain(1.0),
        (true, "s-mob") => plain(0.12),
        _ => artwork(&format!("{seed}{}", path.len()), width, height),
    };
    ResponseTemplate::new(200)
        .insert_header("Content-Type", "image/png")
        .set_body_bytes(picture)
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn series_json((id, name, year, episodes, status): (&str, &str, i32, u32, &str)) -> Value {
    json!({
        "Id": id, "Name": name, "Type": "Series", "ProductionYear": year, "Status": status,
        "Overview": format!("Demo overview of {name}."),
        "Genres": if year % 2 == 0 { json!(["Animation", "Sci-Fi & Fantasy", "Abenteuer", "Mecha", "Sci-Fi"]) } else { json!(["Animation", "Action & Adventure", "Drama", "Komödie", "Mystery"]) },
        "CommunityRating": 8.4, "ChildCount": 1 + episodes / 13, "RecursiveItemCount": episodes,
        // One title with a file, some with a link, the rest without a trailer.
        "LocalTrailerCount": u32::from(id == "s-frieren"),
        "RemoteTrailers": if year % 2 == 0 {
            json!([{"Url": "https://www.youtube.com/watch?v=demo"}])
        } else {
            json!([])
        },
        "ImageTags": {"Primary": "demo"}, "BackdropImageTags": ["demo"],
        "UserData": {
            "Played": id == "s-mob", "UnplayedItemCount": if id == "s-mob" { 0 } else { episodes },
            "IsFavorite": is_favorite(id),
        },
    })
}

fn films() -> Vec<Value> {
    [
        ("s-spirited", "Spirited Away", 2001),
        ("s-name", "Your Name", 2016),
        ("s-paprika", "Paprika", 2006),
    ]
    .map(|(id, name, year)| {
        json!({
            "Id": id, "Name": name, "Type": "Movie", "ProductionYear": year,
            "Overview": format!("Demo overview of {name}."), "Genres": ["Animation", "Fantasy", "Science Fiction"],
            "CommunityRating": 8.6, "RunTimeTicks": 72_000_000_000u64,
            "ImageTags": {"Primary": "demo"}, "BackdropImageTags": ["demo"],
            "UserData": {"Played": is_played(id, id == "s-name"), "IsFavorite": is_favorite(id)},
        })
    })
    .to_vec()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn episode_json(series: &str, title: &str, number: u32, position_ticks: u64) -> Value {
    json!({
        "Id": format!("{series}-e{number}"), "Name": format!("Episode {number}"), "Type": "Episode",
        "SeriesId": series, "SeriesName": title, "ParentIndexNumber": 1, "IndexNumber": number,
        "Overview": format!("Demo overview of {title}, episode {number}."),
        "ImageTags": {"Primary": "demo"},
        "RunTimeTicks": 14_400_000_000u64,
        "UserData": {
            "Played": false, "PlaybackPositionTicks": position_ticks,
            // The later the episode, the longer ago.
            "LastPlayedDate": (position_ticks > 0)
                .then(|| format!("2026-12-{:02}T20:00:00.0000000Z", 26 - number)),
        }
    })
}

/// A file name as a real library would have it. Which German track it announces depends on
/// the title, so the demo shows every case.
fn demo_path(series: &str, number: u32) -> String {
    let dub = match SHOWS.iter().position(|s| s.0 == series).unwrap_or(0) % 3 {
        0 => true,
        1 => false,
        _ => number <= 2,
    };
    let track = if dub { "German.Dub" } else { "German Sub" };
    format!("/anime/{series}/{series} - {number:02} {track}.mkv")
}

fn media_json(id: i64, title: &str, year: i32, episodes: u32) -> Value {
    // Jeder zweite Titel läuft noch und zeigt so die Airing-Ansicht.
    let airing = id % 2 == 1;
    json!({
        "id": id, "type": "ANIME", "title": {"romaji": title, "native": null}, "format": "TV",
        "status": if airing { "RELEASING" } else { "FINISHED" }, "episodes": episodes,
        "seasonYear": year, "genres": ["Fantasy"], "averageScore": 80 + id % 15,
        "coverImage": {"large": format!(
            "{}/Items/al-{id}/Images/Primary",
            IMAGE_BASE.get().map_or("", String::as_str)
        )},
        "description": format!("AniList description of {title}."),
        "nextAiringEpisode": airing.then(|| json!({
            "airingAt": unix_now() + 90_000 * id, "episode": episodes.min(8)
        })),
    })
}

fn entry_json(
    id: i64,
    media_id: i64,
    title: &str,
    year: i32,
    eps: u32,
    status: &str,
    progress: u32,
) -> Value {
    json!({
        "id": id, "status": status, "score": 85, "progress": progress, "repeat": 0, "priority": 0,
        "private": false, "hiddenFromStatusLists": false, "notes": "", "customLists": {"Favourites": true},
        "advancedScores": {}, "updatedAt": 0, "startedAt": {"year": 2024, "month": 3, "day": 1},
        "completedAt": {}, "media": media_json(media_id, title, year, eps)
    })
}

/// Profil mit Statistik, wie AniList es für `Viewer { statistics }` liefert.
fn profile_json() -> Value {
    let base = IMAGE_BASE.get().map_or("", String::as_str);
    let statuses = |amount: &str| -> Value {
        [("COMPLETED", 212, 78.4, 61_300), ("CURRENT", 14, 81.0, 1_900), ("PLANNING", 96, 0.0, 0),
         ("PAUSED", 9, 74.5, 1_450), ("DROPPED", 17, 52.3, 1_100), ("REPEATING", 2, 90.0, 600)]
            .iter()
            .map(|(status, count, mean, value)| json!({"status": status, "count": count, "meanScore": mean, amount: value}))
            .collect()
    };
    // AniList reports score buckets in the user's own scale, here 1 to 10.
    let scores: Vec<Value> = [
        (1, 1),
        (2, 2),
        (3, 4),
        (4, 9),
        (5, 17),
        (6, 34),
        (7, 71),
        (8, 68),
        (9, 31),
        (10, 9),
    ]
    .iter()
    .map(|(score, count)| json!({"score": score, "count": count}))
    .collect();
    let genres = |amount: &str| -> Value {
        [("Drama", 148, 78.9), ("Comedy", 131, 76.2), ("Slice of Life", 96, 79.4), ("Fantasy", 88, 77.0),
         ("Adventure", 74, 78.1), ("Sci-Fi", 59, 76.6), ("Mystery", 41, 80.2), ("Psychological", 37, 81.3),
         ("Romance", 35, 73.8), ("Sports", 22, 79.0), ("Music", 14, 82.5), ("Horror", 9, 70.4)]
            .iter()
            .map(|(genre, count, mean)| json!({"genre": genre, "count": count, "meanScore": mean, amount: count * 290}))
            .collect()
    };
    let years: Vec<Value> = (1998..=2025)
        .map(|year| json!({"releaseYear": year, "count": 3 + (year * 7 % 19), "meanScore": 70.0 + f64::from(year % 9)}))
        .collect();
    let formats = |names: &[(&str, u32)], amount: &str| -> Value {
        names
            .iter()
            .map(|(format, count)| json!({"format": format, "count": count, "meanScore": 77.0, amount: count * 260}))
            .collect()
    };
    json!({
        "id": 1, "name": "demo-user",
        "avatar": {"large": format!("{base}/Items/avatar/Images/Square")},
        "bannerImage": format!("{base}/Items/banner/Images/Backdrop"),
        "siteUrl": "https://anilist.co/user/demo-user",
        "mediaListOptions": {"scoreFormat": "POINT_10_DECIMAL"},
        "statistics": {
            "anime": {
                "count": 350, "meanScore": 76.8, "standardDeviation": 13.2,
                "minutesWatched": 66_350, "episodesWatched": 2_741,
                "statuses": statuses("minutesWatched"), "scores": scores,
                "formats": formats(&[("TV", 231), ("MOVIE", 58), ("OVA", 27), ("ONA", 21), ("SPECIAL", 9), ("TV_SHORT", 4)], "minutesWatched"),
                "genres": genres("minutesWatched"), "releaseYears": years,
            },
            "manga": {
                "count": 64, "meanScore": 81.3, "standardDeviation": 9.7,
                "chaptersRead": 4_812, "volumesRead": 391,
                "statuses": statuses("chaptersRead"), "scores": scores,
                "formats": formats(&[("MANGA", 55), ("ONE_SHOT", 6), ("NOVEL", 3)], "chaptersRead"),
                "genres": genres("chaptersRead"), "releaseYears": years,
            },
        },
    })
}

async fn jellyfin(video: Option<PathBuf>, copies: usize) -> MockServer {
    let server = MockServer::start().await;
    let _ = IMAGE_BASE.set(server.uri());
    Mock::given(method("GET"))
        .and(path("/System/Info/Public"))
        .respond_with(ok(json!({"ServerName": "Demo"})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .respond_with(ok(
            json!({"AccessToken": "demo-token", "User": {"Id": "demo", "Name": "demo"}}),
        ))
        .mount(&server)
        .await;
    // Quick Connect: approves its code by itself after a few seconds.
    let started = Arc::new(Mutex::new(SystemTime::now()));
    let state =
        |approved: bool| ok(json!({"Secret": "demo", "Code": "482913", "Authenticated": approved}));
    Mock::given(method("GET"))
        .and(path("/QuickConnect/Enabled"))
        .respond_with(ok(json!(true)))
        .mount(&server)
        .await;
    let start = Arc::clone(&started);
    Mock::given(method("POST"))
        .and(path("/QuickConnect/Initiate"))
        .respond_with(move |_: &Request| {
            *start.lock().unwrap() = SystemTime::now();
            state(false)
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/QuickConnect/Connect"))
        .respond_with(move |_: &Request| {
            let waited = started.lock().unwrap().elapsed().unwrap_or_default();
            state(waited.as_secs() >= 6)
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateWithQuickConnect"))
        .respond_with(ok(
            json!({"AccessToken": "demo-token", "User": {"Id": "demo", "Name": "demo"}}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/UserViews"))
        .respond_with(ok(json!({"Items": [
            {"Id": "lib", "Name": "Anime", "CollectionType": "tvshows"},
            {"Id": "films", "Name": "Movies", "CollectionType": "movies"},
        ]})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/UserItems/Resume"))
        .respond_with(ok(json!({"Items": [
            episode_json("s-frieren", SHOWS[0].1, 3, 7_200_000_000),
            episode_json("s-mob", SHOWS[1].1, 5, 3_000_000_000),
        ]})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Shows/NextUp"))
        .respond_with(ok(json!({"Items": [
            episode_json("s-apoth", SHOWS[2].1, 4, 0),
            episode_json("s-bocchi", SHOWS[4].1, 9, 0),
        ]})))
        .mount(&server)
        .await;
    // Built per request, so a changed favorite shows on the next load.
    let shows = || {
        SHOWS
            .iter()
            .copied()
            .map(series_json)
            .collect::<Vec<Value>>()
    };
    Mock::given(method("GET"))
        .and(path("/Items/Latest"))
        .respond_with(move |_: &Request| ok(json!(shows())))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/Items"))
        .respond_with(move |request: &Request| {
            let favorites_only = request
                .url
                .query_pairs()
                .any(|(key, value)| key == "isFavorite" && value == "true");
            let query = |name: &str| {
                request
                    .url
                    .query_pairs()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.into_owned())
            };
            // What the shelves need to know when each series was watched last.
            if query("filters").as_deref() == Some("IsPlayed") {
                let played = |series: &str, at: &str| {
                    json!({"Id": format!("{series}-e1"), "Type": "Episode", "SeriesId": series,
                           "UserData": {"Played": true, "LastPlayedDate": at}})
                };
                return ok(json!({"Items": [
                    played("s-bocchi", "2026-12-26T21:40:00.0000000Z"),
                    played("s-apoth", "2026-12-20T19:00:00.0000000Z"),
                ]}));
            }
            let genre = query("genres");
            let term = query("searchTerm").map(|term| term.to_lowercase());
            let all = match query("parentId").as_deref() {
                Some("films") => films(),
                Some(_) => shows(),
                None => [shows(), films()].concat(),
            };
            let mut shows: Vec<Value> = all
                .into_iter()
                .filter(|item| {
                    let name = item["Name"].as_str().unwrap_or_default().to_lowercase();
                    term.as_ref().is_none_or(|term| name.contains(term))
                })
                .filter(|item| !favorites_only || item["UserData"]["IsFavorite"] == true)
                .filter(|item| {
                    genre.as_ref().is_none_or(|genre| {
                        item["Genres"].as_array().is_some_and(|all| {
                            all.iter().any(|g| genre.split('|').any(|name| g == name))
                        })
                    })
                })
                .collect();
            if query("sortOrder").as_deref() == Some("Ascending") {
                shows.sort_by_key(|item| item["Name"].as_str().map(str::to_owned));
            }
            let items = vec![shows; copies].concat();
            ok(json!({"TotalRecordCount": items.len(), "Items": items}))
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/Items/s-[a-z]+$"))
        .respond_with(|request: &Request| {
            let id = request.url.path().rsplit('/').next().unwrap_or_default();
            match SHOWS.iter().find(|s| s.0 == id) {
                Some(show) => ok(series_json(*show)),
                None => ResponseTemplate::new(404),
            }
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/Items/[^/]+/LocalTrailers$"))
        .respond_with(ok(
            json!([{"Id": "trailer", "Name": "Trailer", "Type": "Trailer"}]),
        ))
        .mount(&server)
        .await;
    // Preview pictures for the seek bar: one every five seconds, twelve on a sheet.
    Mock::given(method("GET"))
        .and(path_regex("^/Items/s-[a-z]+-e[0-9]+$"))
        .respond_with(|request: &Request| {
            let id = request.url.path().rsplit('/').next().unwrap_or_default();
            ok(
                json!({"Id": id, "Type": "Episode", "Trickplay": {id: {"320": {
                    "Width": 320, "Height": 180, "TileWidth": 4, "TileHeight": 3,
                    "ThumbnailCount": 24, "Interval": 5000, "Bandwidth": 0,
                }}}}),
            )
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/Videos/[^/]+/Trickplay/320/[0-9]+.jpg$"))
        .respond_with(|request: &Request| {
            let sheet = request.url.path().rsplit('/').next().unwrap_or_default();
            ResponseTemplate::new(200).set_body_bytes(preview_sheet(sheet))
        })
        .mount(&server)
        .await;
    Mock::given(method("GET")).and(path_regex("^/Shows/[^/]+/Episodes$"))
        .respond_with(|request: &Request| {
            let series = request.url.path().split('/').nth(2).unwrap_or("x").to_owned();
            let count = SHOWS.iter().find(|s| s.0 == series).map_or(3, |s| s.3.min(12));
            let items: Vec<Value> = (1..=count).map(|n| json!({
                "Id": format!("{series}-e{n}"), "Name": format!("Episode {n}"), "SeriesName": "Demo",
                "Path": demo_path(&series, n),
                "ParentIndexNumber": if n > 8 { 2 } else { 1 }, "IndexNumber": n,
                "RunTimeTicks": 14_400_000_000u64, "ImageTags": {"Primary": "demo"},
                "Overview": format!("Demo overview of episode {n}: the party travels on and meets someone from the past."),
                "UserData": {"Played": is_played(&format!("{series}-e{n}"), n <= 2), "PlaybackPositionTicks": if n == 3 { 6_000_000_000u64 } else { 0 }}
            })).collect();
            ok(json!({"Items": items}))
        })
        .mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/UserImage"))
        .respond_with(|_: &Request| {
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "image/png")
                .set_body_bytes(artwork("a demo user", 160, 160))
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/Items/[^/]+/Images/[A-Za-z]+$"))
        .respond_with(image_response)
        .mount(&server)
        .await;
    // Downloads: the video if one was given, else filler bytes. The delay keeps a download
    // in the queue long enough to see it there.
    let file = match &video {
        Some(video) => std::fs::read(video).expect("video file is readable"),
        None => vec![0u8; 25_000_000],
    };
    Mock::given(method("GET"))
        .and(path_regex("^/Items/[^/]+/PlaybackInfo$"))
        .respond_with(ok(json!({"MediaSources": [{
            "Id": "ms", "Size": file.len(), "Container": "mkv", "MediaStreams": []
        }]})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/Items/[^/]+/Download$"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"demo\"")
                .set_delay(std::time::Duration::from_secs(4))
                .set_body_bytes(file),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST")).and(path_regex("^/Items/[^/]+/PlaybackInfo$"))
        .respond_with(ok(json!({"PlaySessionId": "ps", "MediaSources": [{"Id": "ms", "SupportsDirectStream": true}]})))
        .mount(&server).await;
    // A recap, an intro and credits, short enough to see them all in a test video of two
    // minutes.
    Mock::given(method("GET"))
        .and(path_regex("^/MediaSegments/[^/]+$"))
        .respond_with(|_: &Request| {
            let segment = |kind, start: u64, end: u64| {
                json!({"Type": kind, "StartTicks": start * 10_000_000, "EndTicks": end * 10_000_000})
            };
            ok(json!({"Items": [
                segment("Recap", 2, 12),
                segment("Intro", 14, 40),
                segment("Outro", 80, 115),
            ]}))
        })
        .mount(&server)
        .await;
    Mock::given(path_regex("^/UserFavoriteItems/[^/]+$"))
        .respond_with(|request: &Request| {
            let id = request.url.path().rsplit('/').next().unwrap_or_default();
            let favorite = request.method.as_str() == "POST";
            if let Ok(mut favorites) = FAVORITES.lock() {
                if favorite {
                    favorites.insert(id.to_owned());
                } else {
                    favorites.remove(id);
                }
            }
            ok(json!({"IsFavorite": favorite}))
        })
        .mount(&server)
        .await;
    Mock::given(path_regex("^/UserPlayedItems/[^/]+$"))
        .respond_with(|request: &Request| {
            let id = request.url.path().rsplit('/').next().unwrap_or_default();
            let played = request.method.as_str() == "POST";
            if let Ok(mut all) = PLAYED.lock() {
                all.insert(id.to_owned(), played);
            }
            ok(json!({"Played": played}))
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path_regex("^/Sessions/"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    if let Some(video) = video {
        let bytes = std::fs::read(video).expect("video file is readable");
        Mock::given(method("GET"))
            .and(path_regex("^/Videos/[^/]+/stream$"))
            .respond_with(move |request: &Request| part_of_video(&bytes, request))
            .mount(&server)
            .await;
    }
    server
}

/// Answers `Range: bytes=N-` like Jellyfin does; the player cannot seek without it.
fn part_of_video(bytes: &[u8], request: &Request) -> ResponseTemplate {
    let start = request
        .headers
        .get("range")
        .and_then(|range| range.to_str().ok())
        .and_then(|range| {
            range
                .strip_prefix("bytes=")?
                .split('-')
                .next()?
                .parse()
                .ok()
        })
        .filter(|start: &usize| *start < bytes.len());
    let response = match start {
        Some(start) => ResponseTemplate::new(206)
            .insert_header(
                "Content-Range",
                format!("bytes {start}-{}/{}", bytes.len() - 1, bytes.len()),
            )
            .set_body_bytes(&bytes[start..]),
        None => ResponseTemplate::new(200).set_body_bytes(bytes),
    };
    response
        .insert_header("Accept-Ranges", "bytes")
        .insert_header("Content-Type", "video/x-matroska")
}

async fn anilist() -> MockServer {
    let server = MockServer::start().await;
    let mut entries = vec![
        entry_json(1, 101, "Sousou no Frieren", 2023, 28, "CURRENT", 2),
        entry_json(2, 102, "Mob Psycho 100", 2016, 12, "COMPLETED", 12),
        entry_json(3, 103, "Kusuriya no Hitorigoto", 2023, 24, "PLANNING", 0),
        entry_json(4, 104, "Mob Psycho 100 II", 2019, 13, "CURRENT", 6),
        entry_json(5, 105, "Bocchi the Rock!", 2022, 8, "CURRENT", 7),
        entry_json(6, 106, "Hunter x Hunter (2011)", 2011, 148, "PAUSED", 61),
        entry_json(7, 107, "Dungeon Meshi", 2024, 24, "CURRENT", 20),
        entry_json(8, 108, "Vinland Saga", 2019, 24, "COMPLETED", 24),
        entry_json(9, 109, "Odd Taxi", 2021, 13, "COMPLETED", 13),
        entry_json(
            10,
            110,
            "Ping Pong the Animation",
            2014,
            11,
            "COMPLETED",
            11,
        ),
        entry_json(11, 111, "Sonny Boy", 2021, 12, "DROPPED", 4),
        entry_json(12, 112, "Mushishi", 2005, 26, "PLANNING", 0),
        entry_json(13, 113, "Girls Band Cry", 2024, 13, "REPEATING", 5),
    ];
    // Not scored yet and one episode to go, so episode 8 asks for a score.
    entries[4]["score"] = json!(0);
    let entries = Arc::new(Mutex::new(entries));
    let manga: Vec<Value> = [
        (21, 501, "Berserk", "CURRENT", 214),
        (22, 502, "Blue Period", "CURRENT", 48),
        (23, 503, "Yotsuba&!", "COMPLETED", 110),
        (24, 504, "Witch Hat Atelier", "PLANNING", 0),
    ]
    .into_iter()
    .map(|(id, media_id, title, status, progress)| {
        let mut entry = entry_json(id, media_id, title, 2018, 0, status, progress);
        entry["media"]["type"] = json!("MANGA");
        entry["media"]["format"] = json!("MANGA");
        entry["media"]["episodes"] = Value::Null;
        entry["media"]["nextAiringEpisode"] = Value::Null;
        entry
    })
    .collect();
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let query = body["query"].as_str().unwrap_or_default();
            let vars = &body["variables"];
            let data = if query.contains("SaveMediaListEntry") {
                let id = vars["mediaId"].as_i64().unwrap_or(0);
                let mut entries = entries.lock().unwrap();
                let entry = match entries.iter_mut().find(|e| e["media"]["id"] == id) {
                    Some(entry) => entry,
                    None => {
                        entries.push(entry_json(1000 + id, id, "New title", 2024, 12, "PLANNING", 0));
                        entries.last_mut().unwrap()
                    }
                };
                if let Some(v) = vars.get("progress") { entry["progress"] = v.clone(); }
                if let Some(v) = vars.get("status") { entry["status"] = v.clone(); }
                if let Some(v) = vars.get("scoreRaw") { entry["score"] = v.clone(); }
                if let Some(v) = vars.get("notes") { entry["notes"] = v.clone(); }
                json!({"SaveMediaListEntry": entry.clone()})
            } else if query.contains("DeleteMediaListEntry") {
                let id = vars["id"].as_i64().unwrap_or(0);
                entries.lock().unwrap().retain(|e| e["id"] != id);
                json!({"DeleteMediaListEntry": {"deleted": true}})
            } else if query.contains("UpdateUser") {
                json!({"UpdateUser": {"id": 1}})
            } else if query.contains("statistics") {
                json!({"Viewer": profile_json()})
            } else if query.contains("Viewer") {
                json!({"Viewer": {"id": 1, "name": "demo-user", "mediaListOptions": {
                    "scoreFormat": "POINT_10_DECIMAL",
                    "animeList": {"customLists": ["Favourites"], "advancedScoring": []},
                    "mangaList": {"customLists": []}
                }}})
            } else if query.contains("MediaListCollection") {
                let list = if vars["type"] == "ANIME" { entries.lock().unwrap().clone() } else { manga.clone() };
                json!({"MediaListCollection": {"hasNextChunk": false, "lists": [{"entries": list}]}})
            } else if query.contains("Page") {
                let text = vars["search"].as_str().unwrap_or_default().to_lowercase();
                let media: Vec<Value> = if text.contains("frieren") {
                    vec![media_json(101, "Frieren: Beyond Journey's End", 2023, 28)]
                } else if text.contains("mob") {
                    vec![media_json(102, "Mob Psycho 100", 2016, 12)]
                } else if text.contains("bocchi") {
                    vec![media_json(105, "Bocchi the Rock!", 2022, 8)]
                } else if text.contains("hunter") {
                    vec![media_json(201, "Hunter x Hunter", 1999, 62), media_json(202, "Hunter x Hunter", 2011, 148)]
                } else {
                    vec![media_json(301, "Something Unrelated", 2010, 26)]
                };
                json!({"Page": {"media": media}})
            } else {
                let id = vars["id"].as_i64().unwrap_or(101);
                let mut media = media_json(id, "Demo work", 2023, if id == 105 { 8 } else { 28 });
                // Finishing Bocchi the Rock! leads to a sequel that is on no list yet.
                media["relations"] = json!({"edges": if id == 105 {
                    vec![json!({"relationType": "SEQUEL",
                        "node": media_json(120, "Bocchi the Rock! 2nd Season", 2026, 12)})]
                } else {
                    vec![]
                }});
                json!({"Media": media})
            };
            ok(json!({"data": data})).insert_header("X-RateLimit-Limit", "90")
        })
        .mount(&server)
        .await;
    server
}

/// Stands in for GitHub in the update check and announces a release far ahead of any
/// real one, so the update button and badge can be seen.
async fn github() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/Koxility/musubi/releases/latest",
            "assets": [],
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/releases"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"tag_name": "v99.0.0", "body": "### Added\n\n- **From the future.** Not shown."},
            {"tag_name": concat!("v", env!("CARGO_PKG_VERSION")), "body":
                "### Added\n\n- **Demo notes.** The text of the release on GitHub, in full. \
                 With *emphasis*, `code` and [links](https://example.org) as plain words.\n\n\
                 ### Fixed\n\n- **A second section.** Every entry has a title and a text."},
            {"tag_name": "v0.7.0", "body":
                "### Added\n\n- A change in a single sentence, without a title.\n\
                 - Another one.\n\n### Changed\n\n- Something looks different now.\n\n\
                 ### Removed\n\n- Something nobody used."},
        ])))
        .mount(&server)
        .await;
    server
}

/// A Kura server with an admin's key. One download of its queue moves on with the clock.
async fn kura() -> MockServer {
    let server = MockServer::start().await;
    let title = |(id, name, ..): (&str, &str, i32, u32, &str)| {
        json!({
            "site": "aniworld", "slug": id, "title": name, "downloaded": id == "s-mob",
            "cover_url": format!("https://aniworld.to/cover/{id}.jpg"),
            "aliases": [format!("{name} (Demo)")],
        })
    };
    let titles: Vec<Value> = SHOWS.into_iter().map(title).collect();
    let more: Vec<Value> = (0..12)
        .map(|i| {
            let (_, name, year, episodes, status) = SHOWS[i % SHOWS.len()];
            let id = format!("s-more-{i}");
            let mut value = title((&id, name, year, episodes, status));
            value["title"] = json!(format!("{name} {}", i / SHOWS.len() + 2));
            value
        })
        .collect();
    let all: Vec<Value> = titles.iter().chain(&more).cloned().collect();
    let releases: Vec<Value> = all
        .iter()
        .enumerate()
        // The site has a line for each episode in each language.
        .flat_map(|(i, title)| {
            (0..if i % 3 == 0 { 6 } else { 1 }).map(move |line| {
                let language = ["german_dub", "german_sub", "english_sub"][(i + line) % 3];
                json!({
                    "site": "aniworld", "slug": title["slug"], "title": title["title"],
                    "season": i % 3, "number": i + 1 + line / 3,
                    "released": format!("24.12.2026 {:02}:05", 23 - i), "language": language,
                })
            })
        })
        .collect();
    let days: Vec<Value> = (0..7u32)
        .map(|day| {
            let entries: Vec<Value> = all
                .iter()
                .skip(day as usize)
                .step_by(2)
                .enumerate()
                .map(|(i, title)| {
                    json!({
                        "slug": title["slug"], "title": title["title"],
                        "cover_url": title["cover_url"], "season": 1, "number": i + 3,
                        "time": if i > 5 { "23:59".to_owned() } else { format!("{:02}:30", 8 + i) }, "online": day == 0 && i < 4,
                        "language": if i % 2 == 0 { "german_sub" } else { "german_dub" },
                    })
                })
                .collect();
            json!({
                "weekday": (day + 3) % 7 + 1, "date": format!("{}.12.2026", 24 + day),
                "today": day == 0, "entries": entries,
            })
        })
        .collect();
    let account = json!({"id": 1, "name": "demo", "role": "admin"});
    for (route, body) in [
        (
            "/api/v1/status",
            json!({"user": account, "sites": ["aniworld", "serienstream"]}),
        ),
        ("/api/v1/catalog/aniworld", json!(all)),
        ("/api/v1/new/aniworld", json!(more)),
        ("/api/v1/popular/aniworld", json!(all)),
        ("/api/v1/new-episodes/aniworld", json!(releases)),
        ("/api/v1/catalog/serienstream", json!([])),
        ("/api/v1/new/serienstream", json!([])),
        ("/api/v1/popular/serienstream", json!([])),
        ("/api/v1/new-episodes/serienstream", json!([])),
        ("/api/v1/calendar/aniworld", json!(days)),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ok(body))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/api/v1/cover"))
        .respond_with(|request: &Request| {
            let seed = request.url.query().unwrap_or_default();
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "image/png")
                .set_body_bytes(artwork(seed, 240, 360))
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/v1/series/aniworld/[^/]+$"))
        .respond_with(move |request: &Request| {
            let slug = request.url.path().rsplit('/').next().unwrap_or_default();
            match all.iter().find(|title| title["slug"] == slug) {
                Some(title) => ok(json!({
                    "summary": title, "seasons": [1, 2, 3, 0], "imdb_id": null,
                    "description": "A demo description that is long enough to fill a few lines, \
                                    so the dialog and the search preview look like they do \
                                    with a real title.",
                })),
                None => ResponseTemplate::new(404).set_body_json(json!({"error": "unknown title"})),
            }
        })
        .mount(&server)
        .await;
    let request = |id: i64, slug: &str, title: &str, user: &str, state: &str, picked: Value| {
        json!({
            "id": id, "user_id": 2, "user_name": user, "site": "aniworld", "slug": slug,
            "series_title": title, "picked": picked, "language": "german_sub", "state": state,
            "created_at": unix_now() - id * 86_400,
        })
    };
    let whole = json!({"all": true, "seasons": [], "episodes": []});
    let seasons = json!({"all": false, "seasons": [1, 2], "episodes": []});
    let requests = json!([
        request(1, "s-apoth", SHOWS[2].1, "guest", "open", seasons),
        request(2, "s-hxh", SHOWS[3].1, "demo", "open", whole.clone()),
        request(
            3,
            "s-bocchi",
            SHOWS[4].1,
            "guest",
            "accepted",
            whole.clone()
        ),
        request(4, "s-unknown", SHOWS[5].1, "guest", "rejected", whole),
    ]);
    Mock::given(method("GET"))
        .and(path("/api/v1/requests"))
        .respond_with(ok(requests))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/queue/view"))
        .respond_with(move |_: &Request| {
            let job = |index: usize, number: u32, state: &str, progress: f64| {
                let failed = (state == "failed").then_some("No provider has this episode");
                json!({
                    "id": index * 100 + number as usize, "series_title": SHOWS[index].1,
                    "episode": {"site": "aniworld", "slug": SHOWS[index].0, "season": 1,
                                "number": number},
                    "state": state, "progress": progress, "error": failed,
                })
            };
            ok(json!({"paused": false, "jobs": [
                job(4, 1, "done", 1.0), job(4, 2, "done", 1.0),
                job(4, 3, "running", (unix_now() % 60) as f64 / 60.0), job(4, 4, "queued", 0.0),
                job(0, 1, "queued", 0.0), job(0, 2, "queued", 0.0),
                job(1, 1, "done", 1.0), job(5, 1, "failed", 0.0),
            ]}))
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/queue"))
        .respond_with(ok(json!({"queued": 12})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path_regex("^/api/v1/requests/[0-9]+/"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    server
}

/// Logs the profile under the XDG paths in to all mock servers.
async fn login(jellyfin: &str, anilist: &str, kura: &str) {
    use musubi_core::{Core, CoreOptions, Paths};
    let paths = Paths::resolve().expect("XDG paths resolve");
    let options = CoreOptions {
        anilist_endpoint: Some(anilist.to_owned()),
        ..CoreOptions::default()
    };
    let core = Core::open(paths, options).await.expect("core opens");
    core.login_jellyfin(jellyfin, "demo", &"demo".to_owned().into())
        .await
        .expect("Jellyfin login");
    core.login_anilist_pin("demo-token")
        .await
        .expect("AniList login");
    core.connect_kura(kura, &"demo-key".to_owned().into())
        .await
        .expect("Kura connects");
    core.update_config(|c| c.ui.setup_completed = true)
        .expect("config saves");
    println!("LOGGED_IN=1");
}

#[tokio::main]
async fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let with_login = args.iter().any(|a| a == "--login");
    let with_update = args.iter().any(|a| a == "--update");
    let copies = if args.iter().any(|a| a == "--large") {
        100
    } else {
        1
    };
    args.retain(|a| !["--login", "--update", "--large"].contains(&a.as_str()));
    let video = args.first().map(PathBuf::from);
    let (jf, al) = (jellyfin(video, copies).await, anilist().await);
    let ku = kura().await;
    println!("JELLYFIN={}", jf.uri());
    println!("ANILIST={}", al.uri());
    println!("KURA={}", ku.uri());
    // Only with --update, so the app otherwise shows itself as up to date.
    let _github = if with_update {
        let github = github().await;
        println!("UPDATE={}", github.uri());
        Some(github)
    } else {
        None
    };
    if with_login {
        login(&jf.uri(), &al.uri(), &ku.uri()).await;
    }
    std::future::pending::<()>().await;
}

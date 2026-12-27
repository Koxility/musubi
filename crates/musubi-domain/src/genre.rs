//! One name per genre. Jellyfin takes them from its metadata sources, so a library has the
//! same genre in several languages, and pairs such as `Sci-Fi & Fantasy` next to both halves.

/// The name shown for a genre, and every name a server may use for it. A pair stands with
/// both of its halves.
const GENRES: [(&str, &[&str]); 18] = [
    ("Action", &["Action", "Action & Adventure"]),
    (
        "Adventure",
        &["Adventure", "Abenteuer", "Action & Adventure"],
    ),
    ("Animation", &["Animation", "Zeichentrick"]),
    ("Comedy", &["Comedy", "Komödie"]),
    ("Crime", &["Crime", "Krimi"]),
    (
        "Documentary",
        &["Documentary", "Dokumentarfilm", "Dokumentation"],
    ),
    ("Family", &["Family", "Familie"]),
    ("Fantasy", &["Fantasy", "Sci-Fi & Fantasy"]),
    ("History", &["History", "Historie", "Geschichte"]),
    ("Kids", &["Kids", "Kinder", "Children"]),
    ("Music", &["Music", "Musik"]),
    ("Mystery", &["Mystery"]),
    ("Politics", &["Politics", "Politik", "War & Politics"]),
    ("Romance", &["Romance", "Romantik", "Liebesfilm"]),
    (
        "Sci-Fi",
        &[
            "Sci-Fi",
            "Science Fiction",
            "Science-Fiction",
            "Sci-Fi & Fantasy",
        ],
    ),
    ("Sports", &["Sports", "Sport"]),
    ("TV Movie", &["TV Movie", "TV-Film"]),
    ("War", &["War", "Krieg", "Kriegsfilm", "War & Politics"]),
];

/// The genres of a title under one name each. Names nobody listed stay as they are.
pub fn shared_genres(from_server: Vec<String>) -> Vec<String> {
    let mut shared: Vec<String> = Vec::with_capacity(from_server.len());
    let mut add = |name: &str| {
        if !shared.iter().any(|known| known == name) {
            shared.push(name.to_owned());
        }
    };
    for genre in &from_server {
        let mut known = GENRES
            .iter()
            .filter(|(_, names)| names.iter().any(|name| name.eq_ignore_ascii_case(genre)))
            .peekable();
        if known.peek().is_none() {
            add(genre);
        }
        for (name, _) in known {
            add(name);
        }
    }
    shared
}

/// Every name to ask a server for, so all titles of these genres are found.
pub fn server_genres(shared: &[String]) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for genre in shared {
        match GENRES.iter().find(|(name, _)| name == genre) {
            Some((_, all)) => names.extend(*all),
            None => names.push(genre),
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(genres: &[&str]) -> Vec<String> {
        shared_genres(genres.iter().map(|g| (*g).to_owned()).collect())
    }

    #[test]
    fn languages_and_pairs_end_up_under_one_name() {
        assert_eq!(shared(&["Abenteuer", "Adventure"]), ["Adventure"]);
        assert_eq!(
            shared(&["Action & Adventure", "Komödie", "Science Fiction"]),
            ["Action", "Adventure", "Comedy", "Sci-Fi"]
        );
        assert_eq!(shared(&["Isekai", "Drama"]), ["Isekai", "Drama"]);
    }

    #[test]
    fn a_shared_name_asks_for_all_it_stands_for() {
        let wanted = ["Adventure".to_owned(), "Isekai".to_owned()];
        let asked = server_genres(&wanted);
        assert_eq!(
            asked,
            ["Adventure", "Abenteuer", "Action & Adventure", "Isekai"]
        );
        // Whatever a server name is turned into has to find it again.
        for (name, all) in GENRES {
            for raw in all {
                assert!(shared(&[raw]).contains(&name.to_owned()), "{raw}");
            }
        }
    }
}

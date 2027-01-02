//! The German audio or subtitles a file announces in its name.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GermanTrack {
    Dub,
    Sub,
}

/// Reads `German`, `German Dub` or `German Sub` from the file name of `path`. Folders are
/// ignored, since a series title may contain the word.
pub fn german_track(path: &str) -> Option<GermanTrack> {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_lowercase();
    let mut words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    while let Some(word) = words.next() {
        match word {
            "germansub" | "germansubs" | "germansubbed" => return Some(GermanTrack::Sub),
            "germandub" | "germandubbed" => return Some(GermanTrack::Dub),
            "german" => {
                return Some(match words.next() {
                    Some("sub" | "subs" | "subbed") => GermanTrack::Sub,
                    _ => GermanTrack::Dub,
                });
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_and_german_dub_are_a_dub() {
        for name in [
            "Show - 01 German.mkv",
            "Show.S01E01.german.dub.mkv",
            "Show_01_GERMAN_DUB.mkv",
            "Show-01-German-Dubbed.mkv",
            "Show [GermanDub].mkv",
        ] {
            assert_eq!(german_track(name), Some(GermanTrack::Dub), "{name}");
        }
    }

    #[test]
    fn german_sub_is_subtitles_whatever_separates_the_words() {
        for name in [
            "Show - 01 German Sub.mkv",
            "Show.01.german.SUB.mkv",
            "Show-01-German-Sub.mkv",
            "Show_01_german_subbed.mkv",
            "Show (GerMan - Subs).mkv",
            "Show 01 GermanSub.mkv",
        ] {
            assert_eq!(german_track(name), Some(GermanTrack::Sub), "{name}");
        }
    }

    #[test]
    fn only_the_file_name_counts_and_only_whole_words() {
        for path in [
            "/anime/German Dub/Show - 01.mkv",
            "D:\\German\\Show - 01.mkv",
            "Show - 01.mkv",
            "Germania 01.mkv",
            "",
        ] {
            assert_eq!(german_track(path), None, "{path}");
        }
    }
}

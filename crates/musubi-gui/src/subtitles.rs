//! Plain text subtitles (SubRip, WebVTT), drawn by Musubi itself.
//!
//! GStreamer's text overlay shows one line at a time and prints position commands such as
//! `{\an8}` as text, so a long sign swallows the dialogue spoken under it. Musubi collects the
//! lines with their times as they pass through the pipeline and draws all that are due.

use std::collections::HashMap;
use std::time::Duration;

/// Where on the picture a line belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    Top,
    Middle,
    #[default]
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub start: Duration,
    pub end: Duration,
    pub text: String,
    pub place: Place,
}

/// Where a line came from: a track inside the video, or the external subtitle file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Track(i32),
    External,
}

/// Every line seen so far, by source. Seeking delivers lines again, so each is kept once.
#[derive(Debug, Default)]
pub struct Cues(HashMap<Source, Vec<Cue>>);

/// Start and end of a `00:00:01,000 --> 00:00:02,000` line, with whatever follows them.
fn times(line: &str) -> Option<(Duration, Duration)> {
    let (start, rest) = line.split_once("-->")?;
    let end = rest.split_whitespace().next()?;
    Some((time(start.trim())?, time(end)?))
}

/// `hours:minutes:seconds` with a fraction after a comma or dot. WebVTT may omit the hours.
fn time(value: &str) -> Option<Duration> {
    let value = value.replace(',', ".");
    let mut seconds = 0.0;
    for part in value.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Duration::try_from_secs_f64(seconds).ok()
}

/// Strips markup and position commands and says where the line belongs.
fn parse(raw: &str) -> (String, Place) {
    let mut place = Place::Bottom;
    let mut text = String::new();
    let mut rest = raw;
    while let Some(at) = rest.find(['{', '<']) {
        text.push_str(&rest[..at]);
        let tail = &rest[at..];
        // A brace or angle bracket that does not open a command or a tag is part of the line.
        let closing = if tail.starts_with("{\\") {
            tail.find('}')
        } else if tail[1..].starts_with(|c: char| c == '/' || c.is_ascii_alphabetic())
            && tail.starts_with('<')
        {
            tail.find('>')
        } else {
            None
        };
        if let Some(end) = closing {
            if tail.starts_with('{') {
                place = alignment(&tail[..end]).unwrap_or(place);
            }
            rest = &tail[end + 1..];
        } else {
            text.push_str(&tail[..1]);
            rest = &tail[1..];
        }
    }
    text.push_str(rest);
    let text = text
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        // Last, so that an escaped escape stays one.
        .replace("&amp;", "&");
    (text.trim().to_owned(), place)
}

/// The place named by an `\anN` command, which numbers the screen like a number pad.
fn alignment(commands: &str) -> Option<Place> {
    let at = commands.find("\\an")?;
    match commands[at + 3..].chars().next()? {
        '7'..='9' => Some(Place::Top),
        '4'..='6' => Some(Place::Middle),
        '1'..='3' => Some(Place::Bottom),
        _ => None,
    }
}

impl Cues {
    pub fn add(&mut self, source: Source, start: Duration, end: Duration, raw: &str) {
        let (text, place) = parse(raw);
        if text.is_empty() {
            return;
        }
        let cue = Cue {
            start,
            end,
            text,
            place,
        };
        let lines = self.0.entry(source).or_default();
        if !lines.contains(&cue) {
            lines.push(cue);
        }
    }

    /// Adds the lines of a SubRip or WebVTT file. GStreamer's reader would drop a line that
    /// starts while another still shows.
    pub fn add_file(&mut self, content: &str) {
        let mut lines = content.lines();
        while let Some(line) = lines.next() {
            let Some((start, end)) = times(line) else {
                continue;
            };
            let text: Vec<&str> = lines
                .by_ref()
                .take_while(|l| !l.trim().is_empty())
                .collect();
            self.add(Source::External, start, end, &text.join("\n"));
        }
    }

    /// Notes that `source` is a track inside the video, with or without lines so far.
    pub fn track(&mut self, source: Source) {
        self.0.entry(source).or_default();
    }

    /// The lines of `track` due at `at`, oldest first. A number that is no track of the
    /// video is the external file.
    pub fn due(&self, track: i32, at: Duration) -> Vec<&Cue> {
        let lines = self
            .0
            .get(&Source::Track(track))
            .or_else(|| self.0.get(&Source::External));
        let mut due: Vec<&Cue> = lines
            .into_iter()
            .flatten()
            .filter(|cue| cue.start <= at && at < cue.end)
            .collect();
        due.sort_by_key(|cue| cue.start);
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn position_commands_place_the_line_and_are_never_shown() {
        assert_eq!(parse("{\\an8}Tja,"), ("Tja,".to_owned(), Place::Top));
        assert_eq!(parse("{\\an5}Mitte"), ("Mitte".to_owned(), Place::Middle));
        assert_eq!(parse("{\\an2}Unten"), ("Unten".to_owned(), Place::Bottom));
        assert_eq!(
            parse("{\\pos(1,2)\\an7}Ecke"),
            ("Ecke".to_owned(), Place::Top)
        );
        assert_eq!(parse("{\\i1}Hm{\\i0}"), ("Hm".to_owned(), Place::Bottom));
    }

    #[test]
    fn markup_is_removed_and_escapes_are_resolved() {
        assert_eq!(parse("<i>Second &amp; third</i>").0, "Second & third");
        assert_eq!(parse("a\\Nb\\hc\nd").0, "a\nb c\nd");
        assert_eq!(
            parse("1 &lt; 2 &gt; 0 &quot;x&quot; &#39;y&#39;").0,
            "1 < 2 > 0 \"x\" 'y'"
        );
        assert_eq!(parse("I {love} this").0, "I {love} this");
    }

    #[test]
    fn a_long_sign_does_not_swallow_the_dialogue_under_it() {
        let mut cues = Cues::default();
        cues.add(Source::Track(0), s(1), s(8), "{\\an8}Sign");
        cues.add(Source::Track(0), s(2), s(3), "Dialogue");
        let texts: Vec<&str> = cues.due(0, s(2)).iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["Sign", "Dialogue"]);
        assert_eq!(cues.due(0, s(3)).len(), 1);
        assert!(cues.due(0, s(8)).is_empty());
    }

    #[test]
    fn a_line_delivered_again_after_seeking_shows_once() {
        let mut cues = Cues::default();
        cues.add(Source::Track(1), s(1), s(2), "Once");
        cues.add(Source::Track(1), s(1), s(2), "Once");
        assert_eq!(cues.due(1, s(1)).len(), 1);
    }

    #[test]
    fn every_line_of_a_file_is_read_even_when_they_overlap() {
        let mut cues = Cues::default();
        cues.add_file(
            "\u{feff}1\r\n00:00:01,000 --> 00:00:08,000\r\n{\\an8}Sign\r\n\r\n\
             2\r\n00:00:02,000 --> 00:00:03,000\r\nTwo\r\nlines\r\n",
        );
        let texts: Vec<&str> = cues.due(0, s(2)).iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["Sign", "Two\nlines"]);
    }

    #[test]
    fn a_webvtt_file_is_read_too_and_other_files_give_nothing() {
        let mut cues = Cues::default();
        cues.add_file("WEBVTT\n\nintro\n01:02.500 --> 01:04.000 line:0\nHi\n");
        assert_eq!(cues.due(0, Duration::from_millis(62_500))[0].text, "Hi");
        let mut styled = Cues::default();
        styled.add_file("[Script Info]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,Hi\n");
        assert!(styled.due(0, s(1)).is_empty());
    }

    #[test]
    fn each_track_keeps_its_lines_and_the_external_file_fills_the_rest() {
        let mut cues = Cues::default();
        cues.add(Source::Track(0), s(1), s(2), "Embedded");
        cues.add(Source::External, s(1), s(2), "File");
        assert_eq!(cues.due(0, s(1))[0].text, "Embedded");
        assert_eq!(cues.due(1, s(1))[0].text, "File");
        cues.track(Source::Track(2));
        assert!(cues.due(2, s(1)).is_empty());
    }
}

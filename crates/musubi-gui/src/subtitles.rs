//! Plain text subtitles (SubRip, WebVTT), drawn by Musubi itself.
//!
//! GStreamer's text overlay shows one line at a time and prints position commands such as
//! `{\an8}` as text, so a long sign swallows the dialogue spoken under it. Musubi collects the
//! lines with their times as they pass through the pipeline and draws all that are due.

use std::collections::{HashMap, HashSet};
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
    pub runs: Vec<Run>,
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
pub struct Cues {
    lines: HashMap<Source, Vec<Cue>>,
    /// Sources whose whole file has been read; single lines picked up in passing add nothing.
    complete: HashSet<Source>,
}

/// A stretch of a line that is drawn in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub italic: bool,
}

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

/// Takes position commands and markup out of a line, keeping where it goes and which of
/// its words are italic.
pub fn parse(raw: &str) -> (Vec<Run>, Place) {
    let mut place = Place::Bottom;
    let mut runs = Vec::new();
    let mut italic = false;
    let mut text = String::new();
    let mut rest = raw;
    while let Some(at) = rest.find(['{', '<']) {
        text.push_str(&rest[..at]);
        let tail = &rest[at..];
        // A brace or angle bracket that does not open a command or a tag is part of the line.
        let closing = if tail.starts_with("{\\") {
            tail.find('}')
        } else if tail.starts_with('<')
            && tail[1..].starts_with(|c: char| c == '/' || c.is_ascii_alphabetic())
        {
            tail.find('>')
        } else {
            None
        };
        let Some(end) = closing else {
            text.push_str(&tail[..1]);
            rest = &tail[1..];
            continue;
        };
        let command = &tail[..end];
        let slant = if tail.starts_with('{') {
            place = alignment(command).unwrap_or(place);
            if command.contains("\\i1") {
                Some(true)
            } else if command.contains("\\i0") {
                Some(false)
            } else {
                None
            }
        } else if command.eq_ignore_ascii_case("<i") {
            Some(true)
        } else if command.eq_ignore_ascii_case("</i") {
            Some(false)
        } else {
            None
        };
        if let Some(slant) = slant
            && slant != italic
        {
            push_run(&mut runs, std::mem::take(&mut text), italic);
            italic = slant;
        }
        rest = &tail[end + 1..];
    }
    text.push_str(rest);
    push_run(&mut runs, text, italic);
    single_breaks(&mut runs);
    trim(&mut runs);
    (runs, place)
}

/// Adds `text` with its escapes resolved.
fn push_run(runs: &mut Vec<Run>, text: String, italic: bool) {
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
    if !text.is_empty() {
        runs.push(Run { text, italic });
    }
}

/// Leaves one break wherever there are several, and none of the Windows kind. The text
/// stack would take `\r\n` as two breaks and leave an empty line between.
fn single_breaks(runs: &mut Vec<Run>) {
    let mut broken = false;
    for run in runs.iter_mut() {
        run.text = run
            .text
            .replace('\r', "\n")
            .chars()
            .filter(|&c| {
                let keep = c != '\n' || !broken;
                broken = c == '\n';
                keep
            })
            .collect();
    }
    runs.retain(|run| !run.text.is_empty());
}

/// Removes the space around the whole line.
fn trim(runs: &mut Vec<Run>) {
    while let Some(first) = runs.first_mut() {
        first.text = first.text.trim_start().to_owned();
        if !first.text.is_empty() {
            break;
        }
        runs.remove(0);
    }
    while let Some(last) = runs.last_mut() {
        last.text.truncate(last.text.trim_end().len());
        if !last.text.is_empty() {
            break;
        }
        runs.pop();
    }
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

impl Cue {
    /// The words without their styles.
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

impl Cues {
    /// Adds one line as it came by during playback. Nothing is added to a source whose
    /// whole file is here already.
    pub fn add(&mut self, source: Source, start: Duration, end: Duration, raw: &str) {
        if !self.complete.contains(&source) {
            self.insert(source, start, end, raw);
        }
    }

    fn insert(&mut self, source: Source, start: Duration, end: Duration, raw: &str) {
        let (runs, place) = parse(raw);
        if runs.is_empty() {
            return;
        }
        let cue = Cue {
            start,
            end,
            runs,
            place,
        };
        let lines = self.lines.entry(source).or_default();
        // The same line comes again after a jump backwards.
        if !lines.contains(&cue) {
            lines.push(cue);
        }
    }

    /// Replaces what is known of `source` with the lines of its SubRip or WebVTT file.
    /// GStreamer's reader would drop a line that starts while another still shows.
    pub fn set_file(&mut self, source: Source, content: &str) {
        let mut file = Cues::default();
        let mut lines = content.lines();
        while let Some(line) = lines.next() {
            let Some((start, end)) = times(line) else {
                continue;
            };
            let text: Vec<&str> = lines
                .by_ref()
                .take_while(|l| !l.trim().is_empty())
                .collect();
            file.insert(source, start, end, &text.join("\n"));
        }
        // Anything else, an error page for one, changes nothing.
        if let Some(read) = file.lines.remove(&source) {
            self.lines.insert(source, read);
            self.complete.insert(source);
        }
    }

    /// Notes that `source` is a track inside the video, with or without lines so far.
    pub fn track(&mut self, source: Source) {
        self.lines.entry(source).or_default();
    }

    /// The lines of `track` due at `at`, oldest first. A number that is no track of the
    /// video is the external file.
    pub fn due(&self, track: i32, at: Duration) -> Vec<&Cue> {
        let lines = self
            .lines
            .get(&Source::Track(track))
            .or_else(|| self.lines.get(&Source::External));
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

    fn plain(raw: &str) -> (String, Place) {
        let (runs, place) = parse(raw);
        (runs.into_iter().map(|r| r.text).collect(), place)
    }

    fn s(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn position_commands_place_the_line_and_are_never_shown() {
        assert_eq!(plain("{\\an8}Tja,"), ("Tja,".to_owned(), Place::Top));
        assert_eq!(plain("{\\an5}Mitte"), ("Mitte".to_owned(), Place::Middle));
        assert_eq!(plain("{\\an2}Unten"), ("Unten".to_owned(), Place::Bottom));
        assert_eq!(
            plain("{\\pos(1,2)\\an7}Ecke"),
            ("Ecke".to_owned(), Place::Top)
        );
        assert_eq!(plain("{\\i1}Hm{\\i0}"), ("Hm".to_owned(), Place::Bottom));
    }

    #[test]
    fn markup_is_removed_and_escapes_are_resolved() {
        assert_eq!(plain("<i>Second &amp; third</i>").0, "Second & third");
        assert_eq!(plain("a\\Nb\\hc\nd").0, "a\nb c\nd");
        assert_eq!(
            plain("1 &lt; 2 &gt; 0 &quot;x&quot; &#39;y&#39;").0,
            "1 < 2 > 0 \"x\" 'y'"
        );
        assert_eq!(plain("I {love} this").0, "I {love} this");
    }

    #[test]
    fn a_long_sign_does_not_swallow_the_dialogue_under_it() {
        let mut cues = Cues::default();
        cues.add(Source::Track(0), s(1), s(8), "{\\an8}Sign");
        cues.add(Source::Track(0), s(2), s(3), "Dialogue");
        let texts: Vec<String> = cues.due(0, s(2)).iter().map(|c| c.text()).collect();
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
        cues.set_file(
            Source::External,
            "\u{feff}1\r\n00:00:01,000 --> 00:00:08,000\r\n{\\an8}Sign\r\n\r\n\
             2\r\n00:00:02,000 --> 00:00:03,000\r\nTwo\r\nlines\r\n",
        );
        let texts: Vec<String> = cues.due(0, s(2)).iter().map(|c| c.text()).collect();
        assert_eq!(texts, ["Sign", "Two\nlines"]);
    }

    #[test]
    fn a_webvtt_file_is_read_too_and_other_files_give_nothing() {
        let mut cues = Cues::default();
        cues.set_file(
            Source::External,
            "WEBVTT\n\nintro\n01:02.500 --> 01:04.000 line:0\nHi\n",
        );
        assert_eq!(cues.due(0, Duration::from_millis(62_500))[0].text(), "Hi");
        let mut styled = Cues::default();
        styled.set_file(
            Source::External,
            "[Script Info]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,Hi\n",
        );
        assert!(styled.due(0, s(1)).is_empty());
    }

    #[test]
    fn italics_are_kept_apart_from_the_upright_words() {
        let runs = |raw| -> Vec<(String, bool)> {
            parse(raw)
                .0
                .into_iter()
                .map(|r| (r.text, r.italic))
                .collect()
        };
        let pair = |t: &str, i| (t.to_owned(), i);
        assert_eq!(
            runs("Er sagt <i>nie</i> was"),
            [
                pair("Er sagt ", false),
                pair("nie", true),
                pair(" was", false)
            ]
        );
        assert_eq!(runs("{\\i1}Hm{\\i0}"), [pair("Hm", true)]);
        assert_eq!(runs(" <i> Leise </i> "), [pair("Leise", true)]);
    }

    #[test]
    fn a_whole_file_replaces_the_lines_picked_up_while_playing() {
        let mut cues = Cues::default();
        cues.add(Source::Track(0), s(20), s(30), "Later");
        cues.set_file(
            Source::Track(0),
            "1\n00:00:05,000 --> 00:00:40,000\nLong\n\n2\n00:00:20,000 --> 00:00:30,000\nLater\n",
        );
        cues.add(Source::Track(0), s(20), s(30), "<b>Later</b> ");
        let texts: Vec<String> = cues.due(0, s(25)).iter().map(|c| c.text()).collect();
        assert_eq!(texts, ["Long", "Later"]);
        // A file with nothing readable in it changes nothing.
        cues.add(Source::Track(1), s(1), s(2), "Kept");
        cues.set_file(Source::Track(1), "<html>404</html>");
        assert_eq!(cues.due(1, s(1))[0].text(), "Kept");
    }

    #[test]
    fn a_windows_line_break_is_one_break() {
        assert_eq!(plain("One\r\nTwo").0, "One\nTwo");
        assert_eq!(plain("One\rTwo\r\n").0, "One\nTwo");
        assert_eq!(plain("<i>One</i>\r\n\\NTwo").0, "One\nTwo");
    }

    #[test]
    fn each_track_keeps_its_lines_and_the_external_file_fills_the_rest() {
        let mut cues = Cues::default();
        cues.add(Source::Track(0), s(1), s(2), "Embedded");
        cues.add(Source::External, s(1), s(2), "File");
        assert_eq!(cues.due(0, s(1))[0].text(), "Embedded");
        assert_eq!(cues.due(1, s(1))[0].text(), "File");
        cues.track(Source::Track(2));
        assert!(cues.due(2, s(1)).is_empty());
    }
}

//! The file lrclib.net has of a song beside its LRC, in which each line may have its words with their times. It is YAML, of
//! which it uses little: what is not as expected makes no lines, and the LRC is taken.

use super::sheet::{with_rests, Pieces, Verse};

/// How long a last word and a last line are sung, about, in milliseconds.
const WORD: u32 = 1_000;
const LINE: u32 = 4_000;

#[derive(Default)]
struct Piece {
    text: String,
    from: Option<u32>,
    to: Option<u32>,
}

/// A text as YAML writes it on one line.
fn scalar(text: &str) -> Option<String> {
    if let Some(inside) = text.strip_prefix('\'') {
        return Some(inside.strip_suffix('\'')?.replace("''", "'"));
    }
    if text.starts_with('"') {
        // What it may have in quotes JSON has as well, but for this.
        return serde_json::from_str(&text.replace("\\'", "'")).ok();
    }
    // One that goes on in the next lines.
    (!text.starts_with(['|', '>', '&', '*', '!'])).then(|| text.to_string())
}

/// The lines whose words have their times, or none if it does not say so of any.
pub fn read(text: &str) -> Option<Vec<Verse>> {
    let mut lines: Vec<(Piece, Vec<Piece>)> = Vec::new();
    let mut inside = false;
    for one in text.lines() {
        let own = one.trim_start();
        let deep = one.len() - own.len();
        if own.is_empty() || own.starts_with('#') {
            continue;
        }
        if deep == 0 && !own.starts_with("- ") {
            inside = own.trim_end() == "lines:";
            continue;
        }
        if !inside {
            continue;
        }
        let begins = own.starts_with("- ");
        let (name, value) = own.trim_start_matches("- ").split_once(':')?;
        let value = value.trim();
        if begins {
            match deep {
                0 => lines.push(Default::default()),
                _ => lines.last_mut()?.1.push(Piece::default()),
            }
        }
        let (line, words) = lines.last_mut()?;
        // A word's own are further in than the line's.
        let piece = if deep > 2 || begins && deep > 0 {
            words.last_mut()?
        } else {
            line
        };
        match name {
            "text" => piece.text = scalar(value)?,
            "start_ms" => piece.from = Some(value.parse().ok()?),
            "end_ms" => piece.to = value.parse().ok(),
            _ => {}
        }
    }
    if lines.iter().all(|l| l.1.is_empty()) {
        return None;
    }
    let mut verses = Vec::with_capacity(lines.len());
    let begins: Vec<u32> = lines.iter().filter_map(|l| l.0.from).collect();
    for (n, (line, words)) in lines.into_iter().enumerate() {
        let at = line.from?;
        let last = words.last().map(|w| (w.from, w.to));
        // The last may not say when it is over.
        let end = line.to.or(last.and_then(|l| l.1));
        let end = match (end.or(begins.get(n + 1).copied()), last) {
            (Some(end), _) => end,
            (None, Some((Some(from), _))) => from.checked_add(WORD)?,
            _ => at.checked_add(LINE)?,
        };
        let mut pieces = Pieces::default();
        let starts: Vec<Option<u32>> = words.iter().map(|w| w.from).collect();
        for (k, word) in words.into_iter().enumerate() {
            let next = starts.get(k + 1).copied().flatten();
            let time = word
                .from
                .map(|from| (from, word.to.or(next).unwrap_or(end)));
            pieces.add(&word.text, time);
        }
        if pieces.is_empty() {
            pieces = Pieces::default();
            pieces.add(&line.text, None);
        }
        verses.push((pieces.verse(at), end));
    }
    Some(with_rests(verses))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_a_line_have_their_times() {
        // Made up.
        let text = "version: '1.0'\nmetadata:\n  title: 'lines:'\nlines:\n- text: It's a light\n  start_ms: 1000\n  end_ms: 3000\n  words:\n  - text: 'It''s '\n    start_ms: 1000\n    end_ms: 1300\n  - text: 'a '\n    start_ms: 1400\n  - text: \"li\\\"ght\"\n    start_ms: 2000\n- text: ''\n  start_ms: 3000\n- text: far\n  start_ms: 20000\n  end_ms: 21000\nplain: |-\n  - text: no\n";
        let all = read(text).unwrap();
        let lines: Vec<_> = all.iter().map(|v| (v.at, v.text.as_str())).collect();
        assert_eq!(
            lines,
            [
                (1_000, "It's a li\"ght"),
                (3_000, ""),
                (20_000, "far"),
                (21_000, "")
            ]
        );
        assert_eq!(
            all[0].sung,
            [(0, 0), (300, 5), (400, 5), (1_000, 7), (2_000, 13)]
        );
        assert!(all[2].sung.is_empty());
        let last = "lines:\n- text: we go\n  start_ms: 1000\n  words:\n  - text: 'we '\n    start_ms: 1000\n  - text: go\n    start_ms: 2000\n";
        let all = read(last).unwrap();
        assert_eq!(
            (all[1].at, &all[0].sung[..]),
            (3_000, &[(0, 0), (1_000, 3), (2_000, 5)][..])
        );
        let all = read(&format!("{last}    end_ms: 2500\n")).unwrap();
        assert_eq!((all[1].at, all[0].sung.last()), (2_500, Some(&(1_500, 5))));
        let far = last.replace("2000", "4294967295");
        assert_eq!(read(&far), None);
        assert!(read(&format!("{far}    end_ms: 2500\n")).is_some());
        for none in [
            "",
            "lines:\n- text: a\n  start_ms: 1\n",
            "lines:\n- text: |-\n    a\n",
            "lines:\n  - x\n",
        ] {
            assert_eq!(read(none), None, "{none}");
        }
    }
}

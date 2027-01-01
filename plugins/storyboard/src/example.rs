//! A finished board to look at, for somebody who has none yet: a short film of our own, with its sounds and its music.

use std::sync::Arc;

use lang::{tr, Lang};

use crate::board::Board;
use crate::file;

/// What its file is called when somebody changes it.
pub fn name() -> &'static str {
    tr!("示例 迟到的信", "Example – The Late Letter")
}

/// The file is in Chinese. Whoever has the plug-in in English as it is made gets its words in English, and they stay so: from
/// then on it is a board like any other.
pub fn board() -> Result<Board, String> {
    let mut board = file::unpack(include_bytes!("example.ftboard"))?;
    if lang::current() == Lang::En {
        translate(&mut board);
    }
    Ok(board)
}

/// What is done and what is said in each shot.
const WORDS: [(&str, &str); 9] = [
    (
        "A rainy night. An old house on a hillside, only the round attic window lit.",
        "",
    ),
    (
        "Holding her hood down, a girl climbs the stone steps to the door.",
        "",
    ),
    ("Her finger presses the old doorbell.", ""),
    (
        "No answer. She looks up, water still dripping from her hair.",
        "“Hello? Is anyone home?”",
    ),
    (
        "The door opens and the light from inside falls on her. An old man stands frozen in the doorway.",
        "",
    ),
    (
        "She smiles and holds out an old, yellowed letter.",
        "“I’m sorry. This letter is thirty years late.”",
    ),
    (
        "The old man’s wrinkled hands take the letter. His fingers rest on the wax seal.",
        "",
    ),
    (
        "Behind his glasses his eyes fill with tears. Slowly, he begins to smile.",
        "“…So she did write.”",
    ),
    (
        "The rain has stopped and every window is lit. On the path the girl turns and waves to the old man at the door.",
        "",
    ),
];

fn translate(board: &mut Board) {
    board.film = "The Late Letter".into();
    board.scene = "1".into();
    for (n, (act, say)) in WORDS.into_iter().enumerate() {
        let shot = board.shot_mut(n);
        (shot.act, shot.say) = (act.into(), say.into());
    }
    // Nobody else has it yet.
    let music = board.music.as_mut();
    if let Some(sound) = music.and_then(|m| Arc::get_mut(&mut m.sound)) {
        sound.name = "The Late Letter (Music)".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::film;

    #[test]
    fn it_is_a_finished_film_with_everything_in_it() {
        let board = board().unwrap();
        assert_eq!(board.shots.len(), 9);
        for (n, shot) in board.shots.iter().enumerate() {
            assert!(shot.first.marks.len() > 40, "{n} is drawn");
            assert!(shot.time > 0 && !shot.size.is_empty() && !shot.act.is_empty());
        }
        assert!(board.shots.iter().any(|s| s.last.marks.len() > 40));
        assert!(board.shots.iter().filter(|s| !s.say.is_empty()).count() > 2);
        let long = film::whole(&film::takes(&board, None));
        assert_eq!(long, 28.);
        assert!((board.music.as_ref().unwrap().long - long).abs() < 0.2);
        let sounds = board.sounds();
        assert!(sounds.len() > 5);
        for sound in sounds {
            sound.read();
            assert!(!sound.is_broken(), "{}", sound.name);
            let bars = sound.wave().bars().iter().fold(0f32, |a, b| a.max(*b));
            assert!(bars > 0.05, "{} is heard", sound.name);
        }
    }

    #[test]
    fn it_is_in_the_language_in_which_it_is_made() {
        let zh = lang::with(Lang::Zh, || board().unwrap());
        assert_eq!((&*zh.film, &*zh.scene), ("迟到的信", "第 1 场"));
        let en = lang::with(Lang::En, || board().unwrap());
        assert_eq!(zh.shots.len(), WORDS.len());
        let mut all = vec![en.film.clone(), en.scene.clone()];
        for (zh, en) in zh.shots.iter().zip(&en.shots) {
            assert_eq!((zh.size, zh.way, zh.time), (en.size, en.way, en.time));
            assert_eq!((&zh.first, &zh.last), (&en.first, &en.last));
            assert_eq!(zh.say.is_empty(), en.say.is_empty(), "{}", zh.act);
            all.extend([en.act.clone(), en.say.clone()]);
        }
        lang::with(Lang::En, || {
            all.extend(en.sounds().iter().map(|s| s.called().to_string()));
            all.push(name().into());
        });
        for text in all {
            assert!(!lang::has_chinese(&text), "{text}");
        }
    }
}

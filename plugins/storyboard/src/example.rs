//! A finished board to look at, for somebody who has none yet: a short film of our own, with its sounds and its music.

use crate::board::Board;
use crate::file;

pub const NAME: &str = "示例 迟到的信";

pub fn board() -> Result<Board, String> {
    file::unpack(include_bytes!("example.ftboard"))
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
}

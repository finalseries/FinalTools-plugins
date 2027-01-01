//! Letters of lamps, five wide and seven high.

/// Lamps from one letter to the next.
const EACH: i32 = 6;
const WIDE: i32 = 5;

/// Of each row from the top, the lamps that are lit: the lowest bit is the one on the right.
fn rows(letter: char) -> Option<[u8; 7]> {
    Some(match letter {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 14],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        'b' => [16, 16, 30, 17, 17, 17, 30],
        'd' => [1, 1, 15, 17, 17, 17, 15],
        'e' => [0, 0, 14, 17, 31, 16, 14],
        'o' => [0, 0, 14, 17, 17, 17, 14],
        'r' => [0, 0, 22, 25, 16, 16, 16],
        ' ' => [0; 7],
        '0' => [14, 17, 17, 17, 17, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        _ => return None,
    })
}

/// Where the lamps of a word are, counted from its middle to the right and down. None if a letter has no lamps.
pub fn lamps(word: &str) -> Option<Vec<(i32, i32)>> {
    let letters: Vec<[u8; 7]> = word.chars().map(rows).collect::<Option<_>>()?;
    let middle = (EACH * letters.len() as i32 - 2) / 2;
    let mut all = Vec::new();
    for (n, letter) in letters.iter().enumerate() {
        for (y, row) in letter.iter().enumerate() {
            let lit = (0..WIDE).filter(|x| row & (16 >> x) != 0);
            all.extend(lit.map(|x| (EACH * n as i32 + x - middle, y as i32 - 3)));
        }
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_around_its_middle() {
        for word in ["I", "JPG", "WebP", "12", "HEIC", "0123456789"] {
            let all = lamps(word).unwrap();
            let far = 3 * word.len() as i32 - 1;
            assert!(all
                .iter()
                .all(|(x, y)| x.abs() <= far && (-3..=3).contains(y)));
        }
        let wide = lamps("HH").unwrap();
        assert!(wide.contains(&(-5, 0)) && wide.contains(&(5, 0)));
        assert_eq!(lamps("拆"), None);
    }
}

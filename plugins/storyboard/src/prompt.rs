//! What a program that makes videos is told beside the pictures: all that is not drawn, for the pictures it gets have no words
//! and no arrows in them.

use crate::board::{seconds, Board, Depth, Light, Slot};
use crate::marks::whence;

/// For the pictures of one shot. Says why not when there is nothing drawn to go with it.
pub fn prompt(board: &Board, n: usize) -> Result<String, &'static str> {
    let shot = board.shot(n);
    let frames = match (shot.first.inked(), shot.last.inked()) {
        (true, true) => "@图1 是首帧，@图2 是尾帧。",
        (true, false) => "@图1 是首帧。",
        (false, true) => "@图1 是尾帧。",
        (false, false) => return Err("这个镜头还没有线稿，没有图可以给 AI"),
    };
    let style = "只参考构图和动作，不要沿用线稿的画风。";
    let told = match told(board, n) {
        told if told.is_empty() => String::new(),
        told => format!("\n镜头 {}：{told}", board.number(n)),
    };
    Ok(format!("{frames}{style}{told}"))
}

/// Every picture with line art and the name of its file, and what is said about all of them, shot by shot. Each shot has its
/// own words there, for programs that make one shot at a time.
pub fn files(board: &Board) -> (Vec<(Slot, String)>, String) {
    let used = board.used();
    let digits = board.number(used).to_string().len().max(2);
    let (mut pictures, mut words) = (Vec::new(), Vec::new());
    for n in 0..used {
        let shot = board.shot(n);
        let number = format!("{:0digits$}", board.number(n));
        let two = shot.last.inked();
        let frames = [(&shot.first, false, " 首帧"), (&shot.last, true, " 尾帧")];
        let frames = frames.into_iter().filter(|(picture, ..)| picture.inked());
        let names: Vec<_> = frames
            .map(|(_, last, which)| {
                let name = format!("{number}{}.png", if two { which } else { "" });
                pictures.push((Slot { shot: n, last }, name.clone()));
                name
            })
            .collect();
        match (prompt(board, n), told(board, n)) {
            (Ok(said), _) => words.push(format!("【{}】\n{said}\n", names.join(" + "))),
            (Err(_), told) if told.is_empty() => {}
            (Err(_), told) => {
                let number = board.number(n);
                words.push(format!("【没有画】\n镜头 {number}：{told}\n"));
            }
        }
    }
    (pictures, words.join("\n"))
}

/// What is known of a shot, as sentences.
fn told(board: &Board, n: usize) -> String {
    let shot = board.shot(n);
    let way = match shot.way {
        "" => "",
        "固定" => "固定机位",
        "推" => "镜头推近",
        "拉" => "镜头拉远",
        "左摇" => "镜头向左摇",
        "右摇" => "镜头向右摇",
        "上摇" => "镜头向上摇",
        "下摇" => "镜头向下摇",
        "左移" => "镜头向左移",
        "右移" => "镜头向右移",
        "跟" => "镜头跟随主体",
        "升" => "镜头升高",
        "降" => "镜头降低",
        "环绕" => "镜头环绕主体",
        "手持" => "手持镜头，轻微晃动",
        other => other,
    };
    let time = match shot.time {
        0 => String::new(),
        time => format!("{} 秒", seconds(time)),
    };
    let first = [time.as_str(), shot.size, way];
    let first: Vec<_> = first.into_iter().filter(|p| !p.is_empty()).collect();
    let say = match one_line(&shot.say) {
        say if say.is_empty() => say,
        say => format!("台词和声音：{say}"),
    };
    // An empty place at the end has the light of the shots before it, but there is nothing to be told about it.
    let light = if shot.blank() {
        String::new()
    } else {
        lit(board, n)
    };
    let all = [first.join("，"), one_line(&shot.act), light, say];
    all.into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| {
            let ends = p.ends_with(['。', '！', '？', '…', '」', '”', '.', '!', '?']);
            if ends {
                p
            } else {
                p + "。"
            }
        })
        .collect()
}

/// How the light is in a shot, and at its end when it is another one there.
fn lit(board: &Board, n: usize) -> String {
    let first = board.lit(n).map(|l| shines(l.1));
    let last = &board.shot(n).last;
    let last = last.light().map(|l| shines(l.1));
    match (first, last) {
        (None, None) => String::new(),
        (None, Some(last)) => format!("到结尾，{last}"),
        (Some(first), Some(last)) if first != last => format!("{first}，到结尾变成{last}"),
        (Some(first), _) => first,
    }
}

fn shines(light: &Light) -> String {
    let from = whence(light);
    // Beside the camera or behind somebody 「左边」 would be a place, and not a side.
    let side = from.replace('边', "侧");
    match light.depth {
        Depth::Front => format!("光从镜头这边的{side}照过来，正面受光"),
        Depth::Side => format!("光从画面{from}照过来"),
        Depth::Back => format!("逆光，光从主体背后的{side}照过来"),
    }
}

fn one_line(text: &str) -> String {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Dot, Mark};
    use crate::export::tests::sample;
    use std::sync::Arc;

    #[test]
    fn all_that_is_not_drawn_is_told() {
        let mut board = sample();
        let shot = board.shot_mut(0);
        (shot.time, shot.act, shot.say) = (30, "她推开门\n停下".into(), "「谁？」".into());
        board.shot_mut(0).last = Default::default();
        let said = prompt(&board, 0).unwrap();
        let lines: Vec<_> = said.lines().collect();
        assert!(lines[0].starts_with("@图1 是首帧。只参考构图"));
        assert_eq!(
            lines[1],
            "镜头 1：3 秒，近景，镜头向左摇。她推开门 停下。台词和声音：「谁？」"
        );
    }

    #[test]
    fn a_pair_names_the_frames_that_are_there() {
        let mut board = sample();
        let said = prompt(&board, 0).unwrap();
        assert!(said.starts_with("@图1 是首帧，@图2 是尾帧。"));
        assert!(said.ends_with("镜头 1：近景，镜头向左摇。"));
        board.shot_mut(0).last = Default::default();
        let said = prompt(&board, 0).unwrap();
        assert!(said.starts_with("@图1 是首帧。只"));
        assert!(prompt(&board, 1).is_err());
    }

    #[test]
    fn the_light_of_an_earlier_shot_is_told_until_it_ends() {
        let mut board = Board::default();
        let sun = |x: f32, y: f32, depth, on| {
            let dot = |x, y| Dot { x, y, p: 0.5 };
            Arc::new(Mark::Light(Light {
                sun: dot(500. + x, y),
                to: dot(500., 0.),
                depth,
                on,
            }))
        };
        for n in 0..5 {
            board.shot_mut(n).act = "她站着".into();
        }
        let put = |board: &mut Board, shot, last, light| {
            let marks = &mut board.picture_mut(Slot { shot, last }).marks;
            *marks = vec![light];
        };
        put(&mut board, 0, false, sun(-100., -100., Depth::Side, true));
        put(&mut board, 1, false, sun(100., 0., Depth::Back, false));
        put(&mut board, 2, true, sun(-100., 0., Depth::Front, true));
        board.shot_mut(4).plain = true;
        let told = |board: &Board, n| told(board, n).replacen("她站着。", "", 1);
        assert_eq!(told(&board, 0), "光从画面左上方照过来。");
        assert_eq!(told(&board, 1), "逆光，光从主体背后的右侧照过来。");
        let end = "光从镜头这边的左侧照过来，正面受光";
        let want = format!("光从画面左上方照过来，到结尾变成{end}。");
        assert_eq!(told(&board, 2), want);
        // What it ends with goes on.
        assert_eq!(told(&board, 3), format!("{end}。"));
        assert_eq!(told(&board, 4), "");
        // And when that is for its end only, the one from before does.
        put(&mut board, 2, true, sun(-100., 0., Depth::Front, false));
        assert_eq!(told(&board, 3), "光从画面左上方照过来。");
        board.shot_mut(2).plain = true;
        assert_eq!(told(&board, 2), format!("到结尾，{end}。"));
        assert_eq!(told(&board, 3), "");
    }

    #[test]
    fn each_picture_is_a_file_that_its_words_name() {
        let mut board = sample();
        let ink = board.shot(0).first.clone();
        board.shot_mut(3).first = ink;
        let (pictures, words) = files(&board);
        let names: Vec<_> = pictures.iter().map(|p| p.1.as_str()).collect();
        assert_eq!(names, ["01 首帧.png", "01 尾帧.png", "04.png"]);
        assert_eq!(
            pictures[1].0,
            Slot {
                shot: 0,
                last: true
            }
        );
        let blocks: Vec<_> = words.split("\n\n").collect();
        assert_eq!(blocks.len(), 3, "{words}");
        assert!(blocks[0].starts_with("【01 首帧.png + 01 尾帧.png】\n@图1 是首帧，@图2 是尾帧。"));
        assert_eq!(blocks[1], "【没有画】\n镜头 2：大特写。");
        assert!(blocks[2].starts_with("【04.png】\n@图1 是首帧。"));
    }
}

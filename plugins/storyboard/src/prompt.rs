//! What a program that makes videos is told beside the pictures: all that is not drawn, for the pictures it gets have no words
//! and no arrows in them.

use crate::board::{seconds, Board, Layout, Shot, Slot};
use crate::sheet::per;

/// For one page as a picture, or for the two frames of a shot. Says why not when there is nothing drawn to go with it.
pub fn prompt(board: &Board, page: usize, shot: usize) -> Result<String, &'static str> {
    if board.layout == Layout::Pairs {
        return pair(board.shot(shot), shot);
    }
    let per = per(board.layout);
    let shots = page * per..(page + 1) * per;
    let shots: Vec<_> = shots
        .map(|n| (n, board.shot(n)))
        .filter(|(_, s)| s.first.inked() || !told(s).is_empty())
        .collect();
    let drawn = shots.iter().filter(|(_, s)| s.first.inked()).count();
    if drawn == 0 {
        return Err("这一页的线稿层还没有画，没有图可以给 AI");
    }
    let order = match board.layout {
        Layout::Japanese => "从上到下",
        _ => "从左到右、从上到下",
    };
    let mut lines = vec![match drawn {
        1 => "@图1 是一格分镜。只参考构图和动作，不要沿用线稿的画风。".to_string(),
        _ => format!(
            "@图1 是 {drawn} 格分镜，按{order}的顺序读。只参考镜头顺序、构图和动作，不要沿用线稿的画风，也不要画出格子。"
        ),
    }];
    let mut cell = 0;
    for (n, shot) in shots {
        let place = if shot.first.inked() {
            cell += 1;
            format!("图上第 {cell} 格")
        } else {
            "图上没有".into()
        };
        let told = match told(shot) {
            told if told.is_empty() => "照图上画的".into(),
            told => told,
        };
        lines.push(format!("镜头 {}（{place}）：{told}", n + 1));
    }
    Ok(lines.join("\n"))
}

fn pair(shot: &Shot, n: usize) -> Result<String, &'static str> {
    let frames = match (shot.first.inked(), shot.last.inked()) {
        (true, true) => "@图1 是首帧，@图2 是尾帧。",
        (true, false) => "@图1 是首帧。",
        (false, true) => "@图1 是尾帧。",
        (false, false) => return Err("这个镜头的线稿层还没有画，没有图可以给 AI"),
    };
    let style = "只参考构图和动作，不要沿用线稿的画风。";
    let told = match told(shot) {
        told if told.is_empty() => String::new(),
        told => format!("\n镜头 {}：{told}", n + 1),
    };
    Ok(format!("{frames}{style}{told}"))
}

/// Every picture with line art and the name of its file, and what is said about all of them, shot by shot. Each shot has its
/// own words there, for programs that make one shot at a time.
pub fn files(board: &Board) -> (Vec<(Slot, String)>, String) {
    let used = board.used();
    let digits = used.to_string().len().max(2);
    let (mut pictures, mut words) = (Vec::new(), Vec::new());
    for n in 0..used {
        let shot = board.shot(n);
        let number = format!("{:0digits$}", n + 1);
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
        match (pair(shot, n), told(shot)) {
            (Ok(said), _) => words.push(format!("【{}】\n{said}\n", names.join(" + "))),
            (Err(_), told) if told.is_empty() => {}
            (Err(_), told) => words.push(format!("【没有画】\n镜头 {}：{told}\n", n + 1)),
        }
    }
    (pictures, words.join("\n"))
}

/// What is known of a shot, as sentences.
fn told(shot: &Shot) -> String {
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
    let all = [first.join("，"), one_line(&shot.act), say];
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

fn one_line(text: &str) -> String {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::tests::sample;

    #[test]
    fn all_that_is_not_drawn_is_told() {
        let mut board = sample();
        let shot = board.shot_mut(0);
        (shot.time, shot.act, shot.say) = (30, "她推开门\n停下".into(), "「谁？」".into());
        let two = "镜头 2（图上没有）：大特写。";
        for layout in [Layout::Japanese, Layout::Grid, Layout::Thumbs] {
            board.layout = layout;
            let said = prompt(&board, 0, 0).unwrap();
            let lines: Vec<_> = said.lines().collect();
            assert!(lines[0].starts_with("@图1 是一格分镜"));
            assert_eq!(
                lines[1],
                "镜头 1（图上第 1 格）：3 秒，近景，镜头向左摇。她推开门 停下。台词和声音：「谁？」"
            );
            assert_eq!(lines[2..], [two]);
            assert!(prompt(&board, 1, 0).is_err());
        }
        // Those with a drawing are counted as they are on the page.
        board.layout = Layout::Japanese;
        let ink = board.shot(0).first.clone();
        board.shot_mut(3).first = ink;
        let said = prompt(&board, 0, 0).unwrap();
        assert!(said.starts_with("@图1 是 2 格分镜，按从上到下的顺序读"));
        assert!(said.ends_with("镜头 4（图上第 2 格）：照图上画的"));
    }

    #[test]
    fn a_pair_names_the_frames_that_are_there() {
        let mut board = sample();
        board.layout = Layout::Pairs;
        let said = prompt(&board, 0, 0).unwrap();
        assert!(said.starts_with("@图1 是首帧，@图2 是尾帧。"));
        assert!(said.ends_with("镜头 1：近景，镜头向左摇。"));
        board.shot_mut(0).last = Default::default();
        assert!(prompt(&board, 0, 0).unwrap().starts_with("@图1 是首帧。只"));
        assert!(prompt(&board, 0, 1).is_err());
    }

    #[test]
    fn each_picture_is_a_file_that_its_words_name() {
        let mut board = sample();
        let ink = board.shot(0).first.clone();
        board.shot_mut(3).first = ink;
        // It makes no difference which layout is seen.
        for layout in [Layout::Japanese, Layout::Pairs] {
            board.layout = layout;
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
            assert!(
                blocks[0].starts_with("【01 首帧.png + 01 尾帧.png】\n@图1 是首帧，@图2 是尾帧。")
            );
            assert_eq!(blocks[1], "【没有画】\n镜头 2：大特写。");
            assert!(blocks[2].starts_with("【04.png】\n@图1 是首帧。"));
        }
    }
}

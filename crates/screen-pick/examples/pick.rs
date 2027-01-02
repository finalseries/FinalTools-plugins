//! Chooses something on the screen, and writes the picture to the file that is named.
use std::sync::atomic::AtomicBool;

fn main() {
    let to = std::env::args().nth(1).expect("a file for the picture");
    let Some(picked) = screen_pick::pick(&AtomicBool::new(false)).unwrap() else {
        return println!("nothing");
    };
    std::fs::write(&to, &picked.png).unwrap();
    println!(
        "{} x {}, {} bytes",
        picked.width,
        picked.height,
        picked.png.len()
    );
    println!(
        "{:?} in {} {:?}",
        picked.control, picked.program, picked.title
    );
    println!("{:#?}", picked.texts);
}

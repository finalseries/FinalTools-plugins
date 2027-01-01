//! This computer as a speaker of the Roon Server at an address, without the plug-in around it.
fn main() {
    let mut args = std::env::args().skip(1);
    let server = args.next().and_then(|a| a.parse().ok());
    let server = server.expect("the server's address");
    let long = args.next().and_then(|a| a.parse().ok()).unwrap_or(60);
    let id = [0x02, 0xf1, 0x7a, 0x11, 0x00, 0x01];
    let name = "这台电脑（FinalTools 测试）".to_owned();
    let here = roon::here::start(server, id, name, Default::default(), |s| {
        eprintln!("standing: {s:?}")
    });
    std::thread::sleep(std::time::Duration::from_secs(long));
    drop(here);
    std::thread::sleep(std::time::Duration::from_millis(300));
}

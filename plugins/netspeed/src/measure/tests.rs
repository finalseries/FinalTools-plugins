use super::*;
use crate::tested::{serve, Counted, Wrong};

fn quick() -> Times {
    Times {
        lines: 4,
        flow: Duration::from_millis(1500),
        warm: Duration::from_millis(400),
        plenty: u64::MAX,
        tick: Duration::from_millis(50),
    }
}

fn server(name: &str, wrong: Wrong) -> (Server, Counted) {
    let (port, counted) = serve(wrong);
    (at(name, port), counted)
}

fn at(name: &str, port: u16) -> Server {
    Server {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        secure: false,
    }
}

fn test(servers: &[Server]) -> Result<Report, Fail> {
    run(servers, quick(), &AtomicBool::new(false), |_| {})
}

/// A port where nothing listens.
fn nobody() -> Server {
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    at("nobody", gone.local_addr().unwrap().port())
}

#[test]
fn a_whole_test_finds_what_the_server_moved() {
    let (server, counted) = server("one", Wrong::Nothing);
    let mut told: Vec<Report> = Vec::new();
    let stop = AtomicBool::new(false);
    let report = run(&[server], quick(), &stop, |r| told.push(r.clone())).unwrap();
    assert_eq!((report.server.as_str(), report.stage), ("one", Stage::Over));
    assert_eq!(report.place.as_deref(), Some("TST"));
    assert!(report.latency.unwrap().ms < 1000.0);
    // The server's own count over about the same time. How fast it is depends on this computer's timer.
    for (speed, moved) in [(report.down, counted.down), (report.up, counted.up)] {
        let mbps = speed.unwrap().mbps;
        let by_server = moved.load(Relaxed) as f64 * 8.0 / 1e6 / quick().flow.as_secs_f64();
        let ratio = mbps / by_server;
        assert!((0.6..1.7).contains(&ratio), "{mbps} for {by_server}");
        assert!(speed.unwrap().loaded.is_some());
    }
    // It goes forward, through all the stages, and has speeds to show on the way.
    assert!(told
        .windows(2)
        .all(|two| two[0].stage != two[1].stage || two[0].part <= two[1].part));
    for stage in [Stage::Down, Stage::Up] {
        assert!(told.iter().any(|r| r.stage == stage && r.live > 0.0));
    }
}

fn goes_on_after(first: Server) {
    let (second, _) = server("second", Wrong::Nothing);
    assert_eq!(test(&[first, second]).unwrap().server, "second");
}

#[test]
fn the_next_server_is_asked_when_one_is_not_there() {
    goes_on_after(nobody());
}

#[test]
fn the_next_server_is_asked_when_one_refuses() {
    goes_on_after(server("a", Wrong::All).0);
}

#[test]
fn the_next_server_is_asked_when_one_refuses_what_is_large() {
    goes_on_after(server("b", Wrong::Down(403)).0);
}

#[test]
fn without_a_server_it_says_why() {
    assert_eq!(test(&[nobody()]), Err(Fail::Unreachable));
    let (refuses, _) = server("refuses", Wrong::All);
    assert_eq!(test(&[refuses, nobody()]), Err(Fail::Later(3403)));
    let (silent, _) = server("silent", Wrong::Silent);
    assert_eq!(test(&[silent]), Err(Fail::Unreachable));
}

#[test]
fn the_speed_down_is_a_result_without_the_one_up() {
    let (server, _) = server("one", Wrong::Up(413));
    let report = test(&[server]).unwrap();
    assert!(report.down.is_some() && report.up.is_none());
    assert_eq!(report.later, None);
}

#[test]
fn what_the_server_did_not_take_is_no_speed() {
    let (server, counted) = server("one", Wrong::Late(700));
    let report = test(&[server]).unwrap();
    // It read all of an upload before it said no.
    assert!(counted.up.load(Relaxed) > 0);
    assert!(report.down.is_some() && report.up.is_none());
}

/// Longer than the connections of a way have to end.
#[test]
fn an_upload_is_no_speed_before_the_server_says_that_it_took_it() {
    let (server, counted) = server("one", Wrong::Late(4000));
    let early = Times {
        warm: Duration::from_millis(50),
        ..quick()
    };
    let report = run(&[server], early, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(counted.up.load(Relaxed) > 0);
    assert!(report.down.is_some() && report.up.is_none());
}

#[test]
fn a_server_that_has_enough_of_downloads_is_asked_no_more() {
    let (server, counted) = server("one", Wrong::Down(429));
    assert_eq!(test(&[server]), Err(Fail::Later(3403)));
    // Whether it is there, the latency, and once for each connection.
    let most = 1 + KNOCKS + quick().lines;
    assert!(counted.asked.load(Relaxed) <= most as u64);
    assert_eq!(counted.up.load(Relaxed), 0);
}

#[test]
fn a_server_that_has_enough_of_the_latency_while_bytes_move_ends_the_test() {
    let (server, counted) = server("one", Wrong::Loaded);
    let long = Times {
        flow: Duration::from_secs(60),
        ..quick()
    };
    let began = Instant::now();
    let ended = run(&[server], long, &AtomicBool::new(false), |_| {});
    assert_eq!(ended, Err(Fail::Later(3403)));
    assert!(began.elapsed() < Duration::from_secs(20));
    assert_eq!(counted.up.load(Relaxed), 0);
}

#[test]
fn of_several_refusals_the_one_that_says_for_how_long_stays() {
    let (limited, no) = (Fail::Later(3403), Fail::Refused(413));
    for both in [[limited, no], [no, limited]] {
        let shared = Shared::default();
        both.into_iter().for_each(|fail| shared.refuse(fail));
        assert_eq!(*shared.refused.lock().unwrap(), Some(limited));
    }
}

#[test]
fn a_server_that_has_enough_of_uploads_says_for_how_long() {
    let (server, _) = server("one", Wrong::Up(429));
    let report = test(&[server]).unwrap();
    assert!(report.down.is_some() && report.up.is_none());
    assert_eq!(report.later, Some(3403));
}

#[test]
fn a_server_that_has_enough_while_the_latency_is_measured_is_asked_no_more() {
    let (server, counted) = server("one", Wrong::Soon);
    assert_eq!(test(&[server]), Err(Fail::Later(3403)));
    assert_eq!(counted.asked.load(Relaxed), 2);
}

#[test]
fn a_test_that_was_stopped_before_its_turn_asks_nobody() {
    let (server, counted) = server("one", Wrong::Nothing);
    let stopped = run(&[server], quick(), &AtomicBool::new(true), |_| {});
    assert_eq!(stopped, Err(Fail::Stopped));
    assert_eq!(counted.asked.load(Relaxed), 0);
}

#[test]
fn an_answer_says_where_it_came_from() {
    let (server, _) = server("one", Wrong::Nothing);
    let answer = Site::new(&server).unwrap().get(&server::down(0)).unwrap();
    let from = SocketAddr::from(([127, 0, 0, 1], server.port));
    assert_eq!(answer.from(), Some(from));
}

#[test]
fn addresses_that_do_not_come_are_not_waited_for() {
    let began = Instant::now();
    let never = || thread::sleep(Duration::from_secs(20));
    assert_eq!(within(Duration::from_millis(50), never), None);
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(within(Duration::from_secs(5), || 7), Some(7));
    let server = at("one", 80);
    assert_eq!(known(&server), [SocketAddr::from(([127, 0, 0, 1], 80))]);
}

#[test]
fn it_stops_soon_and_a_fast_line_is_known_sooner() {
    let (server, _) = server("one", Wrong::Nothing);
    let stop = AtomicBool::new(false);
    let began = Instant::now();
    let long = Times {
        flow: Duration::from_secs(60),
        ..quick()
    };
    let servers = [server];
    let stopped = run(&servers, long, &stop, |report| {
        stop.store(report.live > 0.0, Relaxed);
    });
    assert_eq!(stopped, Err(Fail::Stopped));
    assert!(began.elapsed() < Duration::from_secs(20));
    let began = Instant::now();
    let plenty = Times {
        flow: Duration::from_secs(4),
        plenty: 1,
        ..quick()
    };
    let stop = AtomicBool::new(false);
    assert!(run(&servers, plenty, &stop, |_| {}).is_ok());
    assert!(began.elapsed() < Duration::from_millis(7500));
}

#[test]
fn a_speed_is_that_of_its_time_alone() {
    let at = |ms, moved| (Duration::from_millis(ms), moved);
    // Nothing for a second, then a megabyte every half.
    let samples = [
        at(500, 0),
        at(1000, 0),
        at(1500, 1_000_000),
        at(2000, 2_000_000),
    ];
    let mut samples = Samples(samples.into());
    assert_eq!(samples.steady(Duration::from_millis(900)), Some(16.0));
    assert_eq!(samples.live(), 16.0);
    assert_eq!(samples.steady(Duration::from_secs(2)), None);
    assert_eq!(samples.steady(Duration::from_secs(3)), None);
    samples.0.truncate(1);
    assert_eq!(samples.live(), 0.0);
    assert_eq!(Samples::default().live(), 0.0);
}

#[test]
fn the_latency_is_the_middle_one() {
    let found = latency(&[5.0, 7.0, 6.0, 90.0, 5.0]).unwrap();
    assert_eq!(
        (found.ms, found.jitter),
        (6.0, (2.0 + 1.0 + 84.0 + 85.0) / 4.0)
    );
    assert_eq!(latency(&[4.0]).unwrap().jitter, 0.0);
    // Of an even number, halfway between the two in the middle.
    assert_eq!(latency(&[100.0, 10.0, 10.0, 100.0]).unwrap().ms, 55.0);
    assert_eq!(latency(&[]), None);
}

/// Of a real server, over HTTPS: `cargo test -p netspeed --lib -- --ignored --nocapture`. It moves some hundred megabytes.
#[test]
#[ignore = "it needs the internet and moves a lot"]
fn the_servers_of_the_plug_in_do_it() {
    for server in server::servers() {
        let stop = AtomicBool::new(false);
        let report = run(&[server], Times::default(), &stop, |_| {}).unwrap();
        println!("{report:#?}");
        assert!(report.down.is_some() && report.up.is_some());
    }
}

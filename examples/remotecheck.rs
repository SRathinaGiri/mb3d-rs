//! The AI assistant's `navigator` tool against the window, without a
//! display: the application runs headless here, a second thread sends the
//! requests as `mb3d mcp` does (`crate::remote::request`).
//! `remotecheck OUTDIR [FILE.m3p]` writes each answer's picture and prints the
//! texts; it exits with 1 when a request fails.
use mb3d::remote::{request, Action};

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "remotecheck".into()));
    std::fs::create_dir_all(&out).unwrap();
    let (mut ui, mut app) = mb3d::app::build(&[]).unwrap().unwrap();
    let steps: Vec<(&str, Action)> = vec![
        ("1_open", Action::Open),
        ("2_forward", Action::Move { dir: "forward".into(), steps: 3, fine: false }),
        ("3_turn_left", Action::Turn { dir: "left".into(), degrees: Some(20.0) }),
        ("4_look", Action::Look),
        ("5_to_main", Action::ToMain),
        ("6_calculate", Action::Calculate),
        ("7_fine", Action::Move { dir: "forward".into(), steps: 1, fine: true }),
    ];
    // `remotecheck OUTDIR FILE.m3p`: also opens that file in the main window
    let mut steps = steps;
    if let Some(f) = std::env::args().nth(2) {
        steps.push(("8_load", Action::Load { file: f.into() }));
    }
    let o2 = out.clone();
    let client = std::thread::spawn(move || {
        let mut failed = false;
        for (name, a) in steps {
            match request(&a) {
                Ok((t, pic)) => {
                    println!("{name}: {t}\n  picture: {}", pic.as_ref().map_or("none".into(), |p| format!("{} bytes", p.len())));
                    if let Some(p) = pic {
                        std::fs::write(o2.join(format!("{name}.jpg")), p).unwrap();
                    }
                }
                Err(e) => {
                    println!("{name}: ERROR {e}");
                    failed = true;
                }
            }
        }
        failed
    });
    while !client.is_finished() {
        std::thread::sleep(std::time::Duration::from_millis(50));
        mb3d::vcl::App::idle(&mut app, &mut ui);
        app.process(&mut ui);
    }
    let failed = client.join().unwrap();
    std::process::exit(if failed { 1 } else { 0 });
}

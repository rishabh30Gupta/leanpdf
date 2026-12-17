//! leanpdf IN.html OUT.pdf [--zoom 0.4] [--compression 3] [--image SRC=FILE.png ...] [--font REGULAR.ttf BOLD.ttf]
//!         [--pixel-snap]
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = leanpdf::Options::default();
    let mut files = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--zoom" => {
                opts.zoom = args[i + 1].parse().expect("--zoom number");
                i += 1;
            }
            "--compression" => {
                opts.compression = args[i + 1].parse().expect("--compression 0-10");
                i += 1;
            }
            "--image" => {
                let (src, file) = args[i + 1].split_once('=').expect("--image SRC=FILE.png");
                opts.images.insert(src.to_string(), std::fs::read(file).expect("read image"));
                i += 1;
            }
            "--font" => {
                opts.font = Some(std::fs::read(&args[i + 1]).expect("read regular font"));
                opts.bold_font = Some(std::fs::read(&args[i + 2]).expect("read bold font"));
                i += 2;
            }
            "--pixel-snap" => opts.pixel_snap = true,
            other => files.push(other.to_string()),
        }
        i += 1;
    }
    if files.len() != 2 {
        eprintln!("usage: leanpdf IN.html OUT.pdf [--zoom 0.4] [--compression 3] [--image SRC=FILE.png] \
                   [--font REGULAR.ttf BOLD.ttf] [--pixel-snap]");
        std::process::exit(2);
    }
    let html = std::fs::read_to_string(&files[0]).expect("read html");
    if std::env::var("DUMP_TREE").is_ok() {
        let d = leanpdf::dom::Doc::parse(&html);
        leanpdf::dom::dump(d.root(), 0, 7);
        return;
    }
    let t = Instant::now();
    let pdf = match leanpdf::render(&html, &opts) {
        Ok(pdf) => pdf,
        Err(e) => {
            eprintln!("leanpdf: {e}");
            std::process::exit(1);
        }
    };
    let secs = t.elapsed().as_secs_f64();
    std::fs::write(&files[1], &pdf).expect("write pdf");
    eprintln!("{} bytes of HTML -> {} bytes of PDF in {:.3} s", html.len(), pdf.len(), secs);
}

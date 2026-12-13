#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod data;
mod paint;
fn main() {
    if let Err(err) = entry() {
        let _ = data::store("error.json", &err.to_string());
        std::process::exit(1)
    }
}
fn entry() -> anyhow::Result<()> {
    let arg = std::env::args().nth(1).unwrap_or_default();
    if arg == "--check" || arg == "--render" {
        let mut e = data::Engine::new();
        e.refresh(false);
        let v = e.view();
        data::store("check.json", &v)?;
        if arg == "--render" {
            use paint::*;
            let light = std::env::args().any(|a| a == "--light");
            let radius = app::saved_radius();
            for (name, page) in [
                ("capsule", Page::Closed),
                ("quick", Page::Quick),
                ("all", Page::All(0)),
                ("tool", Page::Tool(if v.has_bridge { 1 } else { 0 }, 0)),
                ("bridge", Page::Bridge),
                ("coverage", Page::Coverage(1)),
            ] {
                if !v.has_bridge && matches!(page, Page::Tool(1, _) | Page::Bridge) {
                    continue;
                }
                let (w, h) = dims(page);
                let mut c = Canvas::new(w, h, 192, !light)?;
                if page == Page::Closed {
                    c.capsule(&v, false, false, false, false, radius)?
                } else {
                    c.panel(&v, page, 0, false, false, false)?
                }
                std::fs::write(data::state_dir().join(format!("{name}.bgra")), c.pixels())?;
            }
        }
        return Ok(());
    }
    app::run()
}

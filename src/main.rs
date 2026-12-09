mod app;
mod chrome;
mod compat;
mod devtools;
mod engine_prefs;
mod input;
mod monitor;
mod navigation;
mod network;
mod tabs;
mod settings;
mod theme;
mod wallpaper;

use std::error::Error;

use winit::event_loop::EventLoop;

fn main() -> Result<(), Box<dyn Error>> {
    // Servo installs the global logger itself (`Servo::setup_logging`, which
    // reads RUST_LOG), so we only provide a default filter.
    if std::env::var_os("RUST_LOG").is_none() {
        // SAFETY: called at the very start of main, before any threads exist.
        unsafe { std::env::set_var("RUST_LOG", "browser=info,warn") };
    }

    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| "failed to install TLS crypto provider")?;

    let args = parse_args(std::env::args().skip(1))?;
    // URLs on the command line open as tabs; with none, the startup
    // preference decides (restore the last session, homepage, or a new tab).
    let start_urls = args.urls.iter().map(|u| navigation::resolve_input(u)).collect();

    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = app::App::new(&event_loop, start_urls, args.capture, args.devtools);
    event_loop.run_app(&mut app)?;
    Ok(())
}

struct Args {
    urls: Vec<String>,
    devtools: bool,
    capture: Option<app::Capture>,
}

/// `browser [--devtools] [--capture out.png] [--capture-after SECONDS] [URL]`
///
/// `--devtools` opens DevTools at startup.
///
/// `--capture` loads the page, waits until it has finished loading plus
/// `--capture-after` seconds (default 4), saves the page's pixels as a PNG and
/// exits. Used for rendering checks and benchmarks.
fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut urls = Vec::new();
    let mut devtools = false;
    let mut capture_path = None;
    let mut capture_after = 4.0f64;
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--devtools" => devtools = true,
            "--capture" => capture_path = Some(args.next().ok_or("--capture needs a file path")?),
            "--capture-after" => {
                capture_after = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|s: &f64| *s >= 0.0)
                    .ok_or("--capture-after needs a number of seconds")?;
            },
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => urls.push(other.to_owned()),
        }
    }
    Ok(Args {
        urls,
        devtools,
        capture: capture_path.map(|path| app::Capture {
            path: path.into(),
            settle: std::time::Duration::from_secs_f64(capture_after),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_url_and_capture() {
        let a = args(&["--capture", "/tmp/x.png", "--capture-after", "1.5", "example.com"]).unwrap();
        assert_eq!(a.urls, ["example.com"]);
        let c = a.capture.unwrap();
        assert_eq!(c.path, std::path::PathBuf::from("/tmp/x.png"));
        assert_eq!(c.settle, std::time::Duration::from_millis(1500));
        assert!(args(&[]).unwrap().capture.is_none());
        assert!(args(&["--capture"]).is_err());
        assert!(args(&["--bogus"]).is_err());
        assert!(args(&["--devtools"]).unwrap().devtools);
    }
}

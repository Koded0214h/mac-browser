//! New-tab background: the user's desktop wallpaper, or a fallback image
//! downloaded once from GitHub and cached.
//!
//! Decoding and resizing happen on a background thread; the main thread
//! only uploads the finished pixels as a texture.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Fallback when the wallpaper can't be read (MIT-licensed,
/// github.com/linuxdotexe/nordic-wallpapers).
const FALLBACK_URL: &str =
    "https://raw.githubusercontent.com/linuxdotexe/nordic-wallpapers/master/wallpapers/arctic-landscape.png";

/// Big enough for a full-screen Retina window, small enough to keep the
/// texture around 10 MB.
const MAX_WIDTH: u32 = 2560;

/// Path of the current desktop picture of the main screen. Must be called
/// on the main thread.
#[cfg(target_os = "macos")]
pub fn desktop_wallpaper_path() -> Option<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWorkspace};
    let mtm = MainThreadMarker::new()?;
    let screen = NSScreen::mainScreen(mtm)?;
    let url = NSWorkspace::sharedWorkspace().desktopImageURLForScreen(&screen)?;
    let path = PathBuf::from(url.path()?.to_string());
    path.is_file().then_some(path)
}

#[cfg(not(target_os = "macos"))]
pub fn desktop_wallpaper_path() -> Option<PathBuf> {
    None
}

/// Load the wallpaper (or the fallback) off the main thread and hand the
/// pixels to `deliver`; `None` if nothing could be loaded.
pub fn load_in_background(wallpaper: Option<PathBuf>, deliver: impl FnOnce(Option<egui::ColorImage>) + Send + 'static) {
    let spawned = std::thread::Builder::new().name("wallpaper".into()).spawn(move || {
        let image = wallpaper
            .and_then(|p| decode(&p).map_err(|e| log::info!("wallpaper {}: {e}", p.display())).ok())
            .or_else(|| fallback().map_err(|e| log::info!("fallback wallpaper: {e}")).ok());
        deliver(image);
    });
    if let Err(e) = spawned {
        log::warn!("could not start wallpaper thread: {e}");
    }
}

fn cache_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Library/Caches/Browser")
}

/// Decode JPEG/PNG directly; other formats (HEIC, TIFF...) via macOS `sips`.
fn decode(path: &Path) -> Result<egui::ColorImage, String> {
    let image = match image::open(path) {
        Ok(image) => image,
        Err(first) => {
            let converted = cache_dir().join("wallpaper-converted.png");
            std::fs::create_dir_all(cache_dir()).map_err(|e| e.to_string())?;
            let ok = Command::new("/usr/bin/sips")
                .args(["-s", "format", "png", "--resampleWidth", &MAX_WIDTH.to_string()])
                .arg(path)
                .arg("--out")
                .arg(&converted)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !ok {
                return Err(format!("unsupported image ({first})"));
            }
            image::open(&converted).map_err(|e| e.to_string())?
        },
    };
    let image = if image.width() > MAX_WIDTH {
        let height = (image.height() as f64 * MAX_WIDTH as f64 / image.width() as f64).round() as u32;
        image.resize_exact(MAX_WIDTH, height, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// The fallback image, downloaded on first use with the system `curl`.
fn fallback() -> Result<egui::ColorImage, String> {
    let path = cache_dir().join("newtab-fallback.png");
    if !path.is_file() {
        std::fs::create_dir_all(cache_dir()).map_err(|e| e.to_string())?;
        let partial = path.with_extension("part");
        let status = Command::new("/usr/bin/curl")
            .args(["-fsSL", "--max-time", "15", "-o"])
            .arg(&partial)
            .arg(FALLBACK_URL)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            let _ = std::fs::remove_file(&partial);
            return Err(format!("download failed ({status})"));
        }
        std::fs::rename(&partial, &path).map_err(|e| e.to_string())?;
    }
    decode(&path)
}

//! Where the pictures go, and telling that they are there.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use ai_shared::{
    files,
    words::{local, now, tr},
};
use image::{ImageFormat, RgbaImage};
use zbus::Variant;

pub fn folder() -> PathBuf {
    files::user_dir("PICTURES", "Pictures").join(tr("Skärmbilder", "Screenshots"))
}

/// "Skärmbild 2026-12-22 14.53.01.png". No colons: Windows and phones do not
/// take them in names.
pub fn new_file() -> PathBuf {
    let (y, m, d, h, min, s) = local(now());
    let name = tr("Skärmbild", "Screenshot");
    files::free_name(&folder(), &format!("{name} {y:04}-{m:02}-{d:02} {h:02}.{min:02}.{s:02}"), "png")
}

pub fn save(image: &RgbaImage) -> Result<PathBuf, String> {
    let to = new_file();
    ai_picture::save::save(image, &to, None)?;
    Ok(to)
}

/// To the program's own window, through memory: a picture that is never
/// saved leaves nothing on the disk.
pub fn hand_over(image: &RgbaImage) -> Result<PathBuf, String> {
    let dir = files::runtime_dir().ok_or("XDG_RUNTIME_DIR")?;
    let to = dir.join(format!("ai-screenshot-{}.qoi", std::process::id()));
    let data = ai_picture::save::encode(image, ImageFormat::Qoi, None)?;
    files::write(&to, &data, 0o600).map_err(|e| e.to_string())?;
    Ok(to)
}

pub fn take_over(file: &Path) -> Result<ai_picture::read::Picture, String> {
    let p = ai_picture::read::open(file)?;
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => eprintln!("ai-screenshot: {e}"),
        _ => {}
    }
    Ok(p)
}

/// A notification. That there is nobody to show it does not matter.
pub fn tell(title: &str, body: &str, picture: Option<&Path>) {
    let mut hints: HashMap<&str, Variant> = HashMap::from([("desktop-entry", Variant::from("lfs.ainative.Screenshot"))]);
    let picture = picture.map(|p| p.to_string_lossy().into_owned());
    if let Some(p) = &picture {
        hints.insert("image-path", Variant::from(p.as_str()));
    }
    let actions: [&str; 0] = [];
    let what = (tr("Skärmbild", "Screenshot"), 0_u32, "lfs.ainative.Screenshot", title, body, &actions[..], &hints, 5000_i32);
    let sent = async {
        const NAME: &str = "org.freedesktop.Notifications";
        let bus = zbus::Connection::session().await?;
        bus.call_method(Some(NAME), "/org/freedesktop/Notifications", Some(NAME), "Notify", &what).await
    };
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    let sent = rt.block_on(sent);
    if let Err(e) = sent {
        eprintln!("{title}: {body} ({e})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_says_when() {
        let p = new_file();
        let name = p.file_name().unwrap().to_str().unwrap();
        assert!(name.ends_with(".png") && !name.contains(':'), "{name}");
        assert_eq!(p.parent().unwrap(), folder());
    }
}

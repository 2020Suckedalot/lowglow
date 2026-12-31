//! Small square pictures for lists and the home screen, kept on disk once fetched.
use crate::gfx::TILE;
use image::RgbImage;
use librespot_core::{Session, SpotifyUri};
use librespot_metadata::{Metadata, Playlist};
use std::path::PathBuf;

const KEEP: usize = 4000;

fn dir() -> PathBuf {
    crate::store::dir().join("covers")
}

/// Forget the oldest pictures when there are very many. Runs once at start.
pub fn tidy() {
    let Ok(d) = std::fs::read_dir(dir()) else { return };
    let mut f: Vec<_> = d.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if f.len() > KEEP {
        f.sort();
        f.iter().take(f.len() - KEEP * 3 / 4).for_each(|(_, p)| drop(std::fs::remove_file(p)));
    }
}

/// Crop to a square and shrink to one tile, as RGBA.
pub fn tile(img: image::DynamicImage) -> Vec<u8> {
    square(img, TILE as u32).pixels().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
}

fn square(img: image::DynamicImage, n: u32) -> RgbImage {
    let img = img.into_rgb8();
    let s = img.width().min(img.height()).max(1);
    let v = image::imageops::crop_imm(&img, (img.width() - s) / 2, (img.height() - s) / 2, s, s).to_image();
    image::imageops::resize(&v, n, n, image::imageops::FilterType::Triangle)
}

fn client() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).pool_max_idle_per_host(2).build().unwrap_or_default())
}

pub async fn bytes(name: &str, url: &str) -> Option<Vec<u8>> {
    let file = dir().join(name);
    if let Ok(b) = std::fs::read(&file) {
        return Some(b);
    }
    // Not through the Spotify session: it counts these against the same limit as the music.
    let b = client().get(url).send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?;
    image::guess_format(&b).ok()?; // an error page is not a picture
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(file, &b);
    Some(b.to_vec())
}

/// Whether the pictures behind this address come from Spotify's own servers.
fn ours(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|u| u.split('/').next()).unwrap_or("");
    [".scdn.co", ".spotifycdn.com"].iter().any(|h| host.ends_with(h))
}

/// Whether a picture by this name can be had at all.
pub fn known(id: &str) -> bool {
    id.strip_prefix("url:").map_or(!id.is_empty(), ours)
}

async fn picture(id: &str) -> Option<image::DynamicImage> {
    let b = if let Some(url) = id.strip_prefix("url:") {
        if !ours(url) {
            return None;
        }
        let name: String = url.bytes().filter(|b| b.is_ascii_alphanumeric()).map(char::from).collect();
        bytes(&name[name.len().saturating_sub(80)..], url).await?
    } else {
        let hex = id.strip_prefix("img:")?;
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        bytes(hex, &format!("https://i.scdn.co/image/{hex}")).await?
    };
    image::load_from_memory(&b).ok()
}

pub async fn load(s: &Session, id: &str) -> Option<Vec<u8>> {
    match id.strip_prefix("pl:") {
        Some(uri) => mosaic(s, uri).await,
        None => {
            let img = picture(id).await?;
            Some(tile(img))
        }
    }
}

/// A playlist without a picture of its own shows its first four albums, as Spotify does.
async fn mosaic(s: &Session, uri: &str) -> Option<Vec<u8>> {
    let file = dir().join(format!("pl{}", uri.rsplit(':').next()?));
    let fresh = std::fs::metadata(&file).ok().and_then(|m| m.modified().ok()?.elapsed().ok()).is_some_and(|a| a.as_secs() < 3 * 86_400);
    if fresh && let Ok(b) = std::fs::read(&file) && let Ok(i) = image::load_from_memory(&b) {
        return Some(tile(i));
    }
    let p = Playlist::get(s, &SpotifyUri::from_uri(uri).ok()?).await.ok()?;
    let own = art_id(&p.attributes.picture, p.attributes.picture_sizes.iter().map(|p| (p.target_name.as_str(), p.url.as_str())));
    if let Some(id) = own
        && let Some(i) = picture(&id).await
    {
        return Some(tile(i));
    }
    let mut ids: Vec<String> = vec![];
    for t in p.tracks().filter_map(|t| t.to_uri().ok()).filter(|t| t.starts_with("spotify:track:")).take(12) {
        if let Ok(m) = crate::engine::meta(s, &t).await
            && !m.thumb.is_empty()
            && !ids.contains(&m.thumb)
        {
            ids.push(m.thumb);
        }
        if ids.len() == 4 {
            break;
        }
    }
    let img = if ids.len() == 4 {
        let h = TILE as u32;
        let mut out = RgbImage::new(h * 2, h * 2);
        for (i, id) in ids.iter().enumerate() {
            let q = square(picture(id).await?, h);
            image::imageops::replace(&mut out, &q, (i as u32 % 2 * h) as i64, (i as u32 / 2 * h) as i64);
        }
        out
    } else {
        picture(ids.first()?).await?.into_rgb8()
    };
    let _ = std::fs::create_dir_all(dir());
    let _ = img.save_with_format(&file, image::ImageFormat::Jpeg);
    Some(tile(img.into()))
}

/// The picture a playlist carries: an uploaded one, or a link to a made one.
pub fn art_id<'a>(picture: &[u8], sizes: impl Iterator<Item = (&'a str, &'a str)>) -> Option<String> {
    let mut l: Vec<_> = sizes.filter(|s| s.1.starts_with("https://")).collect();
    l.sort_by_key(|s| s.0 != "default");
    if let Some(s) = l.first() {
        return Some(format!("url:{}", s.1));
    }
    (picture.len() == 20).then(|| format!("img:{}", picture.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_become_square_tiles() {
        let i = RgbImage::from_fn(400, 200, |x, _| image::Rgb(if (100..300).contains(&x) { [9, 200, 9] } else { [255, 0, 0] }));
        let t = tile(i.into());
        assert_eq!(t.len(), (TILE * TILE * 4) as usize);
        assert!(t.chunks(4).all(|p| p == [9, 200, 9, 255]));
    }

    #[test]
    fn playlist_pictures() {
        assert_eq!(art_id(&[0xab; 20], std::iter::empty()).unwrap(), format!("img:{}", "ab".repeat(20)));
        assert_eq!(art_id(&[], [("large", "https://a/l"), ("default", "https://a/d")].into_iter()).unwrap(), "url:https://a/d");
        assert_eq!(art_id(&[], std::iter::empty()), None);
    }
}

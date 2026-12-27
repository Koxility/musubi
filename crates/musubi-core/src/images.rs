//! Poster-Cache auf der Platte.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use crate::{Core, CoreError, Result};

/// Size of a blurred backdrop, in the 16:9 of the original.
const FROST: (u32, u32) = (480, 270);

fn cache_name(prefix: &str, key: &str) -> String {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    format!("{prefix}-{:016x}.img", hasher.finish())
}

/// Brightness every frosted picture is brought to, from 0 to 1.
const FROST_LIGHT: f32 = 0.26;
/// How much of the colour stays, and how much of the difference between light and dark parts.
const FROST_COLOR: f32 = 0.5;
const FROST_CONTRAST: f32 = 0.35;

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Brings all pictures to about the same quiet brightness, so the glass drawn with them
/// looks alike over a white picture and over a black one.
fn even_out(picture: &mut image::RgbImage) {
    let read = |pixel: &image::Rgb<u8>| pixel.0.map(|c| f32::from(c) / 255.0);
    let count = (picture.width() * picture.height()).max(1) as f32;
    let mean = picture.pixels().map(|p| luminance(read(p))).sum::<f32>() / count;
    let mean = mean.max(0.02);
    for pixel in picture.pixels_mut() {
        let color = read(pixel);
        let light = luminance(color).max(0.004);
        let wanted = FROST_LIGHT * (light / mean).powf(FROST_CONTRAST);
        // Nearly black pixels have no colour worth keeping, only noise.
        pixel.0 = color.map(|c| {
            let muted = light + (c - light) * FROST_COLOR;
            ((muted / light * wanted).clamp(0.0, 1.0) * 255.0).round() as u8
        });
    }
}

/// Blurs a picture and scales it down; the blur hides the missing pixels.
fn frost(bytes: &[u8]) -> image::ImageResult<Vec<u8>> {
    let small = image::load_from_memory(bytes)?.resize_to_fill(
        FROST.0,
        FROST.1,
        image::imageops::FilterType::Triangle,
    );
    let mut out = std::io::Cursor::new(Vec::new());
    let mut blurred = small.fast_blur(6.0).to_rgb8();
    even_out(&mut blurred);
    blurred.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

impl Core {
    /// Where the copy of a picture lies or will lie.
    pub(crate) fn image_path(&self, prefix: &str, key: &str) -> PathBuf {
        self.inner.paths.images_dir().join(cache_name(prefix, key))
    }

    pub(crate) async fn store_image(&self, path: &PathBuf, bytes: &[u8]) -> Result<()> {
        let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, path).await?;
        Ok(())
    }

    /// Pfad zum Poster eines Jellyfin-Items, bei Bedarf wird es geladen.
    pub async fn poster(&self, item_id: &str) -> Result<PathBuf> {
        let path = self
            .inner
            .paths
            .images_dir()
            .join(cache_name("jf", item_id));
        if !path.exists() {
            let session = self.require_jellyfin()?;
            let bytes = session.client.poster(item_id, 400).await?;
            self.store_image(&path, &bytes).await?;
        }
        Ok(path)
    }

    /// Path to the wide backdrop of a Jellyfin item, large enough for the Home hero.
    pub async fn backdrop(&self, item_id: &str) -> Result<PathBuf> {
        // The width is part of the name, so smaller copies from older versions are not reused.
        let path = self
            .inner
            .paths
            .images_dir()
            .join(cache_name("jf-backdrop-1920", item_id));
        if !path.exists() {
            let session = self.require_jellyfin()?;
            let bytes = session.client.backdrop(item_id, 1920).await?;
            self.store_image(&path, &bytes).await?;
        }
        Ok(path)
    }

    /// Path to the backdrop in the size of a tile.
    pub async fn scene(&self, item_id: &str) -> Result<PathBuf> {
        let path = self.image_path("jf-backdrop-480", item_id);
        if !path.exists() {
            let session = self.require_jellyfin()?;
            let bytes = session.client.backdrop(item_id, 480).await?;
            self.store_image(&path, &bytes).await?;
        }
        Ok(path)
    }

    /// Path to a small, blurred copy of the backdrop. Drawn large, it looks like frosted
    /// glass over the picture.
    pub async fn frosted_backdrop(&self, item_id: &str) -> Result<PathBuf> {
        // Copies from before 0.10.2 kept the brightness of the picture.
        let path = self.image_path("jf-frost-even", item_id);
        if !path.exists() {
            let source = self.backdrop(item_id).await?;
            let bytes = tokio::fs::read(source).await?;
            let blurred = tokio::task::spawn_blocking(move || frost(&bytes))
                .await
                .map_err(|e| CoreError::Invalid(format!("could not blur a picture: {e}")))?
                .map_err(|e| CoreError::Invalid(format!("could not blur a picture: {e}")))?;
            self.store_image(&path, &blurred).await?;
        }
        Ok(path)
    }

    /// Path to the profile picture of the logged-in Jellyfin user. It is fetched every time,
    /// so a new one shows after a restart; without the server the last copy is used.
    pub async fn avatar(&self) -> Result<PathBuf> {
        let session = self.require_jellyfin()?;
        let path = self.image_path("jf-user", &session.user_id);
        match session.client.avatar(&session.user_id).await {
            Ok(bytes) => self.store_image(&path, &bytes).await?,
            // The user has none, or removed it.
            Err(error @ musubi_jellyfin::Error::Http { status: 404, .. }) => {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(error.into());
            }
            Err(error) if !path.exists() => return Err(error.into()),
            Err(_) => {}
        }
        Ok(path)
    }

    /// Path to the title picture of a Jellyfin item. Fails for items without one.
    pub async fn logo(&self, item_id: &str) -> Result<PathBuf> {
        let path = self.image_path("jf-logo", item_id);
        if !path.exists() {
            let session = self.require_jellyfin()?;
            let bytes = session.client.logo(item_id, 800).await?;
            self.store_image(&path, &bytes).await?;
        }
        Ok(path)
    }

    /// Pfad zum AniList-Cover.
    pub async fn cover(&self, url: &str) -> Result<PathBuf> {
        let path = self.inner.paths.images_dir().join(cache_name("al", url));
        if !path.exists() {
            let bytes = self
                .inner
                .http
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await?;
            self.store_image(&path, &bytes).await?;
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mean brightness of the frosted copy of a picture in one colour.
    fn frosted(color: [u8; 3]) -> f32 {
        let picture = image::RgbImage::from_pixel(320, 180, image::Rgb(color));
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let out = image::load_from_memory(&frost(bytes.get_ref()).unwrap()).unwrap();
        let out = out.to_rgb8();
        let sum: f32 = out
            .pixels()
            .map(|p| luminance(p.0.map(|c| f32::from(c) / 255.0)))
            .sum();
        sum / (out.width() * out.height()) as f32
    }

    #[test]
    fn every_picture_gets_about_the_same_glass() {
        for color in [[255; 3], [240, 220, 150], [200, 30, 60], [40; 3], [12; 3]] {
            let light = frosted(color);
            assert!((light - FROST_LIGHT).abs() < 0.05, "{color:?}: {light}");
        }
        assert!(frosted([0; 3]) < FROST_LIGHT, "black never glows");
    }
}

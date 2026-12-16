//! A plate style as a `.lvxstyle` file: a zip of `style.json` and the
//! files it uses (video, shape picture, font files) under `files/`.

use std::io::{Read, Write};
use std::path::{Path as FsPath, PathBuf};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use lvx_core::config::Role;
use lvx_core::graphics::PlateStyle;
use lvx_core::project::paths;
use lvx_engine::channel::assets;

use super::channel;
use crate::AppState;
use crate::auth::Caller;
use crate::error::{ApiError, ApiResult};

/// The style inside the archive.
const STYLE_JSON: &str = "style.json";
/// Larger archives are not read (a style holds a few short videos at most).
const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;

/// Pack `style` with the files it uses (`root` resolves stored paths).
/// Files that cannot be read stay as their paths.
pub fn pack(root: &FsPath, mut style: PlateStyle) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default();
    let mut names: Vec<String> = Vec::new();
    // the same file used twice is packed once
    let mut packed: Vec<(PathBuf, String)> = Vec::new();
    for path in style.files_mut() {
        let src = paths::resolve(root, path.trim());
        if let Some((_, name)) = packed.iter().find(|(p, _)| *p == src) {
            *path = name.clone();
            continue;
        }
        let Ok(bytes) = std::fs::read(&src) else { continue };
        let base = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let name = unique(&names, &base);
        // video and fonts are compressed already or nearly so
        zip.start_file(&name, if is_video(&name) { stored } else { deflated }).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
        names.push(name.clone());
        packed.push((src, name.clone()));
        *path = name;
    }
    zip.start_file(STYLE_JSON, deflated).map_err(|e| e.to_string())?;
    zip.write_all(&serde_json::to_vec_pretty(&style).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Never two files of one name in the archive.
fn unique(names: &[String], base: &str) -> String {
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (base.to_string(), String::new()),
    };
    let mut name = format!("files/{base}");
    let mut n = 2;
    while names.contains(&name) {
        name = format!("files/{stem}-{n}{ext}");
        n += 1;
    }
    name
}

fn is_video(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".webm", ".mov", ".mkv", ".mp4"].iter().any(|e| lower.ends_with(e))
}

/// Unpack a `.lvxstyle`: its files are copied into the channel folder
/// `dir` (named by content, as graphics files are) and the style points
/// at the copies.
pub fn unpack(root: &FsPath, dir: &FsPath, bytes: &[u8]) -> Result<PlateStyle, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("это не файл стиля: {e}"))?;
    let mut style: PlateStyle = {
        let mut f = zip.by_name(STYLE_JSON).map_err(|_| "в файле нет style.json".to_string())?;
        let mut text = Vec::new();
        f.by_ref().take(4 * 1024 * 1024).read_to_end(&mut text).map_err(|e| e.to_string())?;
        serde_json::from_slice(&text).map_err(|e| format!("style.json: {e}"))?
    };
    let tmp = std::env::temp_dir().join(format!("lvx-style-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let r = (|| {
        let mut total = 0u64;
        for path in style.files_mut() {
            let name = path.trim().to_string();
            // only files of the archive; other paths stay as they were
            if !name.starts_with("files/") {
                continue;
            }
            let Ok(mut f) = zip.by_name(&name) else { continue };
            total += f.size();
            if total > MAX_UNPACKED {
                return Err("файлы стиля слишком большие".to_string());
            }
            let base = FsPath::new(&name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            let out: PathBuf = tmp.join(&base);
            let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut f.by_ref().take(MAX_UNPACKED), &mut w).map_err(|e| e.to_string())?;
            *path = out.to_string_lossy().into_owned();
            assets::adopt(root, dir, path);
            if FsPath::new(path.as_str()).starts_with(&tmp) {
                return Err(format!("«{base}» не скопирован в папку канала"));
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r.map(|_| style)
}

/// `POST /channels/{id}/graphics/style-export` with a style: the
/// `.lvxstyle` file.
pub async fn export(State(s): State<AppState>, c: Caller, Path(id): Path<String>, Json(style): Json<PlateStyle>) -> ApiResult<Response> {
    c.require(Role::Viewer)?;
    channel(&s, &id)?;
    let root = s.engine.project_root.clone();
    let zip = tokio::task::spawn_blocking(move || pack(&root, style))
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?
        .map_err(ApiError::bad_request)?;
    Ok(([(header::CONTENT_TYPE, "application/zip"), (header::CACHE_CONTROL, "no-store")], zip).into_response())
}

#[derive(Deserialize)]
pub struct ImportBody {
    /// The `.lvxstyle` file (as stored: uploaded, or a path on this computer).
    pub path: String,
}

/// `POST /channels/{id}/graphics/style-import {path}`: the style, its
/// files copied into the channel. An uploaded archive is removed after.
pub async fn import(
    State(s): State<AppState>,
    c: Caller,
    Path(id): Path<String>,
    Json(b): Json<ImportBody>,
) -> ApiResult<Json<PlateStyle>> {
    c.require(Role::Operator)?;
    let (root, dir) = (s.engine.project_root.clone(), channel(&s, &id)?.read(|d| d.dir.clone()));
    let style = tokio::task::spawn_blocking(move || {
        let src = paths::resolve(&root, b.path.trim());
        let bytes = std::fs::read(&src).map_err(|e| format!("{}: {e}", src.display()))?;
        let style = unpack(&root, &dir, &bytes)?;
        // an upload lands among the channel's files: it is done with
        let files = std::fs::canonicalize(dir.join(assets::FILES_DIR)).ok();
        if let (Some(files), Ok(src)) = (files, std::fs::canonicalize(&src))
            && src.starts_with(&files)
        {
            let _ = std::fs::remove_file(src);
        }
        Ok::<_, String>(style)
    })
    .await
    .map_err(|e| ApiError::bad_request(e.to_string()))?
    .map_err(ApiError::bad_request)?;
    Ok(Json(style))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lvx_core::graphics::PlateVideo;

    #[test]
    fn a_style_travels_with_its_files() {
        let from = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("bg.webm"), b"video bytes").unwrap();
        std::fs::write(from.path().join("Face.ttf"), b"font bytes").unwrap();
        let mut style: PlateStyle = serde_json::from_value(serde_json::json!({
            "name": "Гость", "color": "#202020", "padding_x": 10.0, "padding_y": 6.0, "spacing": 2.0, "lines": [{}, {}]
        }))
        .unwrap();
        style.video = Some(PlateVideo::new("bg.webm"));
        style.lines[0].style.font = Some("Face.ttf".into());
        style.lines[1].style.font = Some("Face.ttf".into());
        let zip = pack(from.path(), style).unwrap();

        let to = tempfile::tempdir().unwrap();
        let dir = to.path().join("channels/one");
        std::fs::create_dir_all(&dir).unwrap();
        let got = unpack(to.path(), &dir, &zip).unwrap();
        assert_eq!(got.name, "Гость");
        let video = paths::resolve(to.path(), &got.video.as_ref().unwrap().path);
        assert_eq!(std::fs::read(&video).unwrap(), b"video bytes");
        assert!(video.starts_with(dir.join(assets::FILES_DIR)));
        let font = paths::resolve(to.path(), got.lines[0].style.font.as_deref().unwrap());
        assert_eq!(std::fs::read(font).unwrap(), b"font bytes");
        assert_eq!(got.lines[0].style.font, got.lines[1].style.font);
    }
}

use crate::{data_dir, windows, State};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read},
    path::Path,
    sync::OnceLock,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
use zip::ZipArchive;

#[derive(Clone, Serialize)]
pub(crate) struct Skin {
    pub name: String,
    images: BTreeMap<String, String>,
    dimensions: BTreeMap<String, (u32, u32)>,
    colors: BTreeMap<String, String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BundledSkin {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub detail: Option<String>,
}

impl BundledSkin {
    pub(crate) fn menu_label(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{} ({detail})", self.name),
            None => self.name.clone(),
        }
    }

    fn archive_path(&self) -> String {
        format!("skins/{}.wsz", self.id)
    }
}

pub(crate) fn catalog() -> &'static [BundledSkin] {
    static CATALOG: OnceLock<Vec<BundledSkin>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../frontend/skins/catalog.json"))
            .expect("valid bundled skin catalog")
    })
}

const MAX_ARCHIVE: u64 = 24 * 1024 * 1024;
const MAX_ENTRY: u64 = 4 * 1024 * 1024;
const SHEETS: &[&str] = &[
    "main", "titlebar", "cbuttons", "posbar", "volume", "shufrep", "numbers", "nums_ex", "text",
    "playpaus", "pledit",
];

fn decode(bitmap: Vec<u8>) -> Result<(u32, u32, String), String> {
    let mut reader = ImageReader::with_format(Cursor::new(bitmap), ImageFormat::Bmp);
    let mut limits = Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| error.to_string())?;
    let mut png = Cursor::new(Vec::new());
    image
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok((
        image.width(),
        image.height(),
        format!(
            "data:image/png;base64,{}",
            STANDARD.encode(png.into_inner())
        ),
    ))
}

fn palette(bytes: &[u8]) -> BTreeMap<String, String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            let key = name.trim().to_ascii_lowercase();
            if !matches!(
                key.as_str(),
                "normal" | "current" | "normalbg" | "selectedbg"
            ) {
                return None;
            }
            let hex = value.trim().trim_start_matches('#');
            (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| (key, format!("#{hex}")))
        })
        .collect()
}

fn load(bytes: &[u8], name: String) -> Result<Skin, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "The file is not a readable Winamp Classic skin archive.".to_owned())?;
    if archive.len() > 2048 {
        return Err("This skin contains too many files.".into());
    }
    let mut skin = Skin {
        name,
        images: BTreeMap::new(),
        dimensions: BTreeMap::new(),
        colors: BTreeMap::new(),
    };
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|error| error.to_string())?;
        if !entry.is_file() {
            continue;
        }
        let name = entry
            .name()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name == "pledit.txt" {
            let mut bytes = Vec::new();
            entry
                .take(16 * 1024)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            skin.colors = palette(&bytes);
            continue;
        }
        let Some(sheet) = name.strip_suffix(".bmp") else {
            continue;
        };
        if !SHEETS.contains(&sheet) || skin.images.contains_key(sheet) || entry.size() > MAX_ENTRY {
            continue;
        }
        let mut bitmap = Vec::new();
        entry
            .take(MAX_ENTRY + 1)
            .read_to_end(&mut bitmap)
            .map_err(|error| error.to_string())?;
        if bitmap.len() as u64 > MAX_ENTRY {
            continue;
        }
        let Ok((width, height, image)) = decode(bitmap) else {
            continue;
        };
        if sheet == "main" && (width < 275 || height < 116) {
            continue;
        }
        skin.images.insert(sheet.to_owned(), image);
        skin.dimensions.insert(sheet.to_owned(), (width, height));
    }
    if !skin.images.contains_key("main") {
        return Err(
            "This skin needs a 275 × 116 MAIN.BMP. Choose a Winamp Classic .wsz or .zip.".into(),
        );
    }
    Ok(skin)
}

fn read_archive(path: &Path) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_ARCHIVE + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_ARCHIVE {
        return Err("Classic skins can be up to 24 MB.".into());
    }
    Ok(bytes)
}

fn set(app: &AppHandle, id: &str, skin: Option<Skin>) {
    let state = app.state::<State>();
    let mut layout = state.layout.lock().unwrap();
    if id == "imported" {
        layout.imported_skin = skin.as_ref().map(|skin| skin.name.clone());
    }
    *state.skin.lock().unwrap() = skin;
    layout.selected_skin = Some(id.to_owned());
    layout.skin_revision = layout.skin_revision.wrapping_add(1);
    *state.notice.lock().unwrap() = None;
}

pub(crate) fn restore(app: &AppHandle) {
    let dir = data_dir(app);
    let selected = {
        let state = app.state::<State>();
        let mut layout = state.layout.lock().unwrap();
        if dir.join("classic.wsz").is_file() {
            let name = fs::read_to_string(dir.join("classic-name.txt"))
                .unwrap_or_else(|_| "Winamp Classic".into());
            layout.imported_skin = Some(name.trim().chars().take(80).collect());
        }
        layout.selected_skin.clone().unwrap_or_else(|| {
            if layout.imported_skin.is_some() {
                "imported"
            } else {
                "sideband"
            }
            .into()
        })
    };
    if select(app, &selected).is_err() {
        set(app, "sideband", None);
    }
}

pub(crate) fn select(app: &AppHandle, id: &str) -> Result<(), String> {
    let skin = match id {
        "sideband" => None,
        "imported" => {
            let name = app
                .state::<State>()
                .layout
                .lock()
                .unwrap()
                .imported_skin
                .clone()
                .ok_or("Import a Winamp skin first.")?;
            let bytes = read_archive(&data_dir(app).join("classic.wsz"))?;
            Some(load(&bytes, name)?)
        }
        _ => {
            let preset = catalog()
                .iter()
                .find(|skin| skin.id == id)
                .ok_or("That skin is not in the bundled collection.")?;
            let asset = app
                .asset_resolver()
                .get(preset.archive_path())
                .ok_or_else(|| format!("Sideband could not find {}.", preset.name))?;
            Some(load(asset.bytes(), preset.name.clone())?)
        }
    };
    set(app, id, skin);
    windows::save(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_archives_and_previews_match_the_catalog() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../frontend");
        let mut ids = std::collections::HashSet::new();
        for preset in catalog() {
            assert!(ids.insert(&preset.id), "duplicate skin id: {}", preset.id);
            let file = assets.join(preset.archive_path());
            let data = read_archive(&file).unwrap();
            let skin = load(&data, preset.name.clone()).unwrap_or_else(|error| {
                panic!("{}: {error}", file.display());
            });
            for sheet in [
                "main", "titlebar", "cbuttons", "posbar", "volume", "shufrep", "text",
            ] {
                assert!(
                    skin.images.contains_key(sheet),
                    "{} is missing {sheet}",
                    preset.id
                );
            }
            let preview = assets.join(format!("skins/{}.png", preset.id));
            assert_eq!(image::image_dimensions(preview).unwrap(), (275, 116));
        }
    }
}

fn import(app: &AppHandle, path: &Path) -> Result<(), String> {
    let name: String = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("Winamp Classic")
        .chars()
        .take(80)
        .collect();
    let bytes = read_archive(path)?;
    let skin = load(&bytes, name.clone())?;
    let dir = data_dir(app);
    let temporary = dir.join("classic.tmp");
    fs::create_dir_all(&dir)
        .and_then(|_| fs::write(&temporary, bytes))
        .and_then(|_| fs::rename(&temporary, dir.join("classic.wsz")))
        .map_err(|error| error.to_string())?;
    let _ = fs::write(dir.join("classic-name.txt"), name);
    set(app, "imported", Some(skin));
    windows::save(app);
    Ok(())
}

pub(crate) fn pick(app: &AppHandle) {
    let handle = app.clone();
    app.dialog()
        .file()
        .set_title("Import Winamp Classic Skin")
        .add_filter("Winamp Classic skin", &["wsz", "zip"])
        .pick_file(move |path| {
            if let Some(path) = path.and_then(|file| file.into_path().ok()) {
                let handle = handle.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(error) = import(&handle, &path) {
                        *handle.state::<State>().notice.lock().unwrap() = Some(error);
                    }
                });
            }
        });
}

//! Cache file-backed font metadata, preserving face order and collection indices.
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

use fontconfig_parser::FontConfig;
use typst_kit::fonts::{embedded, scan, system, FontPath, FontStore};
use typst_library::text::FontInfo;

type Faces = Vec<(PathBuf, u32, FontInfo)>;

pub(super) fn discover() -> FontStore {
    let mut store = FontStore::new();
    store.extend(cached("system", || fingerprint(config()?), system));
    store.extend(embedded());
    for name in ["TYPRST_FONT_PATHS", "TYPST_FONT_PATHS"] {
        let Some(paths) = env::var_os(name) else {
            continue;
        };
        let dirs: Vec<_> = env::split_paths(&paths)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if !dirs.is_empty() {
            store.extend(cached(
                "extra",
                || roots_key(dirs.iter().map(PathBuf::as_path)),
                || dirs.iter().flat_map(|dir| scan(dir)),
            ));
            break;
        }
    }
    store
}

fn cached<I: Iterator<Item = (FontPath, FontInfo)>>(
    name: &str,
    key: impl FnOnce() -> Option<u64>,
    discover: impl FnOnce() -> I,
) -> impl Iterator<Item = (FontPath, FontInfo)> {
    let cache = crate::fontdb::cache_file().and_then(|path| {
        Some((
            path.with_file_name(format!("paged-{name}-0.15.1.json")),
            key()?,
        ))
    });
    let hit = cache.as_ref().and_then(|(path, key)| {
        let (saved, faces): (u64, Faces) = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        (saved == *key).then_some(faces)
    });
    let faces = hit.unwrap_or_else(|| {
        let faces = discover()
            .map(|(font, info)| (font.path, font.index, info))
            .collect();
        if let Some((path, key)) = cache {
            let _ = save(&path, key, &faces);
        }
        faces
    });
    faces
        .into_iter()
        .map(|(path, index, info)| (FontPath { path, index }, info))
}

fn save(path: &Path, key: u64, faces: &Faces) -> io::Result<()> {
    let bytes = serde_json::to_vec(&(key, faces))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file.write_all(&bytes).and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

// Match fontdb 0.23's load_fontconfig, including per-user precedence and includes.
fn config() -> Option<FontConfig> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let mut config = FontConfig::default();
    if let Ok(file) = env::var("FONTCONFIG_FILE") {
        config.merge_config(&file).ok()?;
    } else {
        let user = env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|_| env::var("HOME").map(|h| Path::new(&h).join(".config")))
            .ok()?;
        if config
            .merge_config(&user.join("fontconfig/fonts.conf"))
            .is_err()
        {
            let _ = config.merge_config("/etc/fonts/local.conf");
        }
        config.merge_config("/etc/fonts/fonts.conf").ok()?;
    }
    // With no configured roots fontdb uses a different, platform-specific fallback.
    (!config.dirs.is_empty()).then_some(config)
}

fn fingerprint(config: FontConfig) -> Option<u64> {
    let mut files: Vec<_> = config.config_files.into_iter().collect();
    files.sort_unstable();
    // Only config_files is unordered. The font roots and read_dir order matter.
    roots_key(
        files
            .iter()
            .map(PathBuf::as_path)
            .chain(config.dirs.iter().map(|d| d.path.as_path())),
    )
}

fn roots_key<'a>(roots: impl Iterator<Item = &'a Path>) -> Option<u64> {
    let mut hash = DefaultHasher::new();
    for path in roots {
        if !path.is_absolute() {
            return None;
        }
        stamp(path, &mut hash)?;
    }
    Some(hash.finish())
}

fn stamp(path: &Path, hash: &mut DefaultHasher) -> Option<()> {
    path.as_os_str().hash(hash);
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(()),
        result => result.ok()?,
    };
    (meta.modified().ok()?, meta.len()).hash(hash);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.ino(), meta.ctime(), meta.ctime_nsec()).hash(hash);
    }
    if meta.is_dir() {
        for child in fs::read_dir(path).ok()? {
            stamp(&child.ok()?.path(), hash)?;
        }
    } else if !meta.is_file() {
        // Leave symlink canonicalization and deduplication to fontdb.
        return None;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_nested_additions_updates_and_removals() {
        let root = env::temp_dir().join(format!("typrst-paged-fonts-{}", std::process::id()));
        let mut config = FontConfig::default();
        config.dirs.push(fontconfig_parser::DirData {
            path: root.clone(),
            ..Default::default()
        });
        let key = || fingerprint(config.clone()).unwrap();
        let missing = key();
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("nested")).unwrap();
        let empty = key();
        assert_ne!(missing, empty);
        let font = root.join("nested/a.ttf");
        fs::write(&font, b"font").unwrap();
        let added = key();
        assert_ne!(empty, added);
        assert_eq!(added, key());
        fs::write(&font, b"updated").unwrap();
        let updated = key();
        assert_ne!(added, updated);
        fs::remove_file(font).unwrap();
        assert_ne!(updated, key());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tracks_config_changes_and_root_order() {
        let path = env::temp_dir().join(format!("typrst-fonts-{}.conf", std::process::id()));
        let mut file = fs::File::create_new(&path).unwrap();
        file.write_all(
            br#"<fontconfig><dir prefix="relative">missing-a</dir>
            <dir prefix="relative">missing-b</dir></fontconfig>"#,
        )
        .unwrap();
        let mut config = FontConfig::default();
        config.merge_config(&path).unwrap();
        let before = fingerprint(config.clone()).unwrap();
        file.write_all(b"\n").unwrap();
        let updated = fingerprint(config.clone()).unwrap();
        assert_ne!(before, updated);
        config.dirs.reverse();
        assert_ne!(updated, fingerprint(config).unwrap());
        fs::remove_file(path).unwrap();
    }
}

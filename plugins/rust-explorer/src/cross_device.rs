//! Phones that Windows Phone Link exposes as folders under `%USERPROFILE%\CrossDevice`.
//! Their saved searches (`.search-ms` behind the root `.lnk` shortcuts) are mapped to the real folder they scope.

use std::{fs, path::{Component, Path, PathBuf}};

/// `(phone name, phone root)` for every phone folder CrossDevice created, sorted by name.
pub(crate) fn phones_in(base: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = fs::read_dir(base) else { return Vec::new() };
    let mut phones: Vec<(String, PathBuf)> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().to_str()?.to_string();
            (!name.starts_with('.') && path.is_dir()).then_some((name, path))
        })
        .collect();
    phones.sort_by_key(|(name, _)| name.to_lowercase());
    phones
}

/// Phones exposed by the running Windows Phone Link integration.
pub(crate) fn phones() -> Vec<(String, PathBuf)> {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).map(|p| p.join("CrossDevice"));
    base.as_deref().map(phones_in).unwrap_or_default()
}

/// The folder a Phone Link `.search-ms` shortcut points into, e.g.
/// `Saved Searches\Camera.search-ms` with `::{CLSID}\storage\DCIM` -> `<phone>\storage\DCIM\Camera`.
/// Saved searches over all of `storage` are narrowed by their kind (pictures/videos to the camera folder, etc.).
pub(crate) fn search_ms_folder(search: &Path) -> Option<PathBuf> {
    if !search.extension().is_some_and(|e| e.eq_ignore_ascii_case("search-ms")) { return None; }
    let saved = search.parent()?;
    if !saved.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Saved Searches")) { return None; }
    let root = saved.parent()?;
    let text = fs::read_to_string(search).ok()?;
    let kind = ["video", "picture", "music", "document"].into_iter().find(|k| text.contains(&format!("<kind name=\"{k}\"")));
    for tag in text.split("<include ").skip(1) {
        let tag = tag.split('>').next().unwrap_or(tag);
        let Some(start) = tag.find("path=\"") else { continue };
        let value = &tag[start + 6..];
        let Some(end) = value.find('"') else { continue };
        let Some((_, rel)) = value[..end].strip_prefix("::{")?.split_once('}') else { continue };
        let rel = rel.trim_start_matches(['\\', '/']);
        if rel.is_empty() || Path::new(rel).components().any(|c| !matches!(c, Component::Normal(_))) { continue; }
        let low = rel.to_ascii_lowercase();
        let candidates: &[&str] = match (&*low, kind) {
            ("storage", Some("video")) => &["storage\\DCIM\\Camera", "storage\\Movies", "storage\\DCIM", "storage"],
            ("storage", Some("picture")) => &["storage\\DCIM\\Camera", "storage\\Pictures", "storage\\DCIM", "storage"],
            ("storage", Some("music")) => &["storage\\Music", "storage"],
            ("storage", Some("document")) => &["storage\\Documents", "storage"],
            ("storage\\dcim", Some("video" | "picture")) => &["storage\\DCIM\\Camera", "storage\\DCIM"],
            _ => &[],
        };
        let target = if candidates.is_empty() { root.join(rel) } else { candidates.iter().map(|c| root.join(c)).find(|p| p.is_dir()).unwrap_or_else(|| root.join(rel)) };
        if target.is_dir() { return Some(target); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rx-crossdevice-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn phones_in_lists_phone_directories_sorted() {
        let d = temp("phones");
        fs::create_dir_all(d.join("OnePlus Nord 3 5G")).unwrap();
        fs::create_dir_all(d.join("Pixel")).unwrap();
        fs::write(d.join("not a folder.txt"), "x").unwrap();
        assert_eq!(phones_in(&d).into_iter().map(|(n, _)| n).collect::<Vec<_>>(), ["OnePlus Nord 3 5G", "Pixel"]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn search_ms_maps_crossdevice_scope_to_its_folder() {
        let d = temp("search");
        let phone = d.join("OnePlus Nord 3 5G");
        let saved = phone.join("Saved Searches");
        let dcim = phone.join("storage").join("DCIM");
        fs::create_dir_all(&saved).unwrap();
        fs::create_dir_all(&dcim).unwrap();
        let search = saved.join("Camera.search-ms");
        fs::write(&search, r#"<persistedQuery><query><scope><include path="::{3D7A761B-1EE8-494C-9D3E-5484D316D27E}\storage\DCIM" attributes="1" /><exclude path="::{X}\storage\Recycle bin" /></scope></query></persistedQuery>"#).unwrap();
        assert_eq!(search_ms_folder(&search), Some(dcim));
        // path traversal in a scope is refused
        fs::write(&search, r#"<include path="::{X}\..\outside" />"#).unwrap();
        assert_eq!(search_ms_folder(&search), None);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn media_saved_searches_open_their_media_folder_instead_of_storage_root() {
        let d = temp("media");
        let phone = d.join("OnePlus Nord 3 5G");
        let saved = phone.join("Saved Searches");
        let storage = phone.join("storage");
        let camera = storage.join("DCIM").join("Camera");
        let pictures = storage.join("Pictures");
        let docs = storage.join("Documents");
        for dir in [&saved, &camera, &pictures, &docs] { fs::create_dir_all(dir).unwrap(); }
        let write = |name: &str, xml: &str| {
            let p = saved.join(name);
            fs::write(&p, xml).unwrap();
            search_ms_folder(&p)
        };
        let scope = r#"<include path="::{3D7A761B-1EE8-494C-9D3E-5484D316D27E}\storage" />"#;
        assert_eq!(write("Camera.search-ms", r#"<kind name="video" /><include path="::{X}\storage\DCIM" />"#), Some(camera.clone()));
        assert_eq!(write("Images.search-ms", &format!(r#"<kind name="picture" />{scope}"#)), Some(camera.clone()));
        assert_eq!(write("Videos.search-ms", &format!(r#"<kind name="video" />{scope}"#)), Some(camera));
        assert_eq!(write("Documents.search-ms", &format!(r#"<kind name="document" />{scope}"#)), Some(docs));
        assert_eq!(write("Downloads.search-ms", r#"<kind name="item" /><include path="::{X}\storage\Pictures" />"#), Some(pictures));
        let _ = fs::remove_dir_all(&d);
    }
}


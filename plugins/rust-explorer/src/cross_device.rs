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
/// `Saved Searches\Camera.search-ms` with `::{CLSID}\storage\DCIM` -> `<phone>\storage\DCIM`.
pub(crate) fn search_ms_folder(search: &Path) -> Option<PathBuf> {
    if !search.extension().is_some_and(|e| e.eq_ignore_ascii_case("search-ms")) { return None; }
    let saved = search.parent()?;
    if !saved.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Saved Searches")) { return None; }
    let root = saved.parent()?;
    let text = fs::read_to_string(search).ok()?;
    for tag in text.split("<include ").skip(1) {
        let tag = tag.split('>').next().unwrap_or(tag);
        let Some(start) = tag.find("path=\"") else { continue };
        let value = &tag[start + 6..];
        let Some(end) = value.find('"') else { continue };
        let Some((_, rel)) = value[..end].strip_prefix("::{")?.split_once('}') else { continue };
        let rel = rel.trim_start_matches(['\\', '/']);
        if rel.is_empty() || Path::new(rel).components().any(|c| !matches!(c, Component::Normal(_))) { continue; }
        let target = root.join(rel);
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
}

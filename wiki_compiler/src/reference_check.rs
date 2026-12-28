use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::stats::Stats;

/// Everything one `data.json` points at that has to exist.
pub struct PageReferences {
    /// The `data.json`, relative to the wiki root. This is the file to fix, so
    /// it is what an error is reported against.
    pub data_json: PathBuf,
    /// Image paths, as written.
    pub images: BTreeSet<String>,
    /// Button targets, as written. Each one should be a page.
    pub links: BTreeSet<String>,
}

/// The `data.json` keys whose string value is an image path: `"image"` (the top
/// of page image), `"Image"` and `"path"`, which holds the path when an image
/// is written as an object, such as each entry of an `ImageGroup`.
const IMAGE_KEYS: [&str; 3] = ["image", "Image", "path"];

/// What a button starts with inside any text: `[[[button:Label][target]]]`.
const BUTTON_START: &str = "[[[button:";

/// Collects every image path and button target in a parsed `data.json`.
///
/// Images are only the values under `IMAGE_KEYS`, so a `Text` line that happens
/// to end in `.png` is not mistaken for one. Buttons can sit in any text, such
/// as `Text`, `TextCustom` or a table cell, so every other string is searched.
/// Hyperlinks are not pages, so they are not collected.
///
/// Both are sets, so something used twice on a page is reported once, and the
/// report reads the same on every run.
pub fn collect_references(data_json: PathBuf, json: &Value) -> PageReferences {
    let mut references = PageReferences {
        data_json,
        images: BTreeSet::new(),
        links: BTreeSet::new(),
    };
    collect_into(json, &mut references);
    references
}

/// Adds everything `value` points at to `found`, descending into arrays and
/// objects.
fn collect_into(value: &Value, found: &mut PageReferences) {
    match value {
        Value::String(text) => {
            // Each piece after a `BUTTON_START` ends before the next one, so a
            // malformed button cannot take the following button's target.
            for button in text.split(BUTTON_START).skip(1) {
                // An empty target is a button that goes nowhere on purpose.
                if let Some((_, rest)) = button.split_once("][")
                    && let Some((target, _)) = rest.split_once("]]]")
                    && !target.is_empty()
                {
                    found.links.insert(target.to_string());
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_into(item, found)),
        Value::Object(map) => {
            for (key, item) in map {
                match item {
                    Value::String(path) if IMAGE_KEYS.contains(&key.as_str()) => {
                        found.images.insert(path.clone());
                    }
                    _ => collect_into(item, found),
                }
            }
        }
        _ => {}
    }
}

/// Turns a path written in a `data.json` into one relative to the wiki root.
///
/// A path starting with `/` is from the wiki root, anything else is from the
/// folder of the `data.json` that holds it, and `..` goes up a folder. This is
/// done on the text of the path, because the result is compared with paths the
/// build already knows, not looked up on disk.
///
/// `None` means the path climbs out of the wiki.
///
/// For example, from `Main Window/Settings`, `Cache.png` is
/// `Main Window/Settings/Cache.png` and `/_Guides/Codecs` is `_Guides/Codecs`.
fn resolve(data_json_folder: &Path, path: &str) -> Option<PathBuf> {
    let (mut resolved, relative) = match path.strip_prefix('/') {
        Some(from_root) => (PathBuf::new(), from_root),
        None => (data_json_folder.to_path_buf(), path),
    };

    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            // `pop` is false when there is no folder left to go up out of.
            Component::ParentDir => resolved.pop().then_some(())?,
            _ => {}
        }
    }

    Some(resolved)
}

/// Records an error for every image or linked page a `data.json` points at
/// that does not exist.
///
/// This is the opposite of `find_unused_images`. That one finds an image
/// nothing points at, which is harmless. These are pointers to nothing, which
/// the app shows as a broken image or a button that goes nowhere.
///
/// `claims` is every output path the build wrote or planned to write, from
/// `claim_output`. Every route an image takes into the Wiki goes through it: a
/// copied PNG, a rendered SVG and a genlist crop, the last of which only exists
/// if its colour was found in the SVG.
///
/// `pages` is every folder holding a `data.json`, relative to the wiki root.
///
/// Both come from what the build already knows, so the disk is not read. This
/// has to run after every file has been handled, or an image that is still
/// being planned would be reported as missing.
///
/// Paths are compared exactly, including case, so `main.png` does not pass for
/// `Main.png` on Windows and macOS only to fail elsewhere.
pub fn report_missing_references(
    references: &[PageReferences],
    claims: &HashMap<PathBuf, Vec<String>>,
    pages: &HashSet<PathBuf>,
    target_dir: &Path,
    stats: &Stats,
) {
    for reference in references {
        let folder = reference.data_json.parent().unwrap_or(Path::new(""));
        let report = |message: String| {
            stats.record_error(reference.data_json.display().to_string(), message);
        };

        for image in &reference.images {
            if !resolve(folder, image)
                .is_some_and(|path| claims.contains_key(&target_dir.join(path)))
            {
                report(format!(
                    "points at '{image}', which isn't in the compiled Wiki"
                ));
            }
        }

        for link in &reference.links {
            if !resolve(folder, link).is_some_and(|path| pages.contains(&path)) {
                report(format!("has a button to '{link}', which isn't a page"));
            }
        }
    }
}

/// The images that no page anywhere in the wiki points at.
///
/// Such an image is still built into the Wiki but never shown, so it is only
/// worth a warning.
///
/// `images` are source files relative to the wiki root. An SVG or SVGZ is
/// looked up as the PNG it renders to, because that is the name a `data.json`
/// has to use.
pub fn find_unused_images<'a>(
    images: &'a [PathBuf],
    references: &[PageReferences],
) -> Vec<&'a PathBuf> {
    let used: HashSet<PathBuf> = references
        .iter()
        .flat_map(|reference| {
            let folder = reference.data_json.parent().unwrap_or(Path::new(""));
            reference
                .images
                .iter()
                .filter_map(move |image| resolve(folder, image))
        })
        .collect();

    images
        .iter()
        .filter(|image| !used.contains(&image.with_extension("png")))
        .collect()
}

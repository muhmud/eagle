//! The files every page loads, built into eagle so that a page needs nothing from the
//! internet, and the widgets of the directory that `--widgets` names.
//!
//!   asset    a file at `/assets/{file}?v={hash}`, whose hash of its bytes changes when
//!            they do, so that a browser may keep it for good
//!   widget   a script from the widgets directory that defines the custom element
//!            `<eagle-{name}>` for `ui.widget { name = "{name}" }`; see README.md
//!
//! NOTE: the vendored files are those of `assets/vendor/`, whose versions README.md lists.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context, Result};

pub struct Asset {
    pub file: &'static str,
    pub body: &'static [u8],
    pub kind: &'static str,
}

pub const ASSETS: &[Asset] = &[
    Asset {
        file: "eagle.css",
        body: include_bytes!("eagle.css"),
        kind: "text/css",
    },
    Asset {
        file: "eagle.js",
        body: include_bytes!("eagle.js"),
        kind: "text/javascript",
    },
    Asset {
        file: "vega.min.js",
        body: include_bytes!("../assets/vendor/vega.min.js"),
        kind: "text/javascript",
    },
    Asset {
        file: "vega-lite.min.js",
        body: include_bytes!("../assets/vendor/vega-lite.min.js"),
        kind: "text/javascript",
    },
    Asset {
        file: "vega-embed.min.js",
        body: include_bytes!("../assets/vendor/vega-embed.min.js"),
        kind: "text/javascript",
    },
    Asset {
        file: "world-110m.json",
        body: include_bytes!("../assets/vendor/world-110m.json"),
        kind: "application/json",
    },
];

/// The scripts a page loads, in order.
pub const SCRIPTS: [&str; 4] = ["vega.min.js", "vega-lite.min.js", "vega-embed.min.js", "eagle.js"];

pub fn find(file: &str) -> Option<&'static Asset> {
    ASSETS.iter().find(|asset| asset.file == file)
}

fn hash(body: &[u8]) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut hasher);
    format!("{:012x}", hasher.finish() & 0xffff_ffff_ffff)
}

/// The URL of the asset `file`.
pub fn url(file: &str) -> String {
    static URLS: OnceLock<HashMap<&'static str, String>> = OnceLock::new();
    let urls = URLS.get_or_init(|| {
        ASSETS
            .iter()
            .map(|asset| (asset.file, format!("/assets/{}?v={}", asset.file, hash(asset.body))))
            .collect()
    });
    urls.get(file).cloned().unwrap_or_else(|| format!("/assets/{file}"))
}

/// The numeric ISO code of a country, by its English name or its two- or three-letter
/// code, in lower case, which the map of `world-110m.json` names its shapes by.
pub fn country(key: &str) -> Option<i64> {
    static CODES: OnceLock<HashMap<String, i64>> = OnceLock::new();
    let codes = CODES.get_or_init(|| {
        let mut codes = HashMap::new();
        let list: serde_json::Value =
            serde_json::from_slice(include_bytes!("../assets/vendor/countries.json")).unwrap_or_default();
        for country in list.as_array().into_iter().flatten() {
            let Some(id) = country["id"].as_i64() else { continue };
            for key in ["a2", "a3", "name"] {
                if let Some(text) = country[key].as_str() {
                    codes.insert(text.to_lowercase(), id);
                }
            }
            codes.insert(id.to_string(), id);
        }
        for (alias, id) in [
            ("usa", 840),
            ("united states", 840),
            ("uk", 826),
            ("great britain", 826),
            ("england", 826),
            ("russia", 643),
            ("south korea", 410),
            ("north korea", 408),
            ("iran", 364),
            ("vietnam", 704),
            ("syria", 760),
            ("bolivia", 68),
            ("venezuela", 862),
            ("tanzania", 834),
            ("laos", 418),
            ("czech republic", 203),
            ("czechia", 203),
            ("taiwan", 158),
        ] {
            codes.insert(alias.to_string(), id);
        }
        codes
    });
    codes.get(&key.trim().to_lowercase()).copied()
}

/// The widgets of `dir`, each a file `{name}.js` whose name is lowercase letters and `-`,
/// by name.
pub fn widgets(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut widgets = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("cannot read the widgets in {}", dir.display()))? {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".js"))
        else {
            continue;
        };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
            continue;
        }
        widgets.push((name.to_string(), std::fs::read(&path)?));
    }
    widgets.sort();
    Ok(widgets)
}

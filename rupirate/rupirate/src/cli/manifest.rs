//! Safe `Cargo.toml` reading and editing.
//!
//! Edits go through `toml_edit`, the same crate Cargo uses for
//! manifest edits, so comments, ordering, and formatting outside the
//! edited entry survive untouched. A manifest that does not parse is
//! refused with the parse error, never rewritten. Writes are atomic:
//! the new content lands in a sibling temp file and is renamed over
//! the manifest, so an interrupted run cannot leave a half-written
//! `Cargo.toml`.

use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

use super::error::{Error, Result};

/// Refuse absurd manifests instead of trying to edit them. Real
/// `Cargo.toml` files are kilobytes; 8 MiB is already generous.
const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;

/// Which dependency table edits land in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepTable {
    /// `[dependencies]` of a package manifest.
    Dependencies,
    /// `[workspace.dependencies]` of a workspace root with no package.
    WorkspaceDependencies,
}

/// A parsed manifest plus the path it came from.
pub struct Manifest {
    pub path: PathBuf,
    doc: DocumentMut,
    original: String,
}

/// How one dependency is declared, whatever shape it takes in TOML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepInfo {
    /// The key in the dependency table (may differ from the crate
    /// name when renamed with `package = "..."`).
    pub key: String,
    /// The real crate name (`package` field, else the key).
    pub crate_name: String,
    pub version_req: Option<String>,
    pub features: Vec<String>,
    pub path: Option<String>,
}

impl Manifest {
    /// Load and parse a manifest. Malformed TOML and oversized files
    /// are refused clearly; nothing is modified.
    pub fn load(path: &Path) -> Result<Manifest> {
        let meta = std::fs::metadata(path)
            .map_err(|e| Error::user(format!("cannot read `{}`: {e}", path.display())))?;
        if meta.len() > MAX_MANIFEST_BYTES {
            return Err(Error::user(format!(
                "`{}` is {} bytes, over the {MAX_MANIFEST_BYTES}-byte safety limit; refusing to edit it",
                path.display(),
                meta.len()
            )));
        }
        let original = std::fs::read_to_string(path)
            .map_err(|e| Error::user(format!("cannot read `{}`: {e}", path.display())))?;
        Self::parse(path.to_path_buf(), original)
    }

    /// Parse manifest text (the testable core of [`Manifest::load`]).
    pub fn parse(path: PathBuf, text: String) -> Result<Manifest> {
        let doc = text.parse::<DocumentMut>().map_err(|e| {
            Error::user(format!(
                "`{}` is not valid TOML, refusing to edit it:\n{e}",
                path.display()
            ))
        })?;
        Ok(Manifest {
            path,
            doc,
            original: text,
        })
    }

    /// The dependency table this manifest takes edits in: package
    /// manifests use `[dependencies]`; a workspace root without a
    /// package uses `[workspace.dependencies]`, which members then
    /// inherit with `workspace = true`.
    pub fn dep_table(&self) -> DepTable {
        if self.doc.get("package").is_some() || self.doc.get("workspace").is_none() {
            DepTable::Dependencies
        } else {
            DepTable::WorkspaceDependencies
        }
    }

    fn table(&self) -> Option<&dyn toml_edit::TableLike> {
        match self.dep_table() {
            DepTable::Dependencies => self.doc.get("dependencies").and_then(|i| i.as_table_like()),
            DepTable::WorkspaceDependencies => self
                .doc
                .get("workspace")
                .and_then(|i| i.as_table_like())
                .and_then(|w| w.get("dependencies"))
                .and_then(|i| i.as_table_like()),
        }
    }

    fn table_mut(&mut self) -> &mut dyn toml_edit::TableLike {
        match self.dep_table() {
            DepTable::Dependencies => {
                if self.doc.get("dependencies").is_none() {
                    self.doc["dependencies"] = Item::Table(Table::new());
                }
                self.doc["dependencies"]
                    .as_table_like_mut()
                    .expect("dependencies table just ensured")
            }
            DepTable::WorkspaceDependencies => {
                if self.doc["workspace"].get("dependencies").is_none() {
                    self.doc["workspace"]["dependencies"] = Item::Table(Table::new());
                }
                self.doc["workspace"]["dependencies"]
                    .as_table_like_mut()
                    .expect("workspace dependencies table just ensured")
            }
        }
    }

    /// Every dependency in the edit table, in declaration order.
    pub fn dependencies(&self) -> Vec<DepInfo> {
        let Some(table) = self.table() else {
            return Vec::new();
        };
        table
            .iter()
            .map(|(key, item)| dep_info(key, item))
            .collect()
    }

    /// Find a dependency by real crate name, following renames.
    pub fn find_dep(&self, crate_name: &str) -> Option<DepInfo> {
        self.dependencies()
            .into_iter()
            .find(|d| d.crate_name == crate_name)
    }

    /// True when the manifest declares `[target.*.dependencies]`
    /// entries, which this CLI deliberately does not edit.
    pub fn has_target_deps(&self) -> bool {
        self.doc
            .get("target")
            .and_then(|i| i.as_table_like())
            .map(|t| {
                t.iter().any(|(_, v)| {
                    v.as_table_like()
                        .map(|inner| inner.contains_key("dependencies"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false)
    }

    /// Insert or replace a dependency as an inline table with the
    /// given version requirement and features, preserving any other
    /// keys (`path`, `default-features`, ...) already present.
    pub fn set_dep(&mut self, crate_name: &str, version_req: &str, features: &[String]) {
        let key = self
            .find_dep(crate_name)
            .map(|d| d.key)
            .unwrap_or_else(|| crate_name.to_owned());
        let table = self.table_mut();
        let mut inline = match table.get(&key) {
            Some(Item::Value(Value::InlineTable(t))) => t.clone(),
            Some(Item::Table(t)) => {
                let mut it = InlineTable::new();
                for (k, v) in t.iter() {
                    if let Some(val) = v.as_value() {
                        it.insert(k, val.clone());
                    }
                }
                it
            }
            _ => InlineTable::new(),
        };
        if key != crate_name {
            inline.insert("package", Value::from(crate_name));
        }
        inline.insert("version", Value::from(version_req));
        if features.is_empty() {
            inline.remove("features");
        } else {
            let mut arr = Array::new();
            for f in features {
                arr.push(f.as_str());
            }
            inline.insert("features", Value::Array(arr));
        }
        table.insert(&key, Item::Value(Value::InlineTable(inline)));
    }

    /// Remove a dependency by real crate name. Returns true when an
    /// entry was removed.
    pub fn remove_dep(&mut self, crate_name: &str) -> bool {
        let Some(dep) = self.find_dep(crate_name) else {
            return false;
        };
        self.table_mut().remove(&dep.key).is_some()
    }

    /// The edited manifest text.
    pub fn render(&self) -> String {
        self.doc.to_string()
    }

    /// True when edits changed anything.
    pub fn is_changed(&self) -> bool {
        self.render() != self.original
    }

    /// Write the manifest back atomically, or, under `dry_run`,
    /// write nothing. Returns the rendered text either way so the
    /// caller can show what would change.
    pub fn save(&self, dry_run: bool) -> Result<String> {
        let rendered = self.render();
        if dry_run || rendered == self.original {
            return Ok(rendered);
        }
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let tmp = dir.join(".Cargo.toml.rupirate-tmp");
        std::fs::write(&tmp, &rendered)
            .map_err(|e| Error::user(format!("cannot write `{}`: {e}", tmp.display())))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            Error::user(format!("cannot replace `{}`: {e}", self.path.display()))
        })?;
        Ok(rendered)
    }
}

fn dep_info(key: &str, item: &Item) -> DepInfo {
    let mut info = DepInfo {
        key: key.to_owned(),
        crate_name: key.to_owned(),
        version_req: None,
        features: Vec::new(),
        path: None,
    };
    match item {
        Item::Value(Value::String(s)) => {
            info.version_req = Some(s.value().clone());
        }
        Item::Value(Value::InlineTable(t)) => {
            fill_from(&mut info, |k| t.get(k));
        }
        Item::Table(t) => {
            fill_from(&mut info, |k| t.get(k).and_then(|i| i.as_value()));
        }
        _ => {}
    }
    info
}

fn fill_from<'a>(info: &mut DepInfo, get: impl Fn(&str) -> Option<&'a Value>) {
    if let Some(Value::String(s)) = get("package") {
        info.crate_name = s.value().clone();
    }
    if let Some(Value::String(s)) = get("version") {
        info.version_req = Some(s.value().clone());
    }
    if let Some(Value::String(s)) = get("path") {
        info.path = Some(s.value().clone());
    }
    if let Some(Value::Array(arr)) = get("features") {
        info.features = arr
            .iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s.value().clone()),
                _ => None,
            })
            .collect();
    }
}

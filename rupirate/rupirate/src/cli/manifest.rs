//! Safe `Cargo.toml` reading and editing.
//!
//! Edits go through `toml_edit`, the same crate Cargo uses for
//! manifest edits, so comments, ordering, and formatting outside the
//! edited entry survive untouched. A manifest that does not parse is
//! refused with the parse error, never rewritten. Writes are atomic:
//! the new content lands in a sibling temp file and is renamed over
//! the manifest, so an interrupted run cannot leave a half-written
//! `Cargo.toml`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
    /// `git = "..."` source, when present: the code does not come
    /// from crates.io, whatever the version requirement says.
    pub git: Option<String>,
    /// `registry = "..."` alternate registry, when present.
    pub registry: Option<String>,
    /// `workspace = true`: the requirement lives in the workspace
    /// root and must never gain a `version` key here.
    pub workspace: bool,
    /// Fields present but of the wrong type (`features = [42]`,
    /// `version = 1`, a dependency that is not a string or table).
    /// Cargo rejects these; doctor reports them instead of the
    /// CLI silently reading past them.
    pub invalid: Vec<String>,
}

impl DepInfo {
    /// True when the dependency's source is overridden away from
    /// crates.io (path, git, or an alternate registry).
    pub fn has_source_override(&self) -> bool {
        self.path.is_some() || self.git.is_some() || self.registry.is_some()
    }
}

impl Manifest {
    /// Load and parse a manifest. Malformed TOML and oversized files
    /// are refused clearly; nothing is modified.
    pub fn load(path: &Path) -> Result<Manifest> {
        let bytes = read_regular_file(path)?;
        let original = String::from_utf8(bytes).map_err(|_| {
            Error::user(format!(
                "`{}` is not valid UTF-8; refusing to edit it",
                path.display()
            ))
        })?;
        Self::parse(path.to_path_buf(), original)
    }

    /// Parse manifest text (the testable core of [`Manifest::load`]).
    pub fn parse(path: PathBuf, text: String) -> Result<Manifest> {
        if text.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(Error::user(format!(
                "`{}` is over the {MAX_MANIFEST_BYTES}-byte safety limit; refusing to edit it",
                path.display()
            )));
        }
        let doc = text.parse::<DocumentMut>().map_err(|e| {
            // Report position and reason only. toml_edit's Display
            // echoes the offending source line, which can carry a
            // secret a user pasted into the manifest into stderr
            // and CI logs.
            let position = e.span().map(|span| {
                let upto = &text.as_bytes()[..span.start.min(text.len())];
                let line = upto.iter().filter(|b| **b == b'\n').count() + 1;
                let column =
                    upto.len() - upto.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1) + 1;
                format!(" at line {line}, column {column}")
            });
            Error::user(format!(
                "`{}` is not valid TOML, refusing to edit it{position}: {message}",
                path.display(),
                position = position.unwrap_or_default(),
                message = e.message(),
            ))
        })?;
        validate_structure(&path, &doc)?;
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
        // Inline tables (`workspace = { members = [] }`) must be
        // converted to regular tables before mutation: assigning
        // into a nested inline table through toml_edit indexing
        // silently does nothing, which used to report "updated"
        // while writing an unchanged manifest.
        fn ensure_table(item: &mut Item) {
            if let Item::Value(Value::InlineTable(inline)) = item {
                let mut table = Table::new();
                for (k, v) in inline.iter() {
                    table.insert(k, Item::Value(v.clone()));
                }
                *item = Item::Table(table);
            }
        }
        match self.dep_table() {
            DepTable::Dependencies => {
                if self.doc.get("dependencies").is_none() {
                    self.doc["dependencies"] = Item::Table(Table::new());
                }
                ensure_table(&mut self.doc["dependencies"]);
                self.doc["dependencies"]
                    .as_table_like_mut()
                    .expect("dependencies table validated at load")
            }
            DepTable::WorkspaceDependencies => {
                ensure_table(&mut self.doc["workspace"]);
                if self.doc["workspace"].get("dependencies").is_none() {
                    self.doc["workspace"]["dependencies"] = Item::Table(Table::new());
                }
                ensure_table(&mut self.doc["workspace"]["dependencies"]);
                self.doc["workspace"]["dependencies"]
                    .as_table_like_mut()
                    .expect("workspace dependencies table validated at load")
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

    /// Label of the table edits land in, for doctor messages.
    pub fn edit_table_label(&self) -> &'static str {
        match self.dep_table() {
            DepTable::Dependencies => "dependencies",
            DepTable::WorkspaceDependencies => "workspace.dependencies",
        }
    }

    /// Every dependency in every table Cargo reads: the edit
    /// table, dev/build dependencies, workspace dependencies, and
    /// target-specific tables. Doctor scans all of them; checking
    /// only `[dependencies]` would miss a bogus facade feature or
    /// a git-sourced crate hiding in `[dev-dependencies]`.
    pub fn all_dependencies(&self) -> Vec<(String, DepInfo)> {
        let mut out: Vec<(String, DepInfo)> = Vec::new();
        let mut push_table = |label: &str, table: Option<&dyn toml_edit::TableLike>| {
            if let Some(table) = table {
                for (key, item) in table.iter() {
                    out.push((label.to_owned(), dep_info(key, item)));
                }
            }
        };
        for label in ["dependencies", "dev-dependencies", "build-dependencies"] {
            push_table(label, self.doc.get(label).and_then(|i| i.as_table_like()));
        }
        push_table(
            "workspace.dependencies",
            self.doc
                .get("workspace")
                .and_then(|i| i.as_table_like())
                .and_then(|w| w.get("dependencies"))
                .and_then(|i| i.as_table_like()),
        );
        if let Some(targets) = self.doc.get("target").and_then(|i| i.as_table_like()) {
            for (cfg, item) in targets.iter() {
                if let Some(inner) = item.as_table_like() {
                    for label in ["dependencies", "dev-dependencies", "build-dependencies"] {
                        push_table(
                            &format!("target.{cfg}.{label}"),
                            inner.get(label).and_then(|i| i.as_table_like()),
                        );
                    }
                }
            }
        }
        out
    }

    /// `[patch.<registry>]` and `[replace]` entries: source
    /// replacements that decide what code actually builds,
    /// whatever the version requirements claim.
    pub fn patch_entries(&self) -> Vec<(String, DepInfo)> {
        let mut out = Vec::new();
        if let Some(patch) = self.doc.get("patch").and_then(|i| i.as_table_like()) {
            for (registry, item) in patch.iter() {
                if let Some(table) = item.as_table_like() {
                    for (key, dep) in table.iter() {
                        out.push((format!("patch.{registry}"), dep_info(key, dep)));
                    }
                }
            }
        }
        if let Some(replace) = self.doc.get("replace").and_then(|i| i.as_table_like()) {
            for (key, dep) in replace.iter() {
                out.push(("replace".to_owned(), dep_info(key, dep)));
            }
        }
        out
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
        self.edit_dep(crate_name, Some(version_req), features);
    }

    /// Replace only the feature list, leaving every other key
    /// (`version`, `path`, `workspace`, ...) exactly as declared.
    /// For a source-overridden or workspace-inherited facade,
    /// `remove` must not inject a crates.io `version` beside
    /// `path`/`workspace = true` or silently drop a stray one.
    pub fn set_dep_features(&mut self, crate_name: &str, features: &[String]) {
        self.edit_dep(crate_name, None, features);
    }

    fn edit_dep(&mut self, crate_name: &str, version_req: Option<&str>, features: &[String]) {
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
        // A `workspace = true` dependency inherits its requirement
        // from the workspace root; Cargo rejects a `version` key
        // beside it, so never add one.
        if let Some(version_req) = version_req {
            let inherits = matches!(inline.get("workspace"), Some(Value::Boolean(b)) if *b.value());
            if inherits {
                inline.remove("version");
            } else {
                inline.insert("version", Value::from(version_req));
            }
        }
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
        // Refuse to replace a manifest that changed on disk since
        // it was read (another editor, another CLI run): silently
        // overwriting would lose that change. A narrow race
        // remains between this check and the rename; it cannot be
        // closed portably without locking Cargo itself does not do.
        // Same regular-file / O_NONBLOCK discipline as load():
        // a manifest swapped for a FIFO or device since it was
        // read must refuse here, not hang or stream forever.
        match read_regular_file(&self.path) {
            Ok(current) if current == self.original.as_bytes() => {}
            Ok(_) => {
                return Err(Error::user(format!(
                    "`{}` changed on disk since it was read; refusing to overwrite it, re-run the command",
                    self.path.display()
                )));
            }
            Err(e) => return Err(e),
        }
        let meta = std::fs::metadata(&self.path)
            .map_err(|e| Error::user(format!("cannot stat `{}`: {e}", self.path.display())))?;
        if meta.permissions().readonly() {
            return Err(Error::user(format!(
                "`{}` is read-only; refusing to replace it",
                self.path.display()
            )));
        }
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        // Unpredictable sibling temp file, created with O_EXCL:
        // a pre-planted symlink at a guessed temp path (the old
        // fixed `.Cargo.toml.rupirate-tmp`) must never be followed
        // and truncated. Starts owner-only; the manifest's own
        // mode is applied before the rename so a 0600 manifest
        // does not come back world-readable.
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut tmp_file = None;
        let mut tmp_path = PathBuf::new();
        for _ in 0..16 {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            tmp_path = dir.join(format!(
                ".Cargo.toml.rupirate-tmp-{}-{stamp}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&tmp_path) {
                Ok(f) => {
                    tmp_file = Some(f);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(Error::user(format!(
                        "cannot write `{}`: {e}",
                        tmp_path.display()
                    )));
                }
            }
        }
        let mut tmp_file = tmp_file.ok_or_else(|| {
            Error::user(format!(
                "cannot create a temp file beside `{}`",
                self.path.display()
            ))
        })?;
        let write_result = (|| -> std::io::Result<()> {
            tmp_file.write_all(rendered.as_bytes())?;
            tmp_file.sync_all()?;
            tmp_file.set_permissions(meta.permissions())?;
            drop(tmp_file);
            std::fs::rename(&tmp_path, &self.path)?;
            #[cfg(unix)]
            {
                // Make the rename itself durable.
                if let Ok(dir_file) = std::fs::File::open(dir) {
                    let _ = dir_file.sync_all();
                }
            }
            Ok(())
        })();
        if let Err(e) = write_result {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(Error::user(format!(
                "cannot replace `{}`: {e}",
                self.path.display()
            )));
        }
        Ok(rendered)
    }
}

/// Read a manifest with the discipline both `load` and `save`'s
/// re-read need: refuse anything that is not a regular file
/// before opening it (a FIFO would block, a device like
/// /dev/zero reached through a symlink would stream forever),
/// open `O_NONBLOCK` on Unix so a path swapped for a FIFO after
/// the metadata check still cannot hang, re-check the opened
/// file, and cap the read so a growing file cannot exhaust
/// memory.
fn read_regular_file(path: &Path) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path)
        .map_err(|e| Error::user(format!("cannot read `{}`: {e}", path.display())))?;
    if !meta.is_file() {
        return Err(Error::user(format!(
            "`{}` is not a regular file; refusing to edit it",
            path.display()
        )));
    }
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err(Error::user(format!(
            "`{}` is {} bytes, over the {MAX_MANIFEST_BYTES}-byte safety limit; refusing to edit it",
            path.display(),
            meta.len()
        )));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0o4000); // O_NONBLOCK
    }
    let file = options
        .open(path)
        .map_err(|e| Error::user(format!("cannot read `{}`: {e}", path.display())))?;
    if !file.metadata().map(|m| m.is_file()).unwrap_or(false) {
        return Err(Error::user(format!(
            "`{}` is not a regular file; refusing to edit it",
            path.display()
        )));
    }
    let mut bytes = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::user(format!("cannot read `{}`: {e}", path.display())))?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(Error::user(format!(
            "`{}` is over the {MAX_MANIFEST_BYTES}-byte safety limit; refusing to edit it",
            path.display()
        )));
    }
    Ok(bytes)
}

fn dep_info(key: &str, item: &Item) -> DepInfo {
    let mut info = DepInfo {
        key: key.to_owned(),
        crate_name: key.to_owned(),
        version_req: None,
        features: Vec::new(),
        path: None,
        git: None,
        registry: None,
        workspace: false,
        invalid: Vec::new(),
    };
    match item {
        Item::Value(Value::String(s)) => {
            info.version_req = Some(s.value().clone());
        }
        Item::Value(Value::InlineTable(t)) => {
            fill_from(&mut info, |k| t.get(k).map(|v| Some(v.clone())));
        }
        Item::Table(t) => {
            // A key present as a sub-table is present-but-wrong-type,
            // which `fill_from` records instead of reading past.
            fill_from(&mut info, |k| t.get(k).map(|i| i.as_value().cloned()));
        }
        _ => {
            info.invalid
                .push("dependency entry is not a version string or a table".to_owned());
        }
    }
    info
}

/// `get` returns `None` when the key is absent, `Some(None)` when
/// it is present but not a plain value, `Some(Some(value))` when
/// it is a value whose type still has to be checked.
fn fill_from(info: &mut DepInfo, get: impl Fn(&str) -> Option<Option<Value>>) {
    let string_field = |info: &mut DepInfo, field: &str| -> Option<String> {
        match get(field) {
            None => None,
            Some(Some(Value::String(s))) => Some(s.value().clone()),
            Some(_) => {
                info.invalid.push(format!("`{field}` is not a string"));
                None
            }
        }
    };
    if let Some(package) = string_field(info, "package") {
        info.crate_name = package;
    }
    info.version_req = string_field(info, "version");
    info.path = string_field(info, "path");
    info.git = string_field(info, "git");
    info.registry = string_field(info, "registry");
    match get("workspace") {
        None => {}
        Some(Some(Value::Boolean(b))) => info.workspace = *b.value(),
        Some(_) => info.invalid.push("`workspace` is not a boolean".to_owned()),
    }
    match get("features") {
        None => {}
        Some(Some(Value::Array(arr))) => {
            for v in arr.iter() {
                match v {
                    Value::String(s) => info.features.push(s.value().clone()),
                    _ => info
                        .invalid
                        .push("`features` contains a non-string entry".to_owned()),
                }
            }
        }
        Some(_) => info.invalid.push("`features` is not an array".to_owned()),
    }
}

/// Refuse manifests whose dependency tables are not tables.
/// `dependencies = "evil"` is valid TOML but not a manifest Cargo
/// accepts, and editing around it used to panic in `table_mut`.
/// Refusing at load keeps every later edit panic-free and makes
/// `doctor` report it as a problem instead of a clean bill.
fn validate_structure(path: &Path, doc: &DocumentMut) -> Result<()> {
    fn is_table(item: &Item) -> bool {
        matches!(item, Item::Table(_)) || matches!(item, Item::Value(Value::InlineTable(_)))
    }
    fn check(path: &Path, label: &str, item: Option<&Item>) -> Result<()> {
        match item {
            None => Ok(()),
            Some(item) if is_table(item) => Ok(()),
            Some(_) => Err(Error::user(format!(
                "`{}`: `{label}` is not a table; refusing to edit a manifest Cargo would reject",
                path.display()
            ))),
        }
    }
    for label in [
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "patch",
        "replace",
        "target",
        "workspace",
        "package",
    ] {
        check(path, label, doc.get(label))?;
    }
    if let Some(workspace) = doc.get("workspace").and_then(|i| i.as_table_like()) {
        check(
            path,
            "workspace.dependencies",
            workspace.get("dependencies"),
        )?;
    }
    if let Some(patch) = doc.get("patch").and_then(|i| i.as_table_like()) {
        for (registry, item) in patch.iter() {
            check(path, &format!("patch.{registry}"), Some(item))?;
        }
    }
    if let Some(targets) = doc.get("target").and_then(|i| i.as_table_like()) {
        for (cfg, item) in targets.iter() {
            check(path, &format!("target.{cfg}"), Some(item))?;
            if let Some(inner) = item.as_table_like() {
                for label in ["dependencies", "dev-dependencies", "build-dependencies"] {
                    check(path, &format!("target.{cfg}.{label}"), inner.get(label))?;
                }
            }
        }
    }
    Ok(())
}

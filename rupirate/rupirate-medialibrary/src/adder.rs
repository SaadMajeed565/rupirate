//! Adding media to a model.
//!
//! [`MediaAdder`] is the adding concept, like upstream's file
//! adder: name the owner once, set the collection, name, file name,
//! MIME type, and custom properties as builder steps, then finish
//! with the source (`add_bytes`, `add_from_url`, and so on). It
//! replaces the seven- and eight-argument `add_media*` calls, which
//! remain as deprecated shims.

use std::path::Path;

use crate::library::MediaLibrary;
use crate::media::Media;

/// Adds one file to a model. Start one with
/// [`MediaLibrary::adder`].
pub struct MediaAdder<'a> {
    library: &'a MediaLibrary,
    model_type: String,
    model_id: i64,
    collection: String,
    name: Option<String>,
    file_name: Option<String>,
    mime_type: Option<String>,
    custom_properties: Option<serde_json::Value>,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> MediaAdder<'a> {
    pub(crate) fn new(library: &'a MediaLibrary, model_type: String, model_id: i64) -> Self {
        Self {
            library,
            model_type,
            model_id,
            collection: "default".to_string(),
            name: None,
            file_name: None,
            mime_type: None,
            custom_properties: None,
        }
    }

    /// The collection the file belongs to (default: `"default"`).
    pub fn collection(mut self, collection: impl Into<String>) -> Self {
        self.collection = collection.into();
        self
    }

    /// The display name, without extension. Defaults to the file
    /// name's stem.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The stored file name, with extension. For URL and disk
    /// sources this overrides the name taken from the URL or path.
    pub fn file_name(mut self, file_name: impl Into<String>) -> Self {
        self.file_name = Some(file_name.into());
        self
    }

    /// The claimed MIME type, verified against the bytes. When
    /// unset, the sniffed type is stored.
    pub fn mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = Some(mime_type.into());
        self
    }

    /// Arbitrary JSON custom properties for the media row.
    pub fn custom_properties(mut self, properties: serde_json::Value) -> Self {
        self.custom_properties = Some(properties);
        self
    }

    /// Set one custom property, merging it into the properties
    /// object (a non-object value is replaced by an object holding
    /// just this key).
    pub fn property(mut self, key: impl Into<String>, value: serde_json::Value) -> Self {
        let mut map = self
            .custom_properties
            .take()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        map.insert(key.into(), value);
        self.custom_properties = Some(serde_json::Value::Object(map));
        self
    }

    fn resolved_name(&self, fallback_file_name: &str) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let file_name = self.file_name.as_deref().unwrap_or(fallback_file_name);
        match file_name.rfind('.') {
            Some(at) if at > 0 => file_name[..at].to_string(),
            _ => file_name.to_string(),
        }
    }

    /// Attach file bytes you already hold.
    pub async fn add_bytes(self, bytes: &[u8]) -> laravel::Result<Media> {
        let file_name = self.file_name.clone().unwrap_or_else(|| "file".to_string());
        let name = self.resolved_name(&file_name);
        match self.custom_properties {
            Some(properties) => {
                self.library
                    .add_media_with_properties(
                        &self.model_type,
                        self.model_id,
                        &self.collection,
                        &name,
                        &file_name,
                        bytes,
                        self.mime_type.as_deref(),
                        properties,
                    )
                    .await
            }
            None => {
                self.library
                    .add_media(
                        &self.model_type,
                        self.model_id,
                        &self.collection,
                        &name,
                        &file_name,
                        bytes,
                        self.mime_type.as_deref(),
                    )
                    .await
            }
        }
    }

    /// Attach a string as a text file (upstream's
    /// `addMediaFromString`). The MIME type defaults to
    /// `text/plain` and the file name to `file.txt`.
    pub async fn add_string(mut self, content: &str) -> laravel::Result<Media> {
        if self.mime_type.is_none() {
            self.mime_type = Some("text/plain".to_string());
        }
        if self.file_name.is_none() {
            self.file_name = Some("file.txt".to_string());
        }
        self.add_bytes(content.as_bytes()).await
    }

    /// Attach a file fetched from an HTTP(S) URL, with the SSRF
    /// guard, size cap, and timeouts of
    /// [`MediaLibrary::add_media_from_url`].
    pub async fn add_from_url(self, url: &str) -> laravel::Result<Media> {
        let name = self.resolved_name("file");
        self.library
            .add_from_url_inner(
                &self.model_type,
                self.model_id,
                &self.collection,
                &name,
                url,
                self.file_name.as_deref(),
                self.custom_properties,
            )
            .await
    }

    /// Attach base64 data: raw base64, or a data URI whose MIME
    /// type wins over the builder's.
    pub async fn add_from_base64(self, data: &str) -> laravel::Result<Media> {
        let file_name = self.file_name.clone().unwrap_or_else(|| "file".to_string());
        let name = self.resolved_name(&file_name);
        self.library
            .add_from_base64_inner(
                &self.model_type,
                self.model_id,
                &self.collection,
                &name,
                &file_name,
                data,
                self.mime_type.as_deref(),
                self.custom_properties,
            )
            .await
    }

    /// Attach a file read from disk at `path`, a trusted path
    /// supplied by the application, not user input.
    pub async fn add_from_disk(self, path: &Path) -> laravel::Result<Media> {
        let fallback = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_string());
        let name = self.resolved_name(&fallback);
        self.library
            .add_from_disk_inner(
                &self.model_type,
                self.model_id,
                &self.collection,
                &name,
                path,
                self.mime_type.as_deref(),
                self.file_name.as_deref(),
                self.custom_properties,
            )
            .await
    }
}

//! The [`Taggable`] trait: model-facing sugar over [`Tags`], for
//! code that holds the model rather than a [`Subject`].

use std::future::Future;

use crate::error::TagsResult;
use crate::tag::{Subject, Tag};
use crate::tags::Tags;

/// A model that can carry tags. Implement one method naming its
/// subject, and the attach/detach/sync reads come with it:
///
/// ```ignore
/// impl Taggable for Post {
///     fn tag_subject(&self) -> TagsResult<Subject> {
///         Subject::new("post", self.id)
///     }
/// }
///
/// post.attach_tags(&["rust", "laravel"], None).await?;
/// post.sync_tags(&["rust"], Some("category")).await?;
/// let tags = post.tags(None).await?;
/// ```
///
/// The trait methods use a default [`Tags`] service. Code that
/// needs configured caps or a configured default type injects
/// `Tags` and passes `post.tag_subject()?` to it instead.
pub trait Taggable {
    /// This row as a tag subject: its stable morph type and id.
    ///
    /// # Errors
    ///
    /// Fails when the id is not positive (an unsaved row).
    fn tag_subject(&self) -> TagsResult<Subject>;

    /// Attach tags by name in one type. See [`Tags::attach`].
    fn attach_tags(
        &self,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> impl Future<Output = TagsResult<Vec<Tag>>> + Send {
        let subject = self.tag_subject();
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let tag_type = tag_type.map(str::to_owned);
        async move {
            let subject = subject?;
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            Tags::new()
                .attach(&subject, &names, tag_type.as_deref())
                .await
        }
    }

    /// Detach tags by name in one type. See [`Tags::detach`].
    fn detach_tags(
        &self,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> impl Future<Output = TagsResult<usize>> + Send {
        let subject = self.tag_subject();
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let tag_type = tag_type.map(str::to_owned);
        async move {
            let subject = subject?;
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            Tags::new()
                .detach(&subject, &names, tag_type.as_deref())
                .await
        }
    }

    /// Replace this row's tags of one type. See [`Tags::sync`].
    fn sync_tags(
        &self,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> impl Future<Output = TagsResult<Vec<Tag>>> + Send {
        let subject = self.tag_subject();
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let tag_type = tag_type.map(str::to_owned);
        async move {
            let subject = subject?;
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            Tags::new()
                .sync(&subject, &names, tag_type.as_deref())
                .await
        }
    }

    /// This row's tags of one type, in position order. See
    /// [`Tags::tags_for`].
    fn tags(&self, tag_type: Option<&str>) -> impl Future<Output = TagsResult<Vec<Tag>>> + Send {
        let subject = self.tag_subject();
        let tag_type = tag_type.map(str::to_owned);
        async move { Tags::new().tags_for(&subject?, tag_type.as_deref()).await }
    }

    /// Whether this row holds a tag. See [`Tags::has`].
    fn has_tag(
        &self,
        name: &str,
        tag_type: Option<&str>,
    ) -> impl Future<Output = TagsResult<bool>> + Send {
        let subject = self.tag_subject();
        let name = name.to_owned();
        let tag_type = tag_type.map(str::to_owned);
        async move { Tags::new().has(&subject?, &name, tag_type.as_deref()).await }
    }
}

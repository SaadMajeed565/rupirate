//! The CSP directives a policy can carry, one enum variant each.

/// A Content-Security-Policy directive.
///
/// Most directives take a list of [`Source`](crate::Source) values and
/// are added with [`CspPolicy::add`](crate::CspPolicy::add). A few
/// take no value (`upgrade-insecure-requests`), a few take sandbox or
/// trusted-types tokens, and the reporting directives have their own
/// methods on [`CspPolicy`](crate::CspPolicy), so a policy cannot be
/// built in a shape browsers would ignore.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Directive {
    /// `default-src`: fallback for the other fetch directives.
    DefaultSrc,
    /// `script-src`: JavaScript sources.
    ScriptSrc,
    /// `script-src-elem`: `<script>` element sources.
    ScriptSrcElem,
    /// `script-src-attr`: inline event handler sources.
    ScriptSrcAttr,
    /// `style-src`: stylesheet sources.
    StyleSrc,
    /// `style-src-elem`: `<style>` and stylesheet `<link>` sources.
    StyleSrcElem,
    /// `style-src-attr`: inline `style` attribute sources.
    StyleSrcAttr,
    /// `img-src`: image sources.
    ImgSrc,
    /// `font-src`: font sources.
    FontSrc,
    /// `connect-src`: `fetch`, XHR, WebSocket, and beacon targets.
    ConnectSrc,
    /// `media-src`: `<audio>` and `<video>` sources.
    MediaSrc,
    /// `object-src`: `<object>`, `<embed>`, and `<applet>` sources.
    ObjectSrc,
    /// `frame-src`: nested browsing context sources.
    FrameSrc,
    /// `child-src`: worker and nested browsing context sources.
    ChildSrc,
    /// `worker-src`: Worker, SharedWorker, and ServiceWorker sources.
    WorkerSrc,
    /// `manifest-src`: web app manifest sources.
    ManifestSrc,
    /// `prefetch-src`: prefetched resource sources. Deprecated in
    /// CSP3, kept for policies that still send it.
    PrefetchSrc,
    /// `fenced-frame-src`: fenced frame sources.
    FencedFrameSrc,
    /// `base-uri`: URLs a `<base>` element may use.
    BaseUri,
    /// `form-action`: form submission targets.
    FormAction,
    /// `frame-ancestors`: who may embed this page in a frame.
    FrameAncestors,
    /// `navigate-to`: navigation targets. Deprecated, kept for
    /// policies that still send it.
    NavigateTo,
    /// `sandbox`: sandbox flags for the page itself. Set it with
    /// [`CspPolicy::sandbox`](crate::CspPolicy::sandbox).
    Sandbox,
    /// `trusted-types`: Trusted Types policy names. Set it with
    /// [`CspPolicy::trusted_types`](crate::CspPolicy::trusted_types).
    TrustedTypes,
    /// `require-trusted-types-for`: sinks that require Trusted
    /// Types. Set it with
    /// [`CspPolicy::require_trusted_types_for_script`](crate::CspPolicy::require_trusted_types_for_script).
    RequireTrustedTypesFor,
    /// `upgrade-insecure-requests`: rewrite `http:` URLs to
    /// `https:`. Takes no value.
    UpgradeInsecureRequests,
    /// `block-all-mixed-content`: block mixed content outright.
    /// Deprecated in favour of `upgrade-insecure-requests`, takes no
    /// value.
    BlockAllMixedContent,
    /// `report-uri`: where violation reports are POSTed. Set it with
    /// [`CspPolicy::report_uri`](crate::CspPolicy::report_uri).
    ReportUri,
    /// `report-to`: the reporting endpoint group for violation
    /// reports. Set it with
    /// [`CspPolicy::report_to`](crate::CspPolicy::report_to).
    ReportTo,
}

impl Directive {
    /// The directive name as it appears in the header.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::DefaultSrc => "default-src",
            Self::ScriptSrc => "script-src",
            Self::ScriptSrcElem => "script-src-elem",
            Self::ScriptSrcAttr => "script-src-attr",
            Self::StyleSrc => "style-src",
            Self::StyleSrcElem => "style-src-elem",
            Self::StyleSrcAttr => "style-src-attr",
            Self::ImgSrc => "img-src",
            Self::FontSrc => "font-src",
            Self::ConnectSrc => "connect-src",
            Self::MediaSrc => "media-src",
            Self::ObjectSrc => "object-src",
            Self::FrameSrc => "frame-src",
            Self::ChildSrc => "child-src",
            Self::WorkerSrc => "worker-src",
            Self::ManifestSrc => "manifest-src",
            Self::PrefetchSrc => "prefetch-src",
            Self::FencedFrameSrc => "fenced-frame-src",
            Self::BaseUri => "base-uri",
            Self::FormAction => "form-action",
            Self::FrameAncestors => "frame-ancestors",
            Self::NavigateTo => "navigate-to",
            Self::Sandbox => "sandbox",
            Self::TrustedTypes => "trusted-types",
            Self::RequireTrustedTypesFor => "require-trusted-types-for",
            Self::UpgradeInsecureRequests => "upgrade-insecure-requests",
            Self::BlockAllMixedContent => "block-all-mixed-content",
            Self::ReportUri => "report-uri",
            Self::ReportTo => "report-to",
        }
    }

    /// Whether this directive takes no value at all.
    #[must_use]
    pub const fn is_valueless(&self) -> bool {
        matches!(
            self,
            Self::UpgradeInsecureRequests | Self::BlockAllMixedContent
        )
    }

    /// Whether a `'nonce-...'` source means anything in this
    /// directive. Browsers honour nonces only for scripts and
    /// styles, so adding one anywhere else is refused instead of
    /// silently doing nothing.
    #[must_use]
    pub const fn accepts_nonce(&self) -> bool {
        matches!(
            self,
            Self::ScriptSrc | Self::ScriptSrcElem | Self::StyleSrc | Self::StyleSrcElem
        )
    }

    /// Whether this directive takes a plain source list through
    /// [`CspPolicy::add`](crate::CspPolicy::add), as opposed to its
    /// own dedicated method.
    #[must_use]
    pub const fn takes_sources(&self) -> bool {
        !matches!(
            self,
            Self::Sandbox
                | Self::TrustedTypes
                | Self::RequireTrustedTypesFor
                | Self::ReportUri
                | Self::ReportTo
        )
    }
}

impl std::fmt::Display for Directive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A `sandbox` directive token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SandboxToken {
    /// `allow-downloads`
    AllowDownloads,
    /// `allow-forms`
    AllowForms,
    /// `allow-modals`
    AllowModals,
    /// `allow-orientation-lock`
    AllowOrientationLock,
    /// `allow-pointer-lock`
    AllowPointerLock,
    /// `allow-popups`
    AllowPopups,
    /// `allow-popups-to-escape-sandbox`
    AllowPopupsToEscapeSandbox,
    /// `allow-presentation`
    AllowPresentation,
    /// `allow-same-origin`
    AllowSameOrigin,
    /// `allow-scripts`
    AllowScripts,
    /// `allow-storage-access-by-user-activation`
    AllowStorageAccessByUserActivation,
    /// `allow-top-navigation`
    AllowTopNavigation,
    /// `allow-top-navigation-by-user-activation`
    AllowTopNavigationByUserActivation,
    /// `allow-top-navigation-to-custom-protocols`
    AllowTopNavigationToCustomProtocols,
}

impl SandboxToken {
    /// The token as it appears in the header.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::AllowDownloads => "allow-downloads",
            Self::AllowForms => "allow-forms",
            Self::AllowModals => "allow-modals",
            Self::AllowOrientationLock => "allow-orientation-lock",
            Self::AllowPointerLock => "allow-pointer-lock",
            Self::AllowPopups => "allow-popups",
            Self::AllowPopupsToEscapeSandbox => "allow-popups-to-escape-sandbox",
            Self::AllowPresentation => "allow-presentation",
            Self::AllowSameOrigin => "allow-same-origin",
            Self::AllowScripts => "allow-scripts",
            Self::AllowStorageAccessByUserActivation => "allow-storage-access-by-user-activation",
            Self::AllowTopNavigation => "allow-top-navigation",
            Self::AllowTopNavigationByUserActivation => "allow-top-navigation-by-user-activation",
            Self::AllowTopNavigationToCustomProtocols => "allow-top-navigation-to-custom-protocols",
        }
    }
}

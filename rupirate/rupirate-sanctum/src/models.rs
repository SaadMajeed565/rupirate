use laravel::model::model;
use laravel::time::Timestamp;

/// A personal access token, stored in the `personal_access_tokens` table.
///
/// Only the **hash** of the token's secret is stored (`token`). The
/// plaintext token (`{id}|{secret}`) is shown once, when it is created,
/// and cannot be recovered afterwards — exactly like Laravel Sanctum.
///
/// `tokenable_id` holds the owning user's id serialized the way the
/// framework's session stores ids: a plain string for string ids, JSON
/// for anything else. `abilities` holds a JSON array of ability names;
/// `["*"]` means every ability.
#[model]
pub struct PersonalAccessToken {
    #[key]
    pub id: i64,
    /// The owning user type, e.g. `app::models::User`.
    pub tokenable_type: String,
    /// The owning user's id, serialized (see above).
    pub tokenable_id: String,
    /// A human name for the token, e.g. `ci-deploy`.
    pub name: String,
    /// The SHA-256 hex of the token's secret part. Never the plaintext.
    /// Skipped by serde, so the hash never leaves the server in a JSON
    /// response by mistake (the `#[model]` macro derives `Serialize`).
    /// Note the macro also derives `Debug`, which cannot be overridden
    /// in this crate — never `{:?}` a token into a log line.
    #[serde(skip)]
    pub token: String,
    /// Abilities as a JSON array, e.g. `["read","write"]` or `["*"]`.
    pub abilities: String,
    /// When the token was last used to authenticate a request.
    pub last_used_at: Option<Timestamp>,
    /// When the token stops working, or `None` for no expiry.
    pub expires_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PersonalAccessToken {
    /// The token's abilities, parsed from JSON. Unparsable data means no
    /// abilities (fail-closed), and the corruption is logged so it is
    /// visible instead of silently masking a broken row.
    pub fn abilities_list(&self) -> Vec<String> {
        // A real row holds at most 100 short abilities (what
        // `create_token` accepts). Anything far larger is a
        // corrupt or hostile row; parsing it on every ability
        // check would be unbounded work, so it grants nothing.
        if self.abilities.len() > 64 * 1024 {
            log::warn!(
                "sanctum: token {} has an oversized abilities value; treating as no abilities",
                self.id
            );
            return Vec::new();
        }
        match serde_json::from_str::<Vec<String>>(&self.abilities) {
            Ok(abilities) if abilities.len() <= 1000 => abilities,
            _ => {
                log::warn!(
                    "sanctum: token {} has unparsable abilities JSON; treating as no abilities",
                    self.id
                );
                Vec::new()
            }
        }
    }

    /// Whether the token grants `ability` (`*` grants everything).
    pub fn can(&self, ability: &str) -> bool {
        self.abilities_list()
            .iter()
            .any(|granted| granted == "*" || granted == ability)
    }

    /// Whether the token does NOT grant `ability` — the inverse of
    /// [`can`](Self::can), upstream Laravel's `tokenCant`.
    pub fn cant(&self, ability: &str) -> bool {
        !self.can(ability)
    }

    /// Whether the token grants every ability in `abilities`. An empty
    /// list grants nothing: a gate with no requirements is a gate that
    /// is always closed, never always open.
    pub fn can_all(&self, abilities: &[String]) -> bool {
        !abilities.is_empty() && abilities.iter().all(|ability| self.can(ability))
    }

    /// Whether the token grants at least one ability in `abilities`.
    pub fn can_any(&self, abilities: &[String]) -> bool {
        abilities.iter().any(|ability| self.can(ability))
    }

    /// Whether the token has expired. Tokens without an expiry never do.
    pub fn is_expired(&self) -> bool {
        match self.expires_at {
            Some(expires_at) => expires_at <= Timestamp::now(),
            None => false,
        }
    }

    /// Whether this is a transient token: an in-memory token the
    /// guard builds for a session-authenticated (SPA) request or for
    /// `Sanctum::acting_as` in tests. A transient token has id `0`
    /// (database ids start at 1), no stored hash, and no expiry, and
    /// it is never written to the database. Use it to tell a
    /// session-authenticated request apart from a bearer-token one.
    pub fn is_transient(&self) -> bool {
        self.id == 0
    }

    /// Build a transient token for a user: an in-memory
    /// `PersonalAccessToken` that is never stored. `abilities` is
    /// usually `["*"]` (a session-authenticated request may do
    /// anything the user may do), or the abilities a test passed to
    /// `Sanctum::acting_as`. The token's `token` field is empty —
    /// there is no secret to hash, because there is no bearer token
    /// to check. The `__connection` field is the framework's
    /// internal connection marker (default = the default
    /// connection); a transient token is never written, so it
    /// stays unset.
    pub fn transient(tokenable_type: &str, tokenable_id: &str, abilities: &[String]) -> Self {
        Self {
            id: 0,
            tokenable_type: tokenable_type.to_owned(),
            tokenable_id: tokenable_id.to_owned(),
            name: "transient".to_owned(),
            token: String::new(),
            abilities: serde_json::to_string(abilities).unwrap_or_else(|_| "[]".to_owned()),
            last_used_at: None,
            expires_at: None,
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
            __connection: Default::default(),
        }
    }
}

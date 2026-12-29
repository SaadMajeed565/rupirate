//! Registering new accounts.

use std::future::Future;

use laravel::auth::Authenticatable;
use laravel::hash::PasswordHash;

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::Registered;
use crate::password_policy::{normalize_email, normalize_name, PasswordPolicy};
use crate::two_factor::user_id_value;

/// What a registration form submits.
#[derive(Clone)]
pub struct RegistrationInput {
    /// The display name.
    pub name: String,
    /// The email address, which is also the login.
    pub email: String,
    /// The chosen password, in plain text as submitted. It is
    /// validated, hashed, and never stored or logged.
    pub password: String,
    /// The password typed again.
    pub password_confirmation: String,
}

impl std::fmt::Debug for RegistrationInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistrationInput")
            .field("name", &self.name)
            .field("email", &self.email)
            .field("password", &"[redacted]")
            .finish_non_exhaustive()
    }
}

/// A validated registration, ready for the application to store.
/// The password arrives already hashed with the framework's bcrypt,
/// so no application code ever handles the plain text.
#[derive(Clone)]
pub struct PreparedRegistration {
    /// The normalized display name.
    pub name: String,
    /// The normalized email address.
    pub email: String,
    /// The bcrypt hash to store in the password column.
    pub password_hash: PasswordHash,
}

/// Why storing a prepared registration failed, as the application
/// reports it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateUserError {
    /// An account with this email already exists. Reported to the
    /// visitor as the same generic refusal as any other failure, so
    /// the response does not confirm the email is taken. An
    /// application that prefers upstream Fortify's explicit
    /// "email has already been taken" validation can check
    /// uniqueness itself before calling register.
    Duplicate,
    /// Storage failed for another reason. Also generic to the
    /// visitor; log the real cause in the application before
    /// returning this.
    Failed,
}

/// Registering new accounts.
///
/// Fortify owns no user table: it validates and hashes, the
/// application stores. That keeps registration working with a model
/// user, a repository user, or a user in another service, and it
/// composes with the framework personal access tokens and
/// `rupirate-passport`, which authenticate the same account
/// afterwards by token.
#[derive(Clone)]
pub struct RegisteredUsers {
    config: FortifyConfig,
}

impl RegisteredUsers {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// Validate and hash a registration without storing it.
    ///
    /// # Errors
    ///
    /// [`FortifyError::RegistrationDisabled`] when registration is
    /// off, [`FortifyError::InvalidInput`] naming the broken rule,
    /// or a framework error when hashing fails.
    pub async fn prepare(
        &self,
        input: &RegistrationInput,
    ) -> laravel::Result<PreparedRegistration> {
        if !self.config.registration_enabled {
            return Err(FortifyError::RegistrationDisabled.into_laravel());
        }
        let name = normalize_name(&input.name).map_err(FortifyError::into_laravel)?;
        let email = normalize_email(&input.email).map_err(FortifyError::into_laravel)?;
        PasswordPolicy::from_config(&self.config)
            .validate_confirmed(
                &input.password,
                &input.password_confirmation,
                Some(&email),
                Some(&name),
            )
            .map_err(FortifyError::into_laravel)?;
        let password_hash = laravel::hash::make(&input.password).await?;
        Ok(PreparedRegistration {
            name,
            email,
            password_hash,
        })
    }

    /// Register an account: validate, hash, store through `create`,
    /// and dispatch [`Registered`]. The caller logs the user in with
    /// the framework guard (`login(&user).with_two_factor()`, so a
    /// pre-enrolled account is still challenged) and sends
    /// verification with
    /// [`EmailVerification`](laravel::auth::EmailVerification) when
    /// the application requires it.
    ///
    /// ```ignore
    /// let user = fortify.registration().register(&form, |prepared| async move {
    ///     User::create(prepared).await.map_err(|_| CreateUserError::Duplicate)
    /// }).await?;
    /// auth.login(&user).with_two_factor().await?;
    /// ```
    ///
    /// # Errors
    ///
    /// As [`prepare`](Self::prepare), plus
    /// [`FortifyError::RegistrationFailed`] when `create` refuses,
    /// whatever the reason.
    pub async fn register<U, F, Fut>(
        &self,
        input: &RegistrationInput,
        create: F,
    ) -> laravel::Result<U>
    where
        U: Authenticatable,
        F: FnOnce(PreparedRegistration) -> Fut,
        Fut: Future<Output = Result<U, CreateUserError>>,
    {
        let prepared = self.prepare(input).await?;
        let email = prepared.email.clone();
        let user = create(prepared)
            .await
            .map_err(|_| FortifyError::RegistrationFailed.into_laravel())?;
        let _ = laravel::event::dispatch(Registered {
            user_id: user_id_value(&user),
            email,
        })
        .await;
        Ok(user)
    }
}

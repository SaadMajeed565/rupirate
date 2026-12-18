use laravel::console::Console;
use laravel::mail::{self, Address, Message};

/// Send a test mail through Mailcoach to the given address.
///
/// Registered by `MailcoachServiceProvider` with the `mailer` feature;
/// the command name is unchanged from the former mailer crate.
///
/// ```ignore
/// laravel mailcoach-mailer:send-test --to=john@example.com
/// laravel mailcoach-mailer:send-test --mailer=mailcoach --from=hello@example.com --to=john@example.com
/// ```
///
/// The named mailer defaults to the application's default mailer
/// (`MAIL_MAILER`) and must be a `mailcoach` mailer; the sender defaults
/// to the application's mail sender (`MAIL_FROM_ADDRESS` /
/// `MAIL_FROM_NAME`). Without `--to` the command asks for a recipient,
/// offering the sender address as the default answer.
#[laravel::console::command("mailcoach-mailer:send-test")]
pub async fn send_test(
    console: &mut Console,
    /// The named mailer to send with. Defaults to the application's
    /// default mailer, and must be a `mailcoach` mailer.
    #[arg(long)]
    mailer: Option<String>,
    /// The sender address. Defaults to the application's mail sender.
    #[arg(long)]
    from: Option<String>,
    /// The recipient address. When omitted, the command asks for one.
    #[arg(long)]
    to: Option<String>,
) -> laravel::Result<()> {
    let config = laravel::config();
    let mailer_name = mailer.unwrap_or_else(|| config.mail.default.clone());
    let mailer_config = config.mail.mailers.get(&mailer_name).ok_or_else(|| {
        laravel::Error::msg(format!(
            "there is no mailer named `{mailer_name}`; register a `mailcoach` mailer or pass --mailer=<name>"
        ))
    })?;
    if !mailer_config.driver().eq_ignore_ascii_case("mailcoach") {
        return Err(laravel::Error::msg(format!(
            "mailer `{mailer_name}` uses the `{}` driver, not `mailcoach`; pass --mailer=<name> for a mailcoach mailer",
            mailer_config.driver()
        )));
    }
    let from = match from {
        Some(address) => Address::new(address),
        None => config.mail.from.clone(),
    };
    let to = match to {
        Some(address) => address,
        None => console.ask("To?").default(from.email().to_string()).await?,
    };
    let message = Message::new()
        .from(from.clone())
        .subject("Mailcoach test mail")
        .html("<p>This is a test mail sent through Mailcoach.</p>")
        .text("This is a test mail sent through Mailcoach.");
    mail::mailer(&mailer_name)
        .to(to.as_str())
        .send(message)
        .await?;
    console.line(format!("Test mail sent to {to} through Mailcoach."));
    Ok(())
}

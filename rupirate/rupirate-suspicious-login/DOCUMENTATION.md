# rupirate-suspicious-login

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Risk Scoring and Policies](#risk-scoring-and-policies)
  - [The Default Policy](#the-default-policy)
  - [Presets](#presets)
  - [Custom Checks and Policies](#custom-checks-and-policies)
- [Attempt History](#attempt-history)
  - [The Database Store](#the-database-store)
  - [The In-Memory Store](#the-in-memory-store)
  - [A Custom Store](#a-custom-store)
  - [Reading and Forgetting History](#reading-and-forgetting-history)
- [Failed Logins](#failed-logins)
- [Geolocation](#geolocation)
  - [The Locator Trait](#the-locator-trait)
  - [Cloudflare Headers](#cloudflare-headers)
  - [Which IPs Reach a Backend](#which-ips-reach-a-backend)
- [IP Reputation](#ip-reputation)
- [Extra Checks](#extra-checks)
  - [Multiple Countries](#multiple-countries)
  - [Unusual Time](#unusual-time)
  - [Country Lists](#country-lists)
  - [IP Reputation Check](#ip-reputation-check)
- [The Device Cookie](#the-device-cookie)
- [Actions and Notifications](#actions-and-notifications)
  - [Notify](#notify)
  - [Block](#block)
  - [Custom Actions](#custom-actions)
- [Events](#events)
- [Login Helpers](#login-helpers)
- [Commands](#commands)
- [The Lightweight Sync Service](#the-lightweight-sync-service)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [SuspiciousLoginMonitor](#suspiciousloginmonitor)
  - [Policy, Checks, and Actions](#policy-checks-and-actions)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You record every login attempt. Successful logins get a risk score
from 0 to 100. Medium risk starts at 40, high risk at 70. The monitor
notifies the user on medium and high risk, and blocks when your
policy says so.

The running example in this guide is Anna. She lives in Antwerp and
logs in from her MacBook. One day someone logs in as Anna from a new
device in New York. That login scores 25 for the new device, 10 for
the new IP, and 30 for the new country: 65, medium risk. She gets a
warning mail.

The crate has two services. `SuspiciousLoginMonitor` is the full
path: database history, risk scoring, events, and actions. The
lightweight `SuspiciousLogin` service only compares the device and
the network against what it remembers, with no scoring. Use the
monitor unless you have a reason not to.

Examples use the facade paths (`rupirate::suspicious_login::`). If you installed the crate directly, swap the prefix for `rupirate_suspicious_login::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["suspicious_login"] }
```

```bash
# Or with cargo:
cargo add rupirate --features suspicious_login
```

Examples use the facade paths (`rupirate::suspicious_login::`). If you installed the crate directly, use `rupirate_suspicious_login::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-suspicious-login = "0.4.0"
```

Register the provider in your application setup:

```rust
use laravel::Application;
use rupirate::suspicious_login::SuspiciousLoginServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(SuspiciousLoginServiceProvider);
});
```

The provider registers both services as singletons and registers the
migration for the `suspicious_login_attempts` table. Run it:

```bash
laravel migrate
```

The migration creates the table and its indexes. The monitor needs
the table; without it, recording a login fails.

## Getting Started

You call the monitor from your login handler after the credentials
check out. `src/monitor.rs` holds the monitor.

```rust
use rupirate::suspicious_login::{
    LoginContext, LoginOptions, SuspiciousLoginMonitor,
};

let assessment = monitor
    .record_success(
        "user-42",
        &LoginContext::from_request(&request),
        LoginOptions::new().email("user@example.com"),
    )
    .await?;
```

The call records the attempt, scores it, fires the events, and runs
the actions for its risk level. It returns an `Assessment` with the
score, the level, the reasons, and whether a block action ran.

Check `assessment.blocked` and end the session yourself when it is
set. The monitor does not own your session, so it cannot log the
user out for you. The `attempt` and `login` helpers do that part;
see [Login Helpers](#login-helpers).

Anna's first login is the baseline, not suspicious. Her second login
from the same device and IP scores 0. Familiarity only comes from
successful, unblocked logins. Failed and blocked logins never make
a device or a location known.

## Risk Scoring and Policies

### The Default Policy

The default policy runs seven checks. `src/policy.rs` holds the
policy, `src/checks.rs` holds the checks.

| Check | Score | What flags it |
|---|---|---|
| New device | 25 | A device Anna has never used |
| New IP | 10 | An exact IP Anna has never used |
| New country | 30 | A country Anna has never logged in from |
| Impossible travel | 60 | Moving faster than 900 km/h over more than 300 km |
| Failed attempts | 30 | 5 or more failures for the account in 15 minutes |
| Credential stuffing | 40 | 5 or more distinct rejected identifiers from one IP in 60 minutes |
| Suspicious user agent | 20 | A missing user agent, or a known automation client |

Each flagging check adds its score. The total caps at 100. Medium
starts at 40, high at 70. Medium and high both queue the warning
mail by default. The default never blocks.

Familiarity checks stay quiet until Anna has successful history.
Her first login scores 0 even though everything about it is new.

### Presets

You pick a preset with the `SUSPICIOUS_LOGIN_PRESET` env var, or
with `Policy::try_from_preset`. The names are `default`,
`monitor_only`, and `none`. An unknown name is an error, and the
provider validates the config at boot, so a typo such as
`monitor-only` fails fast instead of silently enabling
notifications. `Policy::from_preset` keeps the old fall-back
behaviour for callers that want it. Policies also build with
`with_check`, `on_medium`, `on_high`, and `thresholds`.

`monitor_only` keeps the checks and the events but runs no actions.
Use it to roll the package out on an existing application and watch
the scores before you act on them.

`none` records logins and fires the recorded event, but skips
location lookups, scoring, and actions. The assessment comes back
unassessed, with no score and no level.

You validate a policy with `policy.validate()`. It fails when the
medium threshold is not below the high threshold. The provider
validates the configured policy at boot, so a bad threshold fails
fast instead of scoring nonsense.

### Custom Checks and Policies

You build a custom check from a closure, or you implement the
`Check` trait for one that needs I/O. A check reads the attempt,
the history, the store, and the reputation, and returns a reason
when it flags.

```rust
use rupirate::suspicious_login::checks::CheckExt;
use rupirate::suspicious_login::{Check, Reason};

let check = <dyn Check>::from_fn("vpn_exit", 15, |ctx| {
    if ctx.attempt.ip.starts_with("10.") {
        Some(Reason::new("vpn_exit", 15, "login from a VPN range"))
    } else {
        None
    }
});
```

The closure returns `None` when the login passes. You add the check
to a policy and hand the policy to the monitor with
`with_policy`.

You set a custom check's score with its `score` builder, and its
windows and thresholds with the matching builders. A check that
needs an IP reputation lookup returns `true` from
`needs_reputation()`.

You score a login without persisting it, firing events, resolving
a location, or running actions with `monitor.assess(&attempt)`.
Reputation checks still use the configured backend. The returned
assessment has no attempt id.

## Attempt History

### The Database Store

The database store is the default. `src/store.rs` holds it. It
writes one row per attempt to `suspicious_login_attempts`, with the
user id, identifier, email, IP, user agent, device, network,
country, city, coordinates, success, blocked, device cookie, risk
score, reasons as JSON, properties as JSON, and the observed time
as Unix seconds.

History queries return the most recent 200 rows, oldest first
within that window. Checks only need the recent past, so the cap
keeps the queries cheap.

### The In-Memory Store

You build a monitor with an in-memory store for tests, or for an
application without a database, with
`SuspiciousLoginMonitor::with_in_memory_store(&config)`. History is
lost on restart, so the first login after a restart is the baseline
again. The store behaves like the database store otherwise,
including the windowed counts.

### A Custom Store

You persist attempts somewhere else by implementing `AttemptStore`
and handing it to the monitor with `with_store`. The trait's
methods are the exact queries the checks need, so a custom store
cannot silently change what a check sees. `failed_count` matches
failures by identifier or by user id: a failure recorded under the
account id counts, and so does one recorded under the identifier
with no account attached.

### Reading and Forgetting History

You read an account's most recent attempts, oldest first within
the window, with `monitor.attempts_for(user_id, limit)`. You
forget everything known about a user with
`monitor.forget_user(user_id)`. It returns the rows deleted. The
next login is the baseline again. Pair it with
`monitor.forget_identifier(email)` for a full erasure: failures
typed against an email may carry no user id, so forgetting the
user alone leaves them behind.

You delete attempts older than the configured retention with
`monitor.prune()`. It deletes rows older than `prune_after_days`
(365 by default) and returns the rows deleted.

## Failed Logins

You record a failed login with `record_failed`. `src/monitor.rs`
holds it.

```rust
monitor
    .record_failed("anna@example.com", &context, LoginOptions::new())
    .await?;
```

The call persists the failure and fires `LoginAttemptRecorded`.
It never scores, looks a location up, or runs actions. Failures
have no risk score and no reasons.

The identifier is the login name as typed, usually the email.
Email-like identifiers are trimmed and lowercased before storage,
so failures typed as `ANNA@example.com` still match the success
recorded as `anna@example.com`. Pass
the known account in `options.user_id` when your authentication
provider exposes it. The failed-attempts check counts failures
matching the account or the identifier, so a failure recorded
under the email counts toward the account's later success.

The `attempt` helper records failures for you; see
[Login Helpers](#login-helpers).

## Geolocation

### The Locator Trait

The monitor resolves a location through a `Locator`. `src/location.rs`
holds the trait. The default is `NullLocator`: every lookup returns
unknown, so country and travel checks never fire. You wire a real
backend by implementing `Locator` (for example against ipinfo or a
local MaxMind database) and handing it to the monitor with
`with_locator`.

`StaticLocator` answers from a fixed table: exact IP matches first,
then network matches. Use it for tests and for applications with a
small static mapping of their own networks.

```rust
use rupirate::suspicious_login::{Location, StaticLocator};

let antwerp = Location {
    country_code: Some("BE".into()),
    city: Some("Antwerp".into()),
    latitude: Some(51.2194),
    longitude: Some(4.4025),
};
let new_york = Location {
    country_code: Some("US".into()),
    city: Some("New York".into()),
    latitude: Some(40.7128),
    longitude: Some(-74.0060),
};
let locator = StaticLocator::new()
    .with_ip("8.8.8.8".parse().unwrap(), antwerp)
    .with_network("1.1.1.0/24", new_york);
let monitor = monitor.with_locator(std::sync::Arc::new(locator));
```

A locator that only knows the country leaves the rest empty. Unknown
stays unknown instead of guessing. A lookup failure is an error, so
a broken backend fails loudly: `record_success` returns the error
and records nothing, instead of silently scoring every login as safe.

You attach a pre-resolved location to a login context with
`with_location`. The monitor uses it instead of its locator.

### Cloudflare Headers

Logins from behind Cloudflare get their location from the headers
the proxy already sets. `Location::from_cloudflare_headers` reads
`CF-IPCountry`, `CF-IPCity`, `CF-IPLatitude`, and
`CF-IPLongitude`. It returns `None` when the request carries no
usable Cloudflare location: `XX` means unknown, and a missing
country with no city and no coordinates is not a location.

```rust
let location = Location::from_cloudflare_headers(&request);
let context = LoginContext::from_request(&request)
    .with_location(location.unwrap_or_default());
```

Only call it when the request really came through Cloudflare. Anyone
can send these headers directly, so behind any other proxy they are
untrusted input. `LoginContext::from_request` never reads them on
its own.

**Warning:** Never trust Cloudflare location headers from a request that did
not come through Cloudflare. An attacker can send them directly
and place a login anywhere on the map.

### Which IPs Reach a Backend

The monitor only calls the locator for public IPs. Private,
loopback, link-local, CGNAT, benchmarking, documentation, and
reserved addresses never reach a backend. That keeps internal
addresses and test addresses out of your geolocation bills and
logs.

Documentation ranges (TEST-NET, `203.0.113.0/24`,
`198.51.100.0/24`, `192.0.2.0/24`) count as not public. Use a
genuinely public IP such as `8.8.8.8` when you test location paths.

An IPv6-mapped IPv4 address (`::ffff:8.8.8.8`) is the same host as
its IPv4 address. The context canonicalizes it, so the stored IP,
the new-IP check, and the network all agree.

## IP Reputation

The monitor looks an IP's reputation up through a
`ReputationLookup`. `src/reputation.rs` holds the trait. The
default is `NullReputationLookup`: every lookup returns unknown,
which is not a signal. You wire a real backend (Tor exit list,
AbuseIPDB, or your own list) by implementing the trait and handing
it to the monitor with `with_reputation`.

`StaticReputationLookup` answers from a fixed table, for tests and
for applications with a small static blocklist of their own.

The monitor only calls the reputation backend when a configured
check needs it (its `needs_reputation()` returns true) and the IP
is public. With the default policy, no check needs reputation, so
the backend is never called.

## Extra Checks

The default policy does not include these checks. You add them to
a policy yourself. Their scores are the crate's defaults; change
them with the `score` builder.

### Multiple Countries

`MultipleCountriesCheck` flags logins from two different countries
within 60 minutes, even when both countries are already known.
It scores 40 by default.

```rust
let check = MultipleCountriesCheck::new().window_minutes(120);
```

The window counts from the login being scored, and it reads only
successful, unblocked history.

### Unusual Time

`UnusualTimeCheck` flags a login at an hour far from the user's
usual hours. It scores 20 by default. The usual hours come from
prior successful, unblocked logins (at least 10 of them by
default), capped at the most recent 100. Hours
compare in a configured UTC offset, so the distance wraps correctly
across midnight.

```rust
let check = UnusualTimeCheck::from_config(&config);
```

`from_config` reads the
`SUSPICIOUS_LOGIN_UNUSUAL_TIME_UTC_OFFSET_HOURS` value. There is
no IANA timezone database in this crate, so a fixed offset is the
honest option; set it to your application's local offset. The
default offset is 0, UTC.

### Country Lists

`CountryCheck` only allows the countries you list, or blocks the
countries you list, or both. It scores 60 by default. Blocking
takes precedence over allowing. Unknown location never triggers:
without a country there is nothing to allow or block.

```rust
let check = CountryCheck::new().only_allow(["BE", "NL", "DE"]);
let check = CountryCheck::new().block(["RU", "CN"]);
```

Country codes are case-insensitive. An empty allow list means no
allow restriction; an empty block list means nothing is blocked.

### IP Reputation Check

`IpReputationCheck` flags Tor exits and abuse confidence at or
above the configured threshold. It scores 40 by default. It flags
Tor exits by default, and it has no abuse threshold until you set
one. The threshold is inclusive: a confidence equal to the
threshold flags.

```rust
let check = IpReputationCheck::new().abuse_threshold(80);
```

The check needs a `ReputationLookup` wired into the monitor. With
the null lookup it never fires.

## The Device Cookie

The device cookie marks a browser as a known device for a user,
even when the user agent changes. `src/device_cookie.rs` holds it.
The cookie is named `suspicious_login_device`. It lasts 365 days,
is HttpOnly, SameSite=Lax, and Secure on HTTPS requests.

The value is a plain JSON payload: the user id, the device, a
random token, and the issued-at time. It carries no secret. The
web group's `EncryptCookies` middleware encrypts every cookie on
the way out and decrypts it on the way back, so only the
application can mint or read one. Expiry is enforced from the
payload as well as by the browser, so a replayed year-old cookie
counts as no cookie.

When cookie encryption is not available, use the signed form:
`DeviceCookie::issue_signed(key, user_id, device)` HMAC-signs the
payload with an application key, and
`monitor.with_device_cookie_key(key)` makes the monitor accept
only signed cookies. Unsigned or wrongly signed cookies then
count as no cookie.

You set the cookie on the login response (or any response after a
successful login) with `DeviceCookie::cookie_for`:

```rust
let cookie = DeviceCookie::cookie_for(&request, "user-42", &device);
let response = response.with_cookie(cookie);
```

The new-device check excuses a login that carries a recognized
cookie for the user, even when the user agent changed. A cookie for
another user, or a malformed one, counts as no cookie. A stolen
cookie bypasses new-device detection; the mitigation is the
framework's encryption plus HttpOnly and SameSite on the cookie.

**Warning:** Never exempt this cookie from encryption, and never trust it on a
route outside the web group. Outside the group it travels in the
clear and anyone can forge it.

## Actions and Notifications

A policy lists actions per risk level. Low risk runs nothing.
`src/actions.rs` holds the actions. Only the actions for the
matching level run, so list `Notify` in both levels when a
high-risk login should also notify.

### Notify

`Notify` queues the warning mail to the user's address. It skips
the login when no address is known, when the address is malformed
or carries header-injection characters, or when notifications are
disabled in config. A second suspicious login for the same user
inside `notify_cooldown_minutes` (60 by default, `0` disables it)
does not mail again, so an attacker with the password cannot flood
the inbox; the login is still recorded and `Block` still runs.
Attacker-influenced fields in the mail body
and the console commands are stripped of control characters, so a
crafted device string cannot forge extra lines. The mail is queued, so a queue worker (or the
sync connection) delivers it. See [Events](#events) for the mail
contents.

### Block

`Block` marks the attempt blocked, fires `SuspiciousLoginBlocked`,
and stops later actions. Put `Block` last, and put `Notify` before
it when the user should get the warning before the login is cut
off. A blocked attempt never establishes familiarity, so the
attacker gains nothing by retrying from the same device and IP.
Blocking fails closed: a failing event listener or a failing
`Notify` action does not stop `Block`, and the `attempt` / `login`
helpers log the session out when assessment itself errors.

### Custom Actions

You implement `LoginAction` for anything the built-ins do not
cover: ask for a second factor, alert a security team, and so on.
Or you wrap a closure with `Action::from_fn` (for an async closure)
or `Action::from_sync_fn` (for a sync closure). The attempt and
assessment are passed by value, so the returned future can outlive
the call. Errors propagate to the caller; earlier actions are not
rolled back.

## Events

The monitor dispatches three events, in this order.
`src/events.rs` holds them.

1. `LoginAttemptRecorded`, after persistence, for successes and
   failures. It carries a snapshot of the recorded attempt.
2. `SuspiciousLoginDetected`, for medium and high successes, before
   actions run. It carries the user id, IP, device, a reason string,
   the score, the reasons, and the attempt id.
3. `SuspiciousLoginBlocked`, after the blocked status is saved,
   before the helper logs the session out. It carries the same
   fields, with the score as a plain number.

Payloads own snapshots: a recorded or detected snapshot is taken
before any later blocking changes the row.

The lightweight sync service dispatches only
`SuspiciousLoginDetected`, with the score left empty because it
does not score logins. Its reasons carry one reason named after the
verdict, with score 0.

The warning mail is `SuspiciousLoginMail`. `src/mail.rs` holds it.
The subject is `Suspicious login to your account`. The plain-text
body lists the time in UTC, the IP, the place, the device, the risk
score out of 100, and the reasons, then advises the user to change
their password when the login was not theirs.

## Login Helpers

The helpers check credentials through the guard and record the
login for you. `src/monitor.rs` holds them. Your user type
implements `LoginUser`: the account id as a string, and the warning
address (or `None` to skip warnings).

```rust
let outcome = monitor
    .attempt(&auth, &request, "anna@example.com", &password, false)
    .await?;
```

On a failed check the failure is recorded and the framework's own
validation error is returned. The helper re-runs the check through
the guard to produce that error, which costs one extra provider
lookup on failed logins. On a blocked login the session is logged
out and a 403 is returned.

`login` records a login for an already-verified identity (social,
passwordless, and so on). Never pass an unverified form identity
to it. The user is logged in through the guard, then assessed like
any other login. A blocked login is logged out with a 403.

**Note:** A blocked login returns 403. The message says the login
looked suspicious and asks the user to contact support.

Callers of `record_success` do this step themselves: they check
`assessment.blocked` and end the session.

## Commands

The provider discovers three commands. `src/commands.rs` holds
them.

```bash
laravel suspicious-login:list user-42
```

The list shows the user's attempts, newest first, with the device,
network, IP, risk score, status, and time. The status is `blocked`,
`failed`, or empty for a plain success. The score is `-` for
attempts that were never assessed.

```bash
laravel suspicious-login:forget user-42
```

Forget deletes everything known about the user. The next login is
the baseline again.

```bash
laravel suspicious-login:prune
```

Prune deletes attempts older than the configured retention and
reports how many rows it deleted.

## The Lightweight Sync Service

The lightweight service is the original API, kept for callers that
do not need scoring. `src/suspicious_login.rs` holds it. It
compares the device (browser plus OS, from the user agent) and the
network (the /24 for IPv4, the /64 prefix for IPv6) against what it
remembers, and returns a `Verdict`: `Known`, `NewDevice`,
`NewLocation`, or `NewDeviceAndLocation`.

```rust
let verdict = login.check_and_record("user-42", &LoginContext::from_request(&request));
```

The first login is the baseline, not suspicious. `check_and_record`
records the login and dispatches `SuspiciousLoginDetected` when it
is suspicious and notifications are enabled. The event is
dispatched in the background, so a listener failure does not fail
the login.

Known logins live in memory, in the `LoginStore`. Bring your own
storage by implementing `LoginStore` and building the service with
`SuspiciousLogin::with_store`. The per-user cap is
`max_known_per_user` (10 by default, at least 1); the oldest
records go first. A restart resets the baseline.

## Configuration

`SuspiciousLoginConfig` is the config section. `src/config.rs`
holds it. Every field has an env default.

| Setting | Env | Default |
|---|---|---|
| `notify_on_suspicious` | `SUSPICIOUS_LOGIN_NOTIFY` | `true` |
| `max_known_per_user` | `SUSPICIOUS_LOGIN_MAX_KNOWN` | `10` |
| `medium_threshold` | `SUSPICIOUS_LOGIN_MEDIUM_THRESHOLD` | `40` |
| `high_threshold` | `SUSPICIOUS_LOGIN_HIGH_THRESHOLD` | `70` |
| `preset` | `SUSPICIOUS_LOGIN_PRESET` | `"default"` |
| `prune_after_days` | `SUSPICIOUS_LOGIN_PRUNE_AFTER_DAYS` | `365` |
| `failed_attempt_threshold` | `SUSPICIOUS_LOGIN_FAILED_ATTEMPT_THRESHOLD` | `5` |
| `failed_attempt_window_minutes` | `SUSPICIOUS_LOGIN_FAILED_ATTEMPT_WINDOW_MINUTES` | `15` |
| `credential_stuffing_threshold` | `SUSPICIOUS_LOGIN_CREDENTIAL_STUFFING_THRESHOLD` | `5` |
| `credential_stuffing_window_minutes` | `SUSPICIOUS_LOGIN_CREDENTIAL_STUFFING_WINDOW_MINUTES` | `60` |
| `impossible_travel_max_speed_kmh` | `SUSPICIOUS_LOGIN_IMPOSSIBLE_TRAVEL_MAX_SPEED_KMH` | `900` |
| `impossible_travel_min_distance_km` | `SUSPICIOUS_LOGIN_IMPOSSIBLE_TRAVEL_MIN_DISTANCE_KM` | `300` |
| `unusual_time_utc_offset_hours` | `SUSPICIOUS_LOGIN_UNUSUAL_TIME_UTC_OFFSET_HOURS` | `0` |
| `notify_cooldown_minutes` | `SUSPICIOUS_LOGIN_NOTIFY_COOLDOWN_MINUTES` | `60` |

The preset names are `default`, `monitor_only`, and `none`. The
thresholds and check windows come from the config when the monitor
is built from it. The unusual-time offset is read by
`UnusualTimeCheck::from_config`, not by the policy, because that
check is opt-in.

## API Reference

### SuspiciousLoginMonitor

The full service (`src/monitor.rs`).

| Method | What it does |
|---|---|
| `record_success(user_id, context, options)` | Record, score, fire events, and run actions. Returns the `Assessment`. |
| `record_failed(identifier, context, options)` | Record a failure. No scoring, no actions. |
| `assess(attempt)` | Score without persisting, firing events, or running actions. |
| `attempt(auth, request, identifier, password, remember)` | Check credentials, record, and log a blocked login out with a 403. |
| `login(auth, request, user, remember)` | Record a login for an already-verified identity. |
| `attempts_for(user_id, limit)` | Recent attempts, oldest first within the window. |
| `forget_user(user_id)` / `forget_identifier(identifier)` | Erase known history. Pair both for a full erasure. |
| `prune()` | Delete attempts older than the configured retention. |
| `with_store` / `with_locator` / `with_reputation` / `with_policy` / `with_device_cookie_key` | Wire custom backends and policy. `with_in_memory_store(&config)` builds a database-free monitor. |

### Policy, Checks, and Actions

| Type | What it does |
|---|---|
| `Policy` | Checks, thresholds, and actions per level. Build with `try_from_preset`, `with_check`, `on_medium`, `on_high`, `thresholds`, `monitor_only`, `none`, and `validate`. |
| `Assessment` | `score`, `level`, `reasons`, `blocked`, `assessed`, `attempt_id`. |
| `RiskLevel` | `Low`, `Medium`, or `High`. |
| Checks | `NewDeviceCheck`, `NewIpCheck`, `NewCountryCheck`, `ImpossibleTravelCheck`, `FailedAttemptsCheck`, `CredentialStuffingCheck`, `SuspiciousUserAgentCheck`, `MultipleCountriesCheck`, `UnusualTimeCheck`, `CountryCheck`, `IpReputationCheck`, and `FnCheck` for closures. |
| `Action` | `Notify`, `Block`, or a custom action from `Action::from_fn` / `from_sync_fn` / a `LoginAction` implementation. |
| `Locator` / `ReputationLookup` | Geolocation and reputation backends. `NullLocator` and `NullReputationLookup` are the defaults; `StaticLocator` and `StaticReputationLookup` answer from a table. |
| `AttemptStore` | Attempt persistence. `DatabaseAttemptStore` is the default; `InMemoryAttemptStore` needs no database. |
| `DeviceCookie` | `cookie_for`, `issue` / `recognize`, and the signed `issue_signed` / `recognize_signed` forms. |
| `SuspiciousLogin` | The lightweight sync service: `check`, `record_login`, `check_and_record`, `known_logins`, `forget_user`, returning a `Verdict`. |
| Events | `LoginAttemptRecorded`, `SuspiciousLoginDetected`, `SuspiciousLoginBlocked`, and the `SuspiciousLoginMail` warning mail. |

## Limitations

- No geolocation or reputation backend ships in the crate. With the
  null defaults, country, travel, and reputation checks never fire.
  You wire a backend through the `Locator` and `ReputationLookup`
  traits.
- The unsigned device cookie only works on routes behind the web
  group's `EncryptCookies`. Outside it, the cookie travels in the
  clear and anyone can forge it; use the signed form there.
- Identifiers (usually emails) are stored as typed, normalized for
  case. If that is too much personal data for your retention
  policy, shorten `prune_after_days` and forget identifiers on
  account deletion.
- A blocked login through the helpers returns 403 with a plain
  message, so your login form handles it as a refusal, not a
  validation error.
- The lightweight sync service keeps known logins in memory, so a
  restart resets its baseline. The monitor's database history does
  not have this problem.
- Scores are a heuristic, not a verdict. A user on a VPN, a new
  phone, or a trip scores points for being new, and an attacker who
  reuses the victim's device and IP scores nothing. Treat medium
  risk as a warning, and reserve blocking for high risk or for
  logins that also fail another check of yours.
- The unusual-time check uses a fixed UTC offset, not an IANA
  timezone, so it does not follow daylight saving time.


## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-suspicious-login/LICENSE).

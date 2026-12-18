//! Console commands: inspect a lookup, update the MaxMind database.

#[cfg(feature = "maxmind")]
use laravel::config::Section;
use laravel::console::Console;
use laravel::container::Inject;

#[cfg(feature = "maxmind")]
use crate::config::GeoIpConfig;
use crate::geoip::GeoIp;

/// Look up one IP address and print its location.
#[laravel::console::command("geoip:lookup")]
pub async fn lookup(
    /// The IP address to look up.
    #[arg(long)]
    ip: String,
    console: &mut Console,
    geoip: Inject<GeoIp>,
) -> laravel::Result<()> {
    let location = geoip
        .lookup_str(&ip)
        .await
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    console.line(format!("IP: {}", location.ip));
    console.line(format!("Class: {}", location.class.label()));
    console.line(format!("Provider: {}", location.provider));
    let fields: [(&str, Option<String>); 8] = [
        ("Country", location.country.clone()),
        ("Country code", location.country_code.clone()),
        ("Region", location.region.clone()),
        ("City", location.city.clone()),
        ("Postal code", location.postal_code.clone()),
        ("Time zone", location.timezone.clone()),
        ("ISP", location.isp.clone()),
        ("Organization", location.organization.clone()),
    ];
    for (label, value) in fields {
        if let Some(value) = value {
            console.line(format!("{label}: {value}"));
        }
    }
    if let (Some(latitude), Some(longitude)) = (location.latitude, location.longitude) {
        console.line(format!("Coordinates: {latitude}, {longitude}"));
    }
    Ok(())
}

/// Download the current MaxMind database and install it at
/// `GEOIP_MAXMIND_PATH`. Schedule it weekly; MaxMind updates the
/// GeoLite2 databases twice a week.
#[cfg(feature = "maxmind")]
#[laravel::console::command("geoip:update")]
pub async fn update(console: &mut Console, config: Section<GeoIpConfig>) -> laravel::Result<()> {
    use crate::secret::ApiKey;
    use crate::updater::MaxMindUpdater;

    if config.maxmind_path.trim().is_empty() {
        return Err(laravel::Error::msg(
            "GEOIP_MAXMIND_PATH is required for geoip:update",
        ));
    }
    let license_key = ApiKey::new(&config.maxmind_license_key).map_err(|_| {
        laravel::Error::msg("GEOIP_MAXMIND_LICENSE_KEY is required for geoip:update")
    })?;
    let updater = MaxMindUpdater::new(license_key, config.maxmind_edition.trim())
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    let info = updater
        .update(std::path::Path::new(config.maxmind_path.trim()))
        .await
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    console.success(format!(
        "Updated {} database (built {}, {} nodes) at {}",
        info.database_type,
        info.build_epoch,
        info.node_count,
        config.maxmind_path.trim()
    ));
    Ok(())
}

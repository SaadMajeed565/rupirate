use laravel::db::AnyTransaction;

/// Feature columns for the media library: a UUID per row, arbitrary
/// JSON custom properties, and the responsive-image width map.
///
/// All three columns are nullable so rows created before this
/// migration survive it unchanged (their values read back as `None`).
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("media", |table| {
            table.string("uuid").nullable();
            table.text("custom_properties").nullable();
            table.text("responsive_images").nullable();
        })
        .await?;
    tx.schema()
        .alter("media", |table| {
            table.index("uuid");
        })
        .await
}

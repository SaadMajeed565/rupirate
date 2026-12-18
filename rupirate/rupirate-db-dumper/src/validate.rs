use crate::DbDumperError;

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

pub(crate) fn check_no_nul(value: &str, what: &str) -> Result<(), DbDumperError> {
    if value.contains('\0') {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} must not contain NUL bytes"
        )));
    }
    Ok(())
}

pub(crate) fn check_no_nul_many<'a>(
    values: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<(), DbDumperError> {
    for (value, what) in values {
        check_no_nul(value, what)?;
    }
    Ok(())
}

/// Validate a database or table name that is passed to a dump tool as a
/// bare positional argument. Such a name must not be empty, must not start
/// with `-` (the tool would read it as an option: a database named
/// `--all-databases` would dump every database), and must not contain
/// control characters. Spaces are allowed: arguments are passed as
/// separate argv items, never through a shell.
pub(crate) fn validate_name(value: &str, what: &str) -> Result<(), DbDumperError> {
    if value.is_empty() {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} must not be empty"
        )));
    }
    if value.starts_with('-') {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} {value:?} starts with '-', which the dump tool would read as an option"
        )));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} {value:?} contains control characters"
        )));
    }
    Ok(())
}

pub(crate) fn validate_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
    what: &str,
) -> Result<(), DbDumperError> {
    for name in names {
        validate_name(name, what)?;
    }
    Ok(())
}

/// `include_tables` and `exclude_tables` cannot be combined: upstream
/// refuses the combination too.
pub(crate) fn validate_table_selection(
    include_tables: &[String],
    exclude_tables: &[String],
) -> Result<(), DbDumperError> {
    if !include_tables.is_empty() && !exclude_tables.is_empty() {
        return Err(DbDumperError::InvalidArgument(
            "include_tables and exclude_tables cannot both be set; clear one before using the other"
                .to_string(),
        ));
    }
    Ok(())
}

/// Parse a comma-separated table list (`"users, orders"`).
pub(crate) fn parse_csv(tables: &str) -> Vec<String> {
    tables
        .split(',')
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

/// The dump binary must be named: an empty string would fail later
/// with a confusing spawn error.
pub(crate) fn validate_binary(binary: &str) -> Result<(), DbDumperError> {
    if binary.is_empty() {
        return Err(DbDumperError::InvalidArgument(
            "binary path must not be empty".to_string(),
        ));
    }
    check_no_nul(binary, "binary path")
}

/// Port 0 is not a connectable port.
pub(crate) fn validate_port(port: Option<u16>) -> Result<(), DbDumperError> {
    if port == Some(0) {
        return Err(DbDumperError::InvalidArgument(
            "port must not be 0".to_string(),
        ));
    }
    Ok(())
}

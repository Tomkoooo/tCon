//! Which environment variables spawned processes must not get.

/// Variable names that look like secrets. tCon never passes these to terminals from its
/// own settings (the project env editor rejects them too).
pub fn is_secret_env_name(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"]
        .iter()
        .any(|s| n.contains(s))
}

/// Inherited variables that belong to tCon's own build/launch (e.g. `npm run tauri dev`,
/// CI signing) and must not leak into user shells.
pub fn is_build_env_name(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "APPLE_CERTIFICATE",
        "APPLE_CERTIFICATE_PASSWORD",
        "APPLE_PASSWORD",
        "APPLE_API_KEY",
        "APPLE_API_KEY_PATH",
        "APPLE_API_ISSUER",
        "APPLE_SIGNING_IDENTITY",
        "APPLE_ID",
        "APPLE_TEAM_ID",
        "KEYCHAIN_PASSWORD",
    ];
    name.starts_with("TAURI_")
        || name.starts_with("npm_")
        || name.starts_with("NPM_CONFIG_")
        || EXACT.contains(&name)
}

/// Names of variables in tCon's own environment that spawned processes must not inherit.
pub fn inherited_vars_to_strip() -> Vec<String> {
    std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| is_build_env_name(k))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_name_classification() {
        for n in [
            "ANTHROPIC_API_KEY",
            "GITHUB_TOKEN",
            "db_password",
            "AWS_SECRET_ACCESS_KEY",
            "GOOGLE_APPLICATION_CREDENTIALS",
        ] {
            assert!(is_secret_env_name(n), "{n}");
        }
        for n in ["CLAUDE_CONFIG_DIR", "NODE_ENV", "PATH", "ANTHROPIC_MODEL"] {
            assert!(!is_secret_env_name(n), "{n}");
        }
        for n in [
            "TAURI_SIGNING_PRIVATE_KEY",
            "TAURI_ENV_DEBUG",
            "npm_config__authToken",
            "APPLE_PASSWORD",
            "APPLE_CERTIFICATE",
        ] {
            assert!(is_build_env_name(n), "{n}");
        }
        assert!(!is_build_env_name("HOME") && !is_build_env_name("CLAUDE_CONFIG_DIR"));
    }
}

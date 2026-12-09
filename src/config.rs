use std::{env, error::Error, fs, io, path::PathBuf};

/// Runtime configuration resolved once at process startup.
///
/// systemd credentials take precedence over the development-only PAAS_TOKEN
/// environment fallback. Secret values are deliberately never logged.
pub struct Config {
    pub token: String,
    pub data_dir: PathBuf,
}

impl Config {
    pub fn load() -> Result<Self, Box<dyn Error + Send + Sync>> {
        let token = if let Some(directory) = env::var_os("CREDENTIALS_DIRECTORY") {
            fs::read_to_string(PathBuf::from(directory).join("api-token"))?
        } else {
            env::var("PAAS_TOKEN").unwrap_or_default()
        };
        let token = token.trim().to_owned();

        if !valid_admin_token(&token) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "set PAAS_TOKEN or provide a valid systemd api-token credential (32–128 alphanumeric characters)",
            )
            .into());
        }

        let data_dir = PathBuf::from(env::var("PAAS_DATA_DIR").unwrap_or_else(|_| "data".into()));

        Ok(Self { token, data_dir })
    }
}

fn valid_admin_token(token: &str) -> bool {
    (32..=128).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::valid_admin_token;

    #[test]
    fn admin_token_requires_32_to_128_ascii_alphanumeric_characters() {
        assert!(!valid_admin_token(""));
        assert!(!valid_admin_token(&"a".repeat(31)));
        assert!(valid_admin_token(&"a".repeat(32)));
        assert!(valid_admin_token(&"a".repeat(128)));
        assert!(!valid_admin_token(&"a".repeat(129)));
        let mut invalid_character = "a".repeat(31);
        invalid_character.push('!');
        assert!(!valid_admin_token(&invalid_character));
        assert!(!valid_admin_token(&"á".repeat(32)));
    }
}

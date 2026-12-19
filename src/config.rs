use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppConfig {
    pub disable_registration: bool,
}

impl AppConfig {
    pub fn load(path: &Path) -> io::Result<Self> {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        Self::parse(&contents)
    }

    fn parse(contents: &str) -> io::Result<Self> {
        let mut config = Self::default();
        let mut saw_disable_registration = false;
        for (line_index, line) in contents.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(invalid_config(line_index, "expected key = value"));
            };
            if key.trim() != "disable_registration" {
                return Err(invalid_config(line_index, "unknown setting"));
            }
            if saw_disable_registration {
                return Err(invalid_config(line_index, "duplicate setting"));
            }
            config.disable_registration = match value.trim() {
                "true" => true,
                "false" => false,
                _ => return Err(invalid_config(line_index, "expected true or false")),
            };
            saw_disable_registration = true;
        }
        Ok(config)
    }
}

pub fn config_path(
    args: impl IntoIterator<Item = OsString>,
    config_env: Option<OsString>,
    home_env: Option<OsString>,
) -> io::Result<PathBuf> {
    let mut args = args.into_iter();
    let mut command_line_path = None;
    while let Some(argument) = args.next() {
        if argument == "-c" {
            if command_line_path.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the -c option may only be specified once",
                ));
            }
            command_line_path = Some(args.next().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "-c requires a config file path",
                )
            })?);
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unknown argument: {}", argument.to_string_lossy()),
            ));
        }
    }

    if let Some(path) = command_line_path.or(config_env) {
        return Ok(PathBuf::from(path));
    }

    let home = home_env
        .or_else(|| env::var_os("HOME"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    Ok(PathBuf::from(home).join(".config/holster.conf"))
}

fn invalid_config(line_index: usize, message: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("config line {}: {message}", line_index + 1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn config_path_uses_cli_then_environment_then_home_default() {
        assert_eq!(
            config_path(
                args(&["-c", "/tmp/cli.conf"]),
                Some("/env.conf".into()),
                None
            )
            .unwrap(),
            PathBuf::from("/tmp/cli.conf")
        );
        assert_eq!(
            config_path(Vec::<OsString>::new(), Some("/env.conf".into()), None).unwrap(),
            PathBuf::from("/env.conf")
        );
        assert_eq!(
            config_path(Vec::<OsString>::new(), None, Some("/home/test".into())).unwrap(),
            PathBuf::from("/home/test/.config/holster.conf")
        );
    }

    #[test]
    fn parses_registration_setting_and_rejects_invalid_values() {
        assert!(!AppConfig::parse("").unwrap().disable_registration);
        assert!(
            AppConfig::parse("# comments are allowed\ndisable_registration = true\n")
                .unwrap()
                .disable_registration
        );
        assert!(AppConfig::parse("disable_registration = maybe").is_err());
        assert!(AppConfig::parse("unknown = true").is_err());
        assert!(
            AppConfig::parse("disable_registration = true\ndisable_registration = false").is_err()
        );
    }

    #[test]
    fn command_line_config_requires_a_path_and_rejects_unknown_options() {
        assert!(config_path(args(&["-c"]), None, None).is_err());
        assert!(config_path(args(&["--config", "file"]), None, None).is_err());
    }
}

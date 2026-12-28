use std::ffi::OsString;

pub const HELP: &str = "\
TurboCord, a light client for Discord-compatible servers.

Usage: turbocord [OPTIONS]

  -h, --help       Shows this help
  -V, --version    Shows the version

Environment:
  TURBOCORD_DATA_DIR    Folder of the settings, themes and plugins
  TURBOCORD_LOG         What to log, such as \"info\" or \"turbocord_core=debug\"";

#[derive(Debug, PartialEq, Eq)]
pub enum Args {
    Run,
    Help,
    Version,
    Unknown(String),
}

impl Args {
    pub fn parse(args: &[OsString]) -> Self {
        // One option at most makes sense: the first one decides.
        match args.first().map(|a| a.to_string_lossy()) {
            None => Self::Run,
            Some(a) if a == "-h" || a == "--help" => Self::Help,
            Some(a) if a == "-V" || a == "--version" => Self::Version,
            Some(a) => Self::Unknown(a.into_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let parse = |args: &[&str]| Args::parse(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(parse(&[]), Args::Run);
        assert_eq!(parse(&["-V"]), Args::Version);
        assert_eq!(parse(&["--help", "x"]), Args::Help);
        assert_eq!(parse(&["--what"]), Args::Unknown("--what".into()));
    }
}

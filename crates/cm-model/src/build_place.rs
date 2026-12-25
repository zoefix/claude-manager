use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::ParseEnumError;

/// Where the builds, test suites and package installs of an account's agents run
/// (docs/host-builds.md): on this computer through the `host` tools, or in the account's Linux.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum BuildPlace {
    /// This Mac or Windows PC; Linux only runs the agents.
    #[default]
    Host,
    Linux,
}

impl BuildPlace {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Linux => "linux",
        }
    }
}

impl FromStr for BuildPlace {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "host" => Ok(Self::Host),
            "linux" => Ok(Self::Linux),
            _ => Err(ParseEnumError {
                kind: "build place",
                value: value.to_owned(),
            }),
        }
    }
}

impl fmt::Display for BuildPlace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_writes_and_defaults_to_this_computer() {
        for place in [BuildPlace::Host, BuildPlace::Linux] {
            assert_eq!(place.as_str().parse::<BuildPlace>().unwrap(), place);
            let wire = serde_json::to_value(place).unwrap();
            assert_eq!(wire, place.as_str());
        }
        assert_eq!(BuildPlace::default(), BuildPlace::Host);
        assert!("Linux".parse::<BuildPlace>().is_err());
        assert!("".parse::<BuildPlace>().is_err());
    }
}

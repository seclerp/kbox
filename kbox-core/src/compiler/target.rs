use core::fmt;
use std::str::FromStr;

use anyhow::{Error, anyhow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum CompilerTarget {
    Js,
}

impl fmt::Display for CompilerTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompilerTarget::Js => write!(f, "js"),
        }
    }
}

impl FromStr for CompilerTarget {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "js" => Ok(CompilerTarget::Js),
            _ => Err(anyhow!("Unknown compiler id: {s}")),
        }
    }
}

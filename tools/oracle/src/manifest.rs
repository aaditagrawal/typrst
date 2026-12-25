//! Manifest lines. See FORMAT.md.

use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Copy, Clone, Default, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Suite,
    #[default]
    Cli,
}

#[derive(Debug, Copy, Clone, Default, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    Paged,
    Html,
    Bundle,
    Eval,
    Repr,
}

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Self::Paged => "paged",
            Self::Html => "html",
            Self::Bundle => "bundle",
            Self::Eval => "eval",
            Self::Repr => "repr",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub name: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub target: Target,
    #[serde(default = "default_root")]
    pub root: String,
    #[serde(default = "default_main")]
    pub main: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub packages: Vec<String>,
    #[serde(default)]
    pub fonts: Vec<String>,
    #[serde(default)]
    pub assets: Option<String>,
    #[serde(default = "default_timestamp")]
    pub timestamp: i64,
    #[serde(default)]
    pub pdf: Option<Vec<String>>,
}

fn default_root() -> String {
    ".".into()
}

fn default_main() -> String {
    "main.typ".into()
}

fn default_timestamp() -> i64 {
    43200
}

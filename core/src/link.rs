use anyhow::{Context, Result, ensure};
use data_encoding::BASE64URL_NOPAD;
use iroh::EndpointAddr;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

const SCHEME: &str = "tincan:";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub name: String,
    pub addr: EndpointAddr,
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = postcard::to_stdvec(self).map_err(|_| fmt::Error)?;
        write!(f, "{SCHEME}{}", BASE64URL_NOPAD.encode(&bytes))
    }
}

impl FromStr for Link {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let code = text.trim().strip_prefix(SCHEME).context("A Tincan link starts with “tincan:”.")?;
        ensure!(code.len() < 4096, "This link is too long to be a Tincan link.");
        let bytes = BASE64URL_NOPAD.decode(code.as_bytes()).context("Part of this link is missing.")?;
        let mut link: Link = postcard::from_bytes(&bytes).context("Part of this link is missing.")?;
        link.name = crate::wire::tidy(&link.name);
        Ok(link)
    }
}

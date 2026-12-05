//! A TLS ClientHello, reduced to the comparable TLS summary.

use crate::interfaces::bundle::Tls;

/// What a ClientHello shows of the client: its TLS summary.
pub type Hello = Tls;

const SERVER_NAME: u16 = 0x0000;
const SUPPORTED_GROUPS: u16 = 0x000a;
const SIGNATURE_ALGORITHMS: u16 = 0x000d;
const ALPN: u16 = 0x0010;
const SUPPORTED_VERSIONS: u16 = 0x002b;

fn is_grease(value: u16) -> bool {
    value & 0x0f0f == 0x0a0a && value >> 8 == value & 0xff
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<usize> {
        self.take(1).map(|b| b[0] as usize)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn u24(&mut self) -> Option<usize> {
        self.take(3)
            .map(|b| (b[0] as usize) << 16 | (b[1] as usize) << 8 | b[2] as usize)
    }

    /// A vector with a length prefix of `width` bytes.
    fn vec(&mut self, width: usize) -> Option<Reader<'a>> {
        let len = match width {
            1 => self.u8()?,
            2 => self.u16()? as usize,
            _ => self.u24()?,
        };
        self.take(len).map(Reader)
    }

    fn u16s(mut self) -> Vec<u16> {
        let mut out = Vec::new();
        while let Some(v) = self.u16() {
            out.push(v);
        }
        out
    }
}

fn hex(values: &[u16]) -> String {
    values
        .iter()
        .map(|v| format!("{v:04x}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The summary of the ClientHello at the start of `raw`.
pub fn parse(raw: &[u8]) -> Option<Hello> {
    let mut record = Reader(raw);
    if record.u8()? != 0x16 {
        return None;
    }
    record.u16()?;
    let mut handshake = record.vec(2)?;
    if handshake.u8()? != 0x01 {
        return None;
    }
    let mut hello = handshake.vec(3)?;
    let legacy_version = hello.u16()?;
    hello.take(32)?;
    hello.vec(1)?;
    let ciphers: Vec<u16> = hello
        .vec(2)?
        .u16s()
        .into_iter()
        .filter(|c| !is_grease(*c))
        .collect();
    hello.vec(1)?;
    let mut extensions = hello.vec(2)?;

    let (mut types, mut sni, mut alpn) = (Vec::new(), false, String::new());
    let (mut sigalgs, mut versions, mut groups) = (Vec::new(), Vec::new(), Vec::new());
    while !extensions.0.is_empty() {
        let kind = extensions.u16()?;
        let mut data = extensions.vec(2)?;
        if is_grease(kind) {
            continue;
        }
        types.push(kind);
        match kind {
            SERVER_NAME => sni = true,
            ALPN => {
                let mut list = data.vec(2)?;
                if let Some(first) = list.vec(1) {
                    alpn = String::from_utf8_lossy(first.0).into_owned();
                }
            }
            SIGNATURE_ALGORITHMS => sigalgs = data.vec(2)?.u16s(),
            SUPPORTED_VERSIONS => versions = data.vec(1)?.u16s(),
            SUPPORTED_GROUPS => groups = data.vec(2)?.u16s(),
            _ => {}
        }
    }

    let version = versions
        .into_iter()
        .filter(|v| !is_grease(*v))
        .max()
        .unwrap_or(legacy_version);
    let version = match version {
        0x0304 => "13",
        0x0303 => "12",
        0x0302 => "11",
        0x0301 => "10",
        _ => "00",
    };
    let alpn = match (alpn.chars().next(), alpn.chars().last()) {
        (Some(first), Some(last)) => format!("{first}{last}"),
        _ => "00".into(),
    };
    let head = format!(
        "t{version}{}{:02}{:02}{alpn}",
        if sni { 'd' } else { 'i' },
        ciphers.len().min(99),
        types.len().min(99),
    );
    let mut sorted_ciphers = ciphers;
    sorted_ciphers.sort_unstable();
    let mut sorted_types: Vec<u16> = types
        .into_iter()
        .filter(|t| *t != SERVER_NAME && *t != ALPN)
        .collect();
    sorted_types.sort_unstable();
    let sigalgs: Vec<u16> = sigalgs.into_iter().filter(|s| !is_grease(*s)).collect();
    Some(Tls {
        ja4_r: format!(
            "{head}_{}_{}_{}",
            hex(&sorted_ciphers),
            hex(&sorted_types),
            hex(&sigalgs)
        ),
        groups: groups.into_iter().filter(|g| !is_grease(*g)).collect(),
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/net/capture/hello.rs"]
mod tests;

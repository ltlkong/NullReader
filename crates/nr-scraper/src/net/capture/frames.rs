//! The client's side of an HTTP/2 connection, read frame by frame.

use crate::interfaces::bundle::Priority;
use tokio::io::{AsyncRead, AsyncReadExt};

pub(super) const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// Larger frames are refused.
const MAX_FRAME: usize = 1 << 20;

const DATA: u8 = 0x0;
const HEADERS: u8 = 0x1;
const SETTINGS: u8 = 0x4;
const GOAWAY: u8 = 0x7;
const WINDOW_UPDATE: u8 = 0x8;
const CONTINUATION: u8 = 0x9;

const END_STREAM: u8 = 0x1;
const ACK: u8 = 0x1;
const END_HEADERS: u8 = 0x4;
const PADDED: u8 = 0x8;
const PRIORITY: u8 = 0x20;

pub(super) enum Frame {
    Settings {
        ack: bool,
        values: Vec<(u16, u32)>,
    },
    WindowUpdate {
        stream: u32,
        increment: u32,
    },
    /// A header block fragment, the priority when HEADERS carried one.
    Headers(Block),
    Continuation(Block),
    GoAway,
    Other,
}

pub(super) struct Block {
    stream: u32,
    end_headers: bool,
    priority: Option<Priority>,
    fragment: Vec<u8>,
}

/// The connection's first frames as the client sent them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preface {
    /// Its first SETTINGS frame: (identifier, value) in order.
    pub settings: Vec<(u16, u32)>,
    /// The increment of its first `WINDOW_UPDATE` on the connection, when it sent one.
    pub window_update: Option<u32>,
    /// Types of the frames the client sent before its first request's HEADERS, acknowledgements
    /// left out.
    pub frames: Vec<u8>,
}

/// One request's HEADERS.
#[derive(Debug, Clone)]
pub struct Request {
    /// The stream it was sent on.
    pub stream: u32,
    /// The priority its HEADERS frame carried, if any.
    pub priority: Option<Priority>,
    /// Every header in order, pseudo-headers included.
    pub headers: Vec<(String, String)>,
}

impl Request {
    /// `:path`.
    pub fn path(&self) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == ":path")
            .map(|(_, v)| v.as_str())
    }

    /// `m,a,s,p` and so on.
    pub fn pseudo_header_order(&self) -> String {
        self.headers
            .iter()
            .filter_map(|(n, _)| n.strip_prefix(':').and_then(|n| n.get(..1)))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// The regular headers, in order.
    pub fn regular(&self) -> Vec<(String, String)> {
        self.headers
            .iter()
            .filter(|(n, _)| !n.starts_with(':'))
            .cloned()
            .collect()
    }
}

fn u32_at(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub(super) async fn read<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<Frame> {
    let mut head = [0u8; 9];
    r.read_exact(&mut head).await?;
    let len = (head[0] as usize) << 16 | (head[1] as usize) << 8 | head[2] as usize;
    let (kind, flags) = (head[3], head[4]);
    let stream = u32_at(&head[5..]) & 0x7fff_ffff;
    if len > MAX_FRAME {
        return Err(malformed("frame too large"));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).await?;
    Ok(match kind {
        SETTINGS => Frame::Settings {
            ack: flags & ACK != 0,
            values: payload
                .as_chunks::<6>()
                .0
                .iter()
                .map(|c| (u16::from_be_bytes([c[0], c[1]]), u32_at(&c[2..])))
                .collect(),
        },
        WINDOW_UPDATE if payload.len() >= 4 => Frame::WindowUpdate {
            stream,
            increment: u32_at(&payload) & 0x7fff_ffff,
        },
        HEADERS => {
            let mut body = payload.as_slice();
            let mut pad = 0;
            if flags & PADDED != 0 {
                let (&length, rest) = body.split_first().ok_or_else(|| malformed("padding"))?;
                pad = length as usize;
                body = rest;
            }
            let mut priority = None;
            if flags & PRIORITY != 0 {
                if body.len() < 5 {
                    return Err(malformed("priority"));
                }
                let dependency = u32_at(body);
                priority = Some(Priority {
                    weight: u16::from(body[4]) + 1,
                    depends_on: dependency & 0x7fff_ffff,
                    exclusive: dependency & 0x8000_0000 != 0,
                });
                body = &body[5..];
            }
            if pad > body.len() {
                return Err(malformed("padding"));
            }
            Frame::Headers(Block {
                stream,
                end_headers: flags & END_HEADERS != 0,
                priority,
                fragment: body[..body.len() - pad].to_vec(),
            })
        }
        CONTINUATION => Frame::Continuation(Block {
            stream,
            end_headers: flags & END_HEADERS != 0,
            priority: None,
            fragment: payload,
        }),
        GOAWAY => Frame::GoAway,
        _ => Frame::Other,
    })
}

fn malformed(what: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("malformed HTTP/2 frame: {what}"),
    )
}

fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    let mut out = vec![(len >> 16) as u8, (len >> 8) as u8, len as u8, kind, flags];
    out.extend_from_slice(&stream.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// An empty SETTINGS frame, or its acknowledgement.
pub(super) fn settings(ack: bool) -> Vec<u8> {
    frame(SETTINGS, if ack { ACK } else { 0 }, 0, &[])
}

/// The server's view of one connection.
#[derive(Default)]
pub(super) struct Connection {
    preface: Preface,
    requested: bool,
    decoder: loona_hpack::Decoder<'static>,
    encoder: loona_hpack::Encoder<'static>,
    /// A header block waiting for its CONTINUATION frames.
    open: Option<Block>,
}

impl Connection {
    pub(super) fn settings(&mut self, values: Vec<(u16, u32)>) {
        if !self.requested {
            self.preface.frames.push(SETTINGS);
            if self.preface.settings.is_empty() {
                self.preface.settings = values;
            }
        }
    }

    pub(super) fn window_update(&mut self, increment: u32) {
        if !self.requested {
            self.preface.frames.push(WINDOW_UPDATE);
            self.preface.window_update.get_or_insert(increment);
        }
    }

    pub(super) fn preface(&self) -> Preface {
        self.preface.clone()
    }

    /// A HEADERS or CONTINUATION frame; the request once its block is whole.
    pub(super) fn block(&mut self, block: Block, first: bool) -> Result<Option<Request>, String> {
        if first && !self.requested {
            self.preface.frames.push(HEADERS);
            self.requested = true;
        }
        let whole = match self.open.take() {
            Some(mut open) if !first => {
                open.fragment.extend_from_slice(&block.fragment);
                open.end_headers = block.end_headers;
                open
            }
            _ => block,
        };
        if !whole.end_headers {
            self.open = Some(whole);
            return Ok(None);
        }
        let headers = self
            .decoder
            .decode(&whole.fragment)
            .map_err(|e| format!("hpack: {e:?}"))?
            .into_iter()
            .map(|(n, v)| {
                (
                    String::from_utf8_lossy(&n).into_owned(),
                    String::from_utf8_lossy(&v).into_owned(),
                )
            })
            .collect();
        Ok(Some(Request {
            stream: whole.stream,
            priority: whole.priority,
            headers,
        }))
    }

    /// `200` with `headers` and `body`, ending the stream.
    pub(super) fn answer(
        &mut self,
        stream: u32,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Vec<u8> {
        let mut list: Vec<(&[u8], &[u8])> = vec![(b":status", b"200")];
        list.extend(headers.iter().map(|(n, v)| (n.as_bytes(), v.as_bytes())));
        let block = self.encoder.encode(list);
        let mut out = frame(HEADERS, END_HEADERS, stream, &block);
        out.extend(frame(DATA, END_STREAM, stream, body));
        out
    }
}

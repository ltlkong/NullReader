//! What the pass collects: the page facts (`crate::judge::Fact`), and the little it must remember
//! of where it is in the document to collect them.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;

use xxhash_rust::xxh3::{Xxh3DefaultBuilder, xxh3_64};

use regex::Regex;

use super::text::{bounded, decode, decode_attribute, push_bounded, squeeze, text_of_markup};
use crate::judge::facts::{Fact, SOURCE_BYTES, bounds};

/// JSON-LD is matched over this much at a time, keeping this much of the end for a match across two
/// pieces.
const LD_PIECE: usize = 64 << 10;
const LD_OVERLAP: usize = 64;

/// What is kept to tell the names a page's JSON-LD lists and does not show (`listed_unshown`).
const LISTED_KEPT: usize = 1 << 20;

/// A character reference is read up to this many characters.
const REFERENCE_CHARS: u8 = 32;

/// A text node is gathered up to this many bytes.
const NODE_BYTES: usize = 8 << 10;

/// A fact's value as the judge reads it, and whether it is final.
pub(crate) enum Value<'a> {
    Number(u64),
    Flag(bool),
    Text(&'a str),
    Bytes(&'a [u8]),
    List(&'a [String]),
}

/// Items, each once, in the order first met.
#[derive(Default)]
pub(crate) struct Names {
    pub items: Vec<String>,
    /// An item's hash to its index; another item of the same hash is looked for among all of them.
    seen: HashMap<u64, usize, Xxh3DefaultBuilder>,
}

impl Names {
    fn add(&mut self, name: &str) {
        if self.full() || name.is_empty() {
            return;
        }
        let name = if name.len() > bounds::NAME_CHARS {
            Cow::Owned(bounded(name, bounds::NAME_CHARS))
        } else {
            Cow::Borrowed(name)
        };
        let hash = xxh3_64(name.as_bytes());
        match self.seen.get(&hash) {
            Some(&at) if self.items[at] == *name => return,
            Some(_) if self.items.iter().any(|item| *item == *name) => return,
            Some(_) => {}
            None => {
                self.seen.insert(hash, self.items.len());
            }
        }
        self.items.push(name.into_owned());
    }

    fn full(&self) -> bool {
        self.items.len() >= bounds::NAMES
    }
}

#[derive(Default)]
pub(crate) struct Facts {
    /// Collect page facts at all (an HTML document); otherwise only `source`.
    pub html: bool,
    /// JSON-LD that declares a product, and a list of items (`item-list-json-ld`).
    product_ld: Option<Regex>,
    item_list_ld: Option<Regex>,
    /// A list of ids in JSON data (`id-list-json`), when a rule reads whether there is one.
    id_list: Option<Regex>,
    /// A rule reads `listed_unshown`: the shown text and the JSON-LD that declares a list are kept
    /// for it.
    keeps_listed: bool,
    shown_kept: String,
    ld_kept: Vec<String>,
    /// More of them than is kept.
    listed_over: bool,
    /// What was read of them last, and of how much kept.
    listed: Cell<Option<Listed>>,
    /// The texts and lists window is still open.
    pub window: bool,
    /// The tokenizer is done: the document ended, its markup reached the inspection's bound or the
    /// markup could not be read further.
    pub ended: bool,

    pub shown_text: u64,
    pub main_shown_text: u64,
    pub unframed_shown_text: u64,
    pub parked_text: u64,
    pub main_hidden_text: u64,
    pub main_drawn: u64,
    /// Of `shown_text`, a drawing's (`svg`): an element that shows only that shows nothing.
    pub drawing_text: u64,
    /// How many elements each selector a rule asks for (`seen`) has found.
    pub seen: Vec<u64>,
    /// How many elements each selector a rule asks for (`empty`) has found that showed nothing, and
    /// the `seen` count of what each is to hold.
    pub empty: Vec<u64>,
    pub empty_holding: Vec<Option<usize>>,
    /// How many elements each pattern a rule asks for (`named`) names.
    pub named: Vec<u64>,
    pub scripts: u64,
    pub drawn: u64,
    pub fields: u64,
    pub prose_paragraphs: u64,
    pub forms: u64,
    pub most_data_keys: u64,
    pub has_h1: bool,
    pub declares_product: bool,
    pub declares_item_list: bool,
    pub data_lists_ids: bool,

    pub source: Vec<u8>,
    pub title: Option<String>,
    pub text: String,
    text_chars: usize,
    pub texts: Vec<String>,
    pub headings: Vec<String>,
    pub top_headings: Vec<String>,
    pub error_headings: Vec<String>,
    first_heading: bool,
    pub ids: Names,
    pub shown_names: Names,
    pub form_actions: Vec<String>,
    pub frame_srcs: Vec<String>,
    pub script_srcs: Vec<String>,
    pub inline_scripts: Vec<String>,
    pub meta_refreshes: Vec<String>,
    pub noscripts: Vec<String>,

    // Where the pass is.
    pub hidden_depth: u32,
    pub main_depth: u32,
    pub frame_depth: u32,
    pub parked_depth: u32,
    pub svg_depth: u32,
    pub error_depth: u32,
    pub badge_depth: u32,
    pub in_head: bool,
    /// Bytes of scripts, of style sheets and of long tags read while the window is open.
    pub raw_bytes: usize,
    /// Bytes of scripts, of style sheets and of long tags read in the whole document.
    pub all_raw_bytes: usize,
    node: String,
    /// The shown text node being read has shown a character, and the white space met since its last
    /// one.
    in_text: bool,
    spaces: u64,
    /// Characters read of a character reference the node is in; 0: in none.
    reference: u8,
    pub title_open: Option<String>,
    pub heading: Option<Heading>,
    pub paragraph: Option<Paragraph>,
    pub script: Option<Script>,
    pub noscript: Option<String>,
}

/// What the JSON-LD kept lists, as read last: of how much kept, and the names not shown and shown.
#[derive(Clone, Copy)]
struct Listed {
    kept: (usize, usize),
    names: (u64, u64),
}

pub(crate) struct Heading {
    pub level: u8,
    pub text: String,
}

#[derive(Default)]
pub(crate) struct Paragraph {
    /// Characters from the first that is not white space.
    chars: usize,
    /// Of those, the white space at the end so far.
    trailing: usize,
    counted: bool,
}

pub(crate) struct Script {
    /// Of a type a browser runs.
    pub runs: bool,
    /// Already counted in `scripts`.
    pub counted: bool,
    /// Its code is kept (`inline_scripts`).
    pub keep: Option<String>,
    /// JSON-LD, matched for a product.
    pub ld: Option<String>,
    /// JSON data, matched for a list of ids.
    pub data: Option<String>,
}

fn push_item(list: &mut Vec<String>, max: usize, item: String) {
    if list.len() < max && !item.is_empty() {
        list.push(item);
    }
}

fn address(value: &str) -> String {
    bounded(decode_attribute(value).trim(), bounds::ADDRESS_CHARS)
}

impl Facts {
    /// `seen`, `empty`, `named`: how many selectors and patterns the rules ask to have seen.
    pub(crate) fn new(
        html: bool,
        product_ld: Regex,
        item_list_ld: Regex,
        (seen, empty, named): (usize, &[Option<usize>], usize),
    ) -> Self {
        Self {
            html,
            seen: vec![0; seen],
            empty: vec![0; empty.len()],
            empty_holding: empty.to_vec(),
            named: vec![0; named],
            product_ld: Some(product_ld),
            item_list_ld: Some(item_list_ld),
            window: true,
            ..Self::default()
        }
    }

    pub(crate) fn source(&mut self, chunk: &[u8]) {
        if self.ended {
            return;
        }
        let room = SOURCE_BYTES.saturating_sub(self.source.len());
        self.source
            .extend_from_slice(&chunk[..chunk.len().min(room)]);
    }

    // ---- elements ---------------------------------------------------------

    pub(crate) fn script_src(&mut self, src: &str) {
        if self.window {
            push_item(
                &mut self.script_srcs,
                bounds::SCRIPT_ADDRESSES,
                address(src),
            );
        }
    }

    pub(crate) fn frame_src(&mut self, src: &str) {
        if self.window {
            push_item(&mut self.frame_srcs, bounds::ADDRESSES, address(src));
        }
    }

    pub(crate) fn form_action(&mut self, action: &str) {
        if self.window {
            push_item(&mut self.form_actions, bounds::ADDRESSES, address(action));
        }
    }

    pub(crate) fn meta_refresh(&mut self, content: &str) {
        if self.window {
            push_item(
                &mut self.meta_refreshes,
                bounds::META_REFRESHES,
                address(content),
            );
        }
    }

    pub(crate) fn id(&mut self, id: &str) {
        if self.window && !self.ids.full() {
            self.ids.add(decode_attribute(id).trim());
        }
    }

    pub(crate) fn wants_names(&self) -> bool {
        self.window && !self.shown_names.full()
    }

    pub(crate) fn shown_name(&mut self, name: &str) {
        self.shown_names.add(&decode_attribute(name));
    }

    // ---- text -------------------------------------------------------------

    /// Text a reader is shown, as it streams.
    pub(crate) fn shown(&mut self, text: &str, last: bool) {
        let characters = self.characters(text, last);
        self.shown_text += characters;
        if self.keeps_listed {
            if self.shown_kept.len() + text.len() < LISTED_KEPT {
                self.shown_kept.push_str(text);
                if last {
                    self.shown_kept.push(' ');
                }
            } else {
                self.listed_over = true;
            }
        }
        if self.svg_depth > 0 {
            self.drawing_text += characters;
        } else {
            if self.main_depth > 0 {
                self.main_shown_text += characters;
            }
            if self.frame_depth == 0 {
                self.unframed_shown_text += characters;
            }
        }
        if !self.window {
            self.node.clear();
            return;
        }
        if let Some(heading) = &mut self.heading {
            push_bounded(&mut heading.text, text, NODE_BYTES);
        }
        if self.text_chars < bounds::TEXT_CHARS || self.texts.len() < bounds::TEXTS {
            push_bounded(&mut self.node, text, NODE_BYTES);
        }
        if last {
            self.end_node();
        }
    }

    /// Text the markup hides, as it streams.
    pub(crate) fn hidden(&mut self, text: &str, last: bool) {
        if self.parked_depth > 0 || self.main_depth > 0 {
            let characters = self.characters(text, last);
            if self.parked_depth > 0 {
                self.parked_text += characters;
            }
            if self.main_depth > 0 {
                self.main_hidden_text += characters;
            }
        }
        if last {
            self.end_node();
        }
    }

    /// How many elements have been seen of those the `empty` counts of `empty` (one bit each) are
    /// to hold.
    pub(crate) fn held(&self, empty: u32) -> u64 {
        let mut left = empty;
        let mut held = 0;
        while left != 0 {
            if let Some(seen) = self.empty_holding[left.trailing_zeros() as usize] {
                held += self.seen[seen];
            }
            left &= left - 1;
        }
        held
    }

    /// A rule reads `listed_unshown`.
    pub(crate) fn keep_listed(&mut self) {
        self.keeps_listed = true;
    }

    /// A rule reads `data_lists_ids`: JSON data is matched for `pattern`.
    pub(crate) fn look_for_id_lists(&mut self, pattern: Regex) {
        self.id_list = Some(pattern);
    }

    /// Whether JSON data is still to be matched for a list of ids.
    pub(crate) fn wants_data(&self) -> bool {
        self.id_list.is_some() && !self.data_lists_ids
    }

    /// Of the lists of the JSON-LD kept.
    pub(crate) fn listed(&self) -> (u64, u64) {
        if !self.declares_item_list || self.ld_kept.is_empty() {
            return (0, 0);
        }
        if self.listed_over {
            return (u64::MAX, 0);
        }
        let kept = (self.ld_kept.len(), self.shown_kept.len());
        if let Some(read) = self.listed.get()
            && read.kept == kept
        {
            return read.names;
        }
        let shown = decode(&self.shown_kept);
        let lists = crate::judge::page::listed::listed_names(&self.ld_kept, &shown);
        let unshown = lists.iter().filter(|(unshown, _)| *unshown > 0);
        let listed = (
            unshown
                .clone()
                .map(|(unshown, _)| *unshown)
                .max()
                .unwrap_or(0) as u64,
            unshown.map(|(_, held)| *held).min().unwrap_or(0) as u64,
        );
        self.listed.set(Some(Listed {
            kept,
            names: listed,
        }));
        listed
    }

    /// The characters of a piece of the text node being read, the white space around the node left
    /// out.
    fn characters(&mut self, text: &str, last: bool) -> u64 {
        let mut characters = 0;
        // Most text is ASCII with no character reference: counted by its ends, not a character at a
        // time.
        let bytes = text.as_bytes();
        let plain = self.reference == 0 && text.is_ascii() && !bytes.contains(&b'&');
        if plain {
            let space = |b: &u8| matches!(*b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
            let before = bytes.iter().take_while(|b| space(b)).count() as u64;
            let length = bytes.len() as u64;
            if before == length {
                if self.in_text {
                    self.spaces += length;
                }
            } else {
                let after = bytes.iter().rev().take_while(|b| space(b)).count() as u64;
                if self.in_text {
                    characters += self.spaces + before;
                }
                characters += length - before - after;
                self.spaces = after;
                self.in_text = true;
            }
        }
        for ch in text.chars().filter(|_| !plain) {
            if self.reference > 0 {
                let goes_on = ch.is_ascii_alphanumeric() || ch == '#';
                if ch == ';' || (goes_on && self.reference < REFERENCE_CHARS) {
                    self.reference = if ch == ';' { 0 } else { self.reference + 1 };
                    continue;
                }
                self.reference = 0;
            }
            if ch == '&' {
                self.reference = 1;
            }
            if !ch.is_whitespace() {
                characters += self.spaces + ch.len_utf16() as u64;
                self.spaces = 0;
                self.in_text = true;
            } else if self.in_text {
                self.spaces += ch.len_utf16() as u64;
            }
        }
        if last {
            self.in_text = false;
            self.spaces = 0;
            self.reference = 0;
        }
        characters
    }

    /// The end of a text node that was not all shown.
    pub(crate) fn end_node(&mut self) {
        if self.node.is_empty() {
            return;
        }
        let node = std::mem::take(&mut self.node);
        let decoded = decode(&node);
        if self.text_chars < bounds::TEXT_CHARS {
            let piece = squeeze(&decoded, bounds::TEXT_CHARS - self.text_chars);
            if !piece.is_empty() {
                if !self.text.is_empty() {
                    self.text.push(' ');
                    self.text_chars += 1;
                }
                self.text_chars += piece.chars().count();
                self.text.push_str(&piece);
            }
        }
        if self.texts.len() < bounds::TEXTS {
            push_item(
                &mut self.texts,
                bounds::TEXTS,
                squeeze(&decoded, bounds::ITEM_CHARS),
            );
        }
    }

    /// Text inside a paragraph, shown or not.
    pub(crate) fn paragraph_text(&mut self, text: &str) {
        let Some(p) = &mut self.paragraph else {
            return;
        };
        if p.counted {
            return;
        }
        for ch in text.chars() {
            if ch.is_whitespace() {
                if p.chars > 0 {
                    p.chars += 1;
                    p.trailing += 1;
                }
            } else {
                p.chars += 1;
                p.trailing = 0;
            }
        }
        if p.chars - p.trailing >= 200 {
            p.counted = true;
            self.prose_paragraphs += 1;
        }
    }

    pub(crate) fn title_text(&mut self, text: &str) {
        if let Some(title) = &mut self.title_open {
            push_bounded(title, text, bounds::TITLE_CHARS * 4);
        }
    }

    pub(crate) fn end_title(&mut self) {
        if let Some(raw) = self.title_open.take()
            && self.title.is_none()
        {
            let title = squeeze(&decode(&raw), bounds::TITLE_CHARS);
            if self.window {
                push_item(&mut self.top_headings, bounds::HEADINGS + 1, title.clone());
                push_item(
                    &mut self.error_headings,
                    2 * bounds::HEADINGS,
                    title.clone(),
                );
            }
            self.title = Some(title);
        }
    }

    pub(crate) fn end_heading(&mut self) {
        let Some(heading) = self.heading.take() else {
            return;
        };
        if !self.window {
            return;
        }
        let text = squeeze(&decode(&heading.text), bounds::ITEM_CHARS);
        if text.is_empty() {
            return;
        }
        let errors = 2 * bounds::HEADINGS;
        if heading.level == 1 {
            push_item(&mut self.top_headings, bounds::HEADINGS + 1, text.clone());
            push_item(&mut self.error_headings, errors, text.clone());
        }
        if heading.level <= 3 && !self.first_heading {
            self.first_heading = true;
            push_item(&mut self.error_headings, errors, text.clone());
        }
        if heading.level == 2 && self.error_depth > 0 {
            push_item(&mut self.error_headings, errors, text.clone());
        }
        push_item(&mut self.headings, bounds::HEADINGS, text);
    }

    /// Bytes of a script, of a style sheet or of a tag beyond its start: neither the window nor the
    /// inspection's bound counts them.
    pub(crate) fn raw(&mut self, bytes: usize) {
        self.all_raw_bytes += bytes;
        if self.window {
            self.raw_bytes += bytes;
        }
    }

    pub(crate) fn script_text(&mut self, text: &str) {
        let Some(script) = &mut self.script else {
            return;
        };
        if script.runs && !script.counted && text.chars().any(|ch| !ch.is_whitespace()) {
            script.counted = true;
            self.scripts += 1;
        }
        if let Some(keep) = &mut script.keep {
            push_bounded(keep, text, bounds::INLINE_SCRIPT_BYTES);
        }
        if let Some(ld) = &mut script.ld {
            ld.push_str(text);
            // Kept whole while it may be a list to read.
            if ld.len()
                > if self.keeps_listed {
                    LISTED_KEPT
                } else {
                    LD_PIECE
                }
            {
                let says =
                    |pattern: &Option<Regex>| pattern.as_ref().is_some_and(|p| p.is_match(ld));
                self.declares_product |= says(&self.product_ld);
                self.declares_item_list |= says(&self.item_list_ld);
                if self.declares_product && self.declares_item_list {
                    script.ld = None;
                } else {
                    let mut keep_from = ld.len() - LD_OVERLAP;
                    while !ld.is_char_boundary(keep_from) {
                        keep_from -= 1;
                    }
                    // Cut short, it is no list to read: taken to list names the page does not show.
                    self.listed_over |= self.keeps_listed;
                    ld.drain(..keep_from);
                }
            }
        }
        if let Some(data) = &mut script.data {
            data.push_str(text);
            if data.len() > LD_PIECE {
                if self.id_list.as_ref().is_some_and(|p| p.is_match(data)) {
                    self.data_lists_ids = true;
                    script.data = None;
                } else {
                    let mut keep_from = data.len() - LD_OVERLAP;
                    while !data.is_char_boundary(keep_from) {
                        keep_from -= 1;
                    }
                    data.drain(..keep_from);
                }
            }
        }
    }

    pub(crate) fn end_script(&mut self) {
        let Some(script) = self.script.take() else {
            return;
        };
        if let Some(code) = script.keep
            && !code.trim().is_empty()
        {
            push_item(&mut self.inline_scripts, bounds::INLINE_SCRIPTS, code);
        }
        if let Some(ld) = script.ld {
            let says = |pattern: &Option<Regex>| pattern.as_ref().is_some_and(|p| p.is_match(&ld));
            self.declares_product |= says(&self.product_ld);
            let lists = says(&self.item_list_ld);
            self.declares_item_list |= lists;
            if lists && self.keeps_listed {
                let kept: usize = self.ld_kept.iter().map(String::len).sum();
                if kept + ld.len() < LISTED_KEPT {
                    self.ld_kept.push(ld);
                } else {
                    self.listed_over = true;
                }
            }
        }
        if let Some(data) = script.data
            && self.id_list.as_ref().is_some_and(|p| p.is_match(&data))
        {
            self.data_lists_ids = true;
        }
    }

    pub(crate) fn noscript_text(&mut self, text: &str) {
        if let Some(held) = &mut self.noscript {
            push_bounded(held, text, bounds::NOSCRIPT_BYTES);
        }
    }

    pub(crate) fn end_noscript(&mut self) {
        if let Some(held) = self.noscript.take() {
            let says = squeeze(&decode(&text_of_markup(&held)), bounds::NOSCRIPT_BYTES);
            push_item(&mut self.noscripts, bounds::NOSCRIPTS, says);
        }
    }

    pub(crate) fn wants_inline_script(&self) -> bool {
        self.window && self.inline_scripts.len() < bounds::INLINE_SCRIPTS
    }

    /// A `noscript` is read anywhere in the document, the window closed or not.
    pub(crate) fn wants_noscript(&self) -> bool {
        self.noscript.is_none() && self.noscripts.len() < bounds::NOSCRIPTS
    }

    /// The window closes: what is open in it is taken as it stands.
    pub(crate) fn close_window(&mut self) {
        self.end_node();
        self.end_title();
        self.end_heading();
        if let Some(script) = &mut self.script
            && let Some(code) = script.keep.take()
            && !code.trim().is_empty()
        {
            push_item(&mut self.inline_scripts, bounds::INLINE_SCRIPTS, code);
        }
        self.window = false;
    }

    /// The document is done.
    pub(crate) fn end(&mut self) {
        if self.window {
            self.close_window();
        }
        self.end_script();
        self.end_noscript();
        self.ended = true;
    }

    // ---- reading ----------------------------------------------------------

    /// A fact's value and whether it is final.
    pub(crate) fn value(&self, fact: Fact) -> (Value<'_>, bool) {
        fn list(items: &[String], max: usize, closed: bool) -> (Value<'_>, bool) {
            (Value::List(items), closed || items.len() >= max)
        }

        let closed = !self.window || self.ended;
        let list = |items, max| list(items, max, closed);
        let number = |n: u64| (Value::Number(n), self.ended);
        match fact {
            Fact::ShownText => number(self.shown_text),
            Fact::MainShownText => number(self.main_shown_text),
            Fact::UnframedShownText => number(self.unframed_shown_text),
            Fact::ParkedText => number(self.parked_text),
            Fact::MainHiddenText => number(self.main_hidden_text),
            Fact::MainDrawn => number(self.main_drawn),
            // Read by their own measure once the document is whole (`listed`).
            Fact::ListedUnshown | Fact::ListedShown => (Value::Number(0), false),
            Fact::Scripts => number(self.scripts),
            Fact::Drawn => number(self.drawn),
            Fact::Fields => number(self.fields),
            Fact::ProseParagraphs => number(self.prose_paragraphs),
            Fact::Forms => number(self.forms),
            Fact::MostDataKeys => number(self.most_data_keys),
            Fact::HasH1 => (Value::Flag(self.has_h1), self.ended),
            Fact::DeclaresProduct => (Value::Flag(self.declares_product), self.ended),
            Fact::DeclaresItemList => (Value::Flag(self.declares_item_list), self.ended),
            Fact::DataListsIds => (Value::Flag(self.data_lists_ids), self.ended),
            Fact::Source => (
                Value::Bytes(&self.source),
                self.ended || self.source.len() >= SOURCE_BYTES,
            ),
            Fact::Title => (
                Value::Text(self.title.as_deref().unwrap_or("")),
                closed || self.title.is_some(),
            ),
            Fact::Text => (
                Value::Text(&self.text),
                closed || self.text_chars >= bounds::TEXT_CHARS,
            ),
            Fact::FirstText => (
                Value::Text(self.texts.first().map_or("", String::as_str)),
                closed || !self.texts.is_empty(),
            ),
            Fact::FirstTexts => {
                let n = self.texts.len().min(bounds::FIRST_TEXTS);
                list(&self.texts[..n], bounds::FIRST_TEXTS)
            }
            Fact::Texts => list(&self.texts, bounds::TEXTS),
            Fact::Headings => list(&self.headings, bounds::HEADINGS),
            Fact::TopHeadings => list(&self.top_headings, bounds::HEADINGS + 1),
            Fact::ErrorHeadings => list(&self.error_headings, 2 * bounds::HEADINGS),
            Fact::Ids => list(&self.ids.items, bounds::NAMES),
            Fact::ShownNames => list(&self.shown_names.items, bounds::NAMES),
            Fact::FormActions => list(&self.form_actions, bounds::ADDRESSES),
            Fact::FrameSrcs => list(&self.frame_srcs, bounds::ADDRESSES),
            Fact::ScriptSrcs => list(&self.script_srcs, bounds::SCRIPT_ADDRESSES),
            Fact::InlineScripts => list(&self.inline_scripts, bounds::INLINE_SCRIPTS),
            Fact::MetaRefreshes => list(&self.meta_refreshes, bounds::META_REFRESHES),
            // Of the whole document, not of the window.
            Fact::Noscripts => (
                Value::List(&self.noscripts),
                self.ended || self.noscripts.len() >= bounds::NOSCRIPTS,
            ),
            // Measured of a live page, never read from the document.
            Fact::OwnDataRefused | Fact::LoadersBroughtBack => (Value::Number(0), true),
            Fact::FrameUrls => (Value::List(&[]), true),
        }
    }
}

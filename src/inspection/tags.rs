//! Tags via lofty: common tags, every raw tag item, and MP3 bitrate mode.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use lofty::file::{FileType, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagType};

use super::MAX_TAG_CHARS;
use crate::model::Problem;

#[derive(Default)]
pub struct TagRead {
    pub common: BTreeMap<String, String>,
    pub raw: BTreeMap<String, Vec<String>>,
    pub bitrate_mode: Option<String>,
    pub problems: Vec<Problem>,
}

/// Common tag name -> lofty keys to try in order, and an optional "total" key that turns
/// "3" into "3/12" (lofty splits track and disc numbers from their totals).
const COMMON: &[(&str, &[ItemKey], Option<ItemKey>)] = &[
    ("title", &[ItemKey::TrackTitle], None),
    ("artist", &[ItemKey::TrackArtist], None),
    ("album", &[ItemKey::AlbumTitle], None),
    ("albumartist", &[ItemKey::AlbumArtist], None),
    ("genre", &[ItemKey::Genre], None),
    ("date", &[ItemKey::RecordingDate, ItemKey::Year], None),
    (
        "tracknumber",
        &[ItemKey::TrackNumber],
        Some(ItemKey::TrackTotal),
    ),
    (
        "discnumber",
        &[ItemKey::DiscNumber],
        Some(ItemKey::DiscTotal),
    ),
    ("composer", &[ItemKey::Composer], None),
    ("conductor", &[ItemKey::Conductor], None),
    ("organization", &[ItemKey::Label, ItemKey::Publisher], None),
    ("copyright", &[ItemKey::CopyrightMessage], None),
];

/// Bound memory on malformed or hostile tags; counts characters, not bytes.
pub fn bounded(text: &str) -> String {
    text.chars().take(MAX_TAG_CHARS).collect()
}

fn first_value(tags: &[Tag], keys: &[ItemKey]) -> Option<String> {
    tags.iter().find_map(|tag| {
        keys.iter().find_map(|key| {
            // lofty already splits multi-value items (APEv2 stores them NUL-separated).
            let joined: Vec<String> = tag.get_strings(*key).map(bounded).collect();
            (!joined.is_empty()).then(|| joined.join("; "))
        })
    })
}

fn common(tags: &[Tag]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (name, keys, total_key) in COMMON {
        let Some(mut value) = first_value(tags, keys) else {
            continue;
        };
        if let Some(total) = total_key.and_then(|k| first_value(tags, &[k])) {
            value = format!("{value}/{total}");
        }
        out.insert((*name).to_owned(), value);
    }
    out
}

fn picture_key(tag_type: TagType) -> &'static str {
    match tag_type {
        TagType::Id3v2 => "APIC",
        TagType::Mp4Ilst => "covr",
        TagType::VorbisComments => "METADATA_BLOCK_PICTURE",
        TagType::Ape => "Cover Art",
        _ => "PICTURE",
    }
}

/// Every item under its format's own key name ("TIT2", "Title", "©nam"...).
fn raw(tags: &[Tag]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for tag in tags {
        for item in tag.items() {
            // lofty's generic view keeps only keys it can map; custom frames are dropped.
            let key = item.key();
            let key = key
                .map_key(tag.tag_type())
                .map_or_else(|| format!("{key:?}"), str::to_owned);
            let entry = out.entry(key).or_default();
            match item.value() {
                ItemValue::Text(text) | ItemValue::Locator(text) => entry.push(bounded(text)),
                ItemValue::Binary(data) => entry.push(format!("<binary, {} bytes>", data.len())),
            }
        }
        for picture in tag.pictures() {
            let entry = out
                .entry(picture_key(tag.tag_type()).to_owned())
                .or_default();
            entry.push(format!("<binary, {} bytes>", picture.data().len()));
        }
    }
    out
}

/// MP3 bitrate mode from the first frame's LAME/Xing header: "Info" means CBR, "Xing" or
/// "VBRI" means VBR; no header means unknown. lofty doesn't expose this.
fn mp3_bitrate_mode(path: &Path) -> Option<String> {
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(256 * 1024)
        .read_to_end(&mut head)
        .ok()?;
    let mut start = 0;
    if head.starts_with(b"ID3") && head.len() >= 10 {
        let size = head[6..10]
            .iter()
            .fold(0usize, |acc, b| (acc << 7) | usize::from(b & 0x7F));
        let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
        start = 10 + size + footer;
    }
    let sync = (start..head.len().saturating_sub(1))
        .find(|&i| head[i] == 0xFF && head[i + 1] & 0xE0 == 0xE0)?;
    let frame = &head[sync..head.len().min(sync + 200)];
    let has = |needle: &[u8]| frame.windows(needle.len()).any(|w| w == needle);
    if has(b"Info") {
        Some("CBR".into())
    } else if has(b"Xing") || has(b"VBRI") {
        Some("VBR".into())
    } else {
        None
    }
}

/// The format comes from the file's content, never its extension: lofty's read_from_path
/// guesses from the extension, which fails on an MP3 named .flac.
fn parse(path: &Path) -> Result<TaggedFile, String> {
    Probe::open(path)
        .and_then(|probe| probe.guess_file_type().map_err(Into::into))
        .and_then(Probe::read)
        .map_err(|e| e.to_string())
}

pub fn read_tags(path: &Path) -> TagRead {
    let file = match parse(path) {
        Ok(file) => file,
        Err(detail) => {
            return TagRead {
                problems: vec![
                    Problem::new("inspect", "Tags could not be parsed").with_detail(detail),
                ],
                ..TagRead::default()
            };
        }
    };
    let tags = file.tags();
    TagRead {
        common: common(tags),
        raw: raw(tags),
        bitrate_mode: (file.file_type() == FileType::Mpeg)
            .then(|| mp3_bitrate_mode(path))
            .flatten(),
        problems: Vec::new(),
    }
}

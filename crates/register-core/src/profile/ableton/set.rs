//! Reading Live Sets: gzip-compressed XML whose layout Ableton does not document. What is read
//! here was taken from sets saved by Live 8 to 12.

use std::collections::BTreeSet;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

use flate2::read::GzDecoder;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::Serialize;

/// Typical sets decompress to 5–20 MB. A larger limit only costs time on hostile input, which
/// is read as a stream and never held in memory.
const MAX_XML_BYTES: u64 = 512 << 20;
/// Sets nest a few dozen elements deep, more with racks inside racks. Every open element is
/// kept until it closes, so a hostile set nesting millions deep would take gigabytes.
const MAX_DEPTH: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct LiveVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl LiveVersion {
    /// From the root element's `Creator`, such as "Ableton Live 11.3.13" or
    /// "Ableton Live 12.0b16". `MinorVersion` holds a file format version, not Live's.
    fn from_creator(creator: &str) -> Option<Self> {
        let number = creator.trim().strip_prefix("Ableton Live")?.trim_start();
        let mut parts = number.split('.').map(|part| {
            let digits = part
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(part.len());
            part[..digits].parse().ok()
        });
        let major = parts.next().flatten()?;
        let mut next = || parts.next().flatten().unwrap_or(0);
        Some(Self {
            major,
            minor: next(),
            patch: next(),
        })
    }
}

impl fmt::Display for LiveVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One sample a set uses, as far as the set says.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SampleRef {
    /// `/`-separated, relative to the Live project folder, may start with `..`.
    pub relative: Option<String>,
    /// As written on the machine that saved the set; may be from another operating system.
    pub absolute: Option<String>,
    /// The Live Pack or library the sample belongs to.
    pub pack: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Location {
    InProject,
    Outside,
    Missing,
}

impl SampleRef {
    /// `live_project` is the project-relative folder Live resolves relative paths against;
    /// `in_project` holds the paths that will be published from `folder`.
    pub fn locate(
        &self,
        folder: &Path,
        live_project: &str,
        in_project: &BTreeSet<&str>,
    ) -> Location {
        if let Some(relative) = &self.relative
            && join_inside(live_project, relative).is_some_and(|p| in_project.contains(p.as_str()))
        {
            return Location::InProject;
        }
        let absolute = self.absolute.as_deref().map(Path::new);
        if let Some(inside) = absolute.and_then(|a| a.strip_prefix(folder).ok()) {
            let inside: Vec<_> = inside.iter().map(|c| c.to_string_lossy()).collect();
            return if in_project.contains(inside.join("/").as_str()) {
                Location::InProject
            } else {
                Location::Missing
            };
        }
        let network = self.absolute.as_deref().is_some_and(is_network_path);
        let exists = absolute.is_some_and(|a| a.is_absolute() && !network && a.is_file());
        if network || exists || self.pack.is_some() {
            Location::Outside
        } else {
            Location::Missing
        }
    }

    pub fn display(&self) -> String {
        self.absolute
            .clone()
            .or_else(|| self.relative.clone())
            .unwrap_or_default()
    }
}

/// `\\host\share\…`, or with `/`. On Windows, asking whether such a file exists connects to that
/// host and offers it the user's network login, and sets come from other members.
fn is_network_path(path: &str) -> bool {
    path.starts_with(r"\\") || path.starts_with("//")
}

/// `None` if `relative` leaves the project.
fn join_inside(base: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(parts.join("/"))
}

/// Reads only as far as the root element.
pub fn read_version(file: Box<dyn Read>) -> io::Result<Option<LiveVersion>> {
    let mut xml = xml_reader(file, MAX_XML_BYTES)?;
    let mut buf = Vec::new();
    loop {
        match xml.read_event_into(&mut buf).map_err(invalid)? {
            Event::Start(root) => return Ok(version(&root)),
            Event::Eof => return Ok(None),
            _ => buf.clear(),
        }
    }
}

/// Fails only when the file is not a readable set. References that make no sense are left
/// out.
pub fn read_samples(file: Box<dyn Read>) -> io::Result<BTreeSet<SampleRef>> {
    samples_with_limit(file, MAX_XML_BYTES)
}

fn samples_with_limit(file: Box<dyn Read>, limit: u64) -> io::Result<BTreeSet<SampleRef>> {
    let mut xml = xml_reader(file, limit)?;
    let mut samples = BTreeSet::new();
    let mut saw_root = false;
    let mut stack: Vec<String> = Vec::new();
    let mut current: Option<RefBuilder> = None;
    let mut buf = Vec::new();
    loop {
        match xml.read_event_into(&mut buf).map_err(invalid)? {
            Event::Start(element) => {
                if stack.len() == MAX_DEPTH {
                    return Err(io::Error::other("the set is nested too deeply to check"));
                }
                let name = element.name().as_ref().to_owned();
                if stack.is_empty() {
                    if saw_root || name != "Ableton" {
                        return Err(not_a_set());
                    }
                    saw_root = true;
                }
                if let Some(builder) = &mut current {
                    builder.start(&stack, &name, &element);
                } else if name == "FileRef" && holds_sample(&stack) {
                    current = Some(RefBuilder::new(stack.len() + 1));
                }
                stack.push(name);
            }
            Event::End(_) => {
                stack.pop();
                if current.as_ref().is_some_and(|b| b.depth > stack.len()) {
                    samples.extend(current.take().and_then(RefBuilder::finish));
                }
            }
            Event::Eof if !saw_root || !stack.is_empty() => return Err(not_a_set()),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(samples)
}

/// Whether a `FileRef` inside `parents` points at audio: clips, Simpler and Sampler zones and
/// Live 12 devices hold it in a `SampleRef`; Max for Live file drops in a second `FileRef`.
/// Presets, Max devices and the sources of processed samples are not samples.
fn holds_sample(parents: &[String]) -> bool {
    match parents {
        [.., p] if p == "SampleRef" => true,
        [.., g, p] => g == "MxDFullFileDrop" && p == "FileRef",
        _ => false,
    }
}

/// Collects the parts of one `FileRef` element.
///
/// Live 11 and later: `RelativePathType`, `RelativePath Value="Samples/x.wav"`,
/// `Path Value="/abs/x.wav"`, `LivePackName`. Live 10 and earlier: `HasRelativePath`,
/// `RelativePathType`, `RelativePath` with one `RelativePathElement Dir` per folder (an empty
/// one for the parent folder), `Name`, `SearchHint/PathHint` with the absolute folders.
#[derive(Default)]
struct RefBuilder {
    /// Length of the element stack inside this `FileRef`.
    depth: usize,
    relative_type: Option<String>,
    has_relative: Option<bool>,
    relative: Option<String>,
    relative_dirs: Vec<String>,
    name: Option<String>,
    path: Option<String>,
    hint_dirs: Vec<String>,
    pack: Option<String>,
}

/// `RelativePathType` values seen in sets. Others are libraries (2 and 6 are the User Library),
/// whose relative paths do not start at the project.
const EXTERNAL: &str = "1";
const PROJECT: &str = "3";
const PACK: &str = "5";
/// Inside the Live application; every installation of that Live version has it.
const BUILT_IN: &str = "7";

impl RefBuilder {
    fn new(depth: usize) -> Self {
        Self {
            depth,
            ..Self::default()
        }
    }

    /// `stack` ends with the elements between the `FileRef` and `element`.
    fn start(&mut self, stack: &[String], name: &str, element: &BytesStart<'_>) {
        let value = || attribute(element, "Value");
        match (&stack[self.depth..], name) {
            ([], "RelativePathType") => self.relative_type = value(),
            ([], "HasRelativePath") => self.has_relative = value().map(|v| v == "true"),
            ([], "RelativePath") => self.relative = value(),
            ([], "Name") => self.name = value(),
            ([], "Path") => self.path = value(),
            ([], "LivePackName") => self.pack = value(),
            ([p], "RelativePathElement") if p == "RelativePath" => {
                self.relative_dirs.extend(attribute(element, "Dir"));
            }
            ([s, p], "RelativePathElement") if s == "SearchHint" && p == "PathHint" => {
                self.hint_dirs.extend(attribute(element, "Dir"));
            }
            _ => {}
        }
    }

    fn finish(self) -> Option<SampleRef> {
        let kind = self.relative_type.as_deref();
        if kind == Some(BUILT_IN) {
            return None;
        }
        let name = self.name.filter(|n| !n.is_empty());
        let relative_to_project = match kind {
            Some(kind) => kind == PROJECT || kind == EXTERNAL,
            None => self.has_relative == Some(true),
        };
        let relative = self.relative.filter(|r| !r.is_empty()).or_else(|| {
            let name = name.as_ref()?;
            let mut parts: Vec<&str> = self
                .relative_dirs
                .iter()
                .map(|d| if d.is_empty() { ".." } else { d })
                .collect();
            parts.push(name);
            Some(parts.join("/"))
        });
        let absolute = self.path.filter(|p| !p.is_empty()).or_else(|| {
            let name = name.as_ref()?;
            (!self.hint_dirs.is_empty()).then(|| format!("/{}/{name}", self.hint_dirs.join("/")))
        });
        let sample = SampleRef {
            relative: relative.filter(|_| relative_to_project),
            absolute,
            pack: self.pack.filter(|p| !p.is_empty() && kind == Some(PACK)),
        };
        (sample.relative.is_some() || sample.absolute.is_some()).then_some(sample)
    }
}

fn version(root: &BytesStart<'_>) -> Option<LiveVersion> {
    attribute(root, "Creator").and_then(|c| LiveVersion::from_creator(&c))
}

/// Live writes sets gzip-compressed; plain XML is read as well.
fn xml_reader(file: Box<dyn Read>, limit: u64) -> io::Result<Reader<Box<dyn BufRead>>> {
    let mut file = BufReader::new(file);
    let xml: Box<dyn Read> = if file.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        Box::new(GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let limited = Limited {
        inner: xml,
        remaining: limit,
    };
    let mut reader = Reader::from_reader(Box::new(BufReader::new(limited)) as Box<dyn BufRead>);
    reader.config_mut().expand_empty_elements = true;
    Ok(reader)
}

/// Fails instead of ending early, so a cut-off set is reported rather than half-checked.
struct Limited {
    inner: Box<dyn Read>,
    remaining: u64,
}

impl Read for Limited {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.remaining = self
            .remaining
            .checked_sub(n as u64)
            .ok_or_else(|| io::Error::other("the set is too large to check"))?;
        Ok(n)
    }
}

fn attribute(element: &BytesStart<'_>, name: &str) -> Option<String> {
    let attribute = element.try_get_attribute(name).ok()??;
    let value = attribute.normalized_value(XmlVersion::Implicit1_0).ok()?;
    Some(value.into_owned())
}

fn not_a_set() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "not a Live Set")
}

fn invalid(error: quick_xml::Error) -> io::Error {
    match error {
        quick_xml::Error::Io(e) => io::Error::new(e.kind(), e.to_string()),
        other => io::Error::new(io::ErrorKind::InvalidData, other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ableton::fixture::{gzip, live10_ref, live11_ref, set};

    fn samples(xml: &str) -> Vec<SampleRef> {
        read_samples(Box::new(io::Cursor::new(gzip(xml))))
            .unwrap()
            .into_iter()
            .collect()
    }

    fn sample(relative: Option<&str>, absolute: Option<&str>, pack: Option<&str>) -> SampleRef {
        SampleRef {
            relative: relative.map(Into::into),
            absolute: absolute.map(Into::into),
            pack: pack.map(Into::into),
        }
    }

    #[test]
    fn version_is_read_from_creator() {
        let version = |creator| LiveVersion::from_creator(creator);
        let v = |major, minor, patch| {
            Some(LiveVersion {
                major,
                minor,
                patch,
            })
        };

        assert_eq!(version("Ableton Live 11.3.13"), v(11, 3, 13));
        assert_eq!(version("Ableton Live 12.0b16"), v(12, 0, 0));
        assert_eq!(version("Ableton Live 9"), v(9, 0, 0));
        assert_eq!(version("Bitwig Studio 5.1"), None);
        assert_eq!(version("Ableton Live beta"), None);
    }

    #[test]
    fn live_11_sample_references_are_read_where_samples_live() {
        let xml = set(
            "Ableton Live 12.2.1",
            &format!(
                "<AudioClip><SampleRef>{clip}</SampleRef></AudioClip>
                 <MultiSamplePart><SampleRef>{pack}</SampleRef></MultiSamplePart>
                 <MxDFullFileDrop><FileRef>{dropped}</FileRef></MxDFullFileDrop>
                 <Value><SampleRef>{built_in}</SampleRef></Value>
                 <FilePresetRef>{preset}</FilePresetRef>
                 <SampleRef><SourceContext><OriginalFileRef>{original}</OriginalFileRef></SourceContext></SampleRef>",
                clip = live11_ref(3, "Samples/Imported/kick.wav", "/p/Samples/Imported/kick.wav", ""),
                pack = live11_ref(5, "Samples/pad.wav", "/lib/Pads/pad.wav", "Chop &amp; Swing"),
                dropped = live11_ref(1, "../../ir.aif", "/ir.aif", ""),
                built_in = live11_ref(7, "Hall.wav", "/Live.app/Builtin/Hall.wav", ""),
                preset = live11_ref(3, "Presets/bass.adv", "/p/Presets/bass.adv", ""),
                original = live11_ref(3, "Samples/old.wav", "/p/Samples/old.wav", ""),
            ),
        );

        assert_eq!(
            samples(&xml),
            [
                sample(None, Some("/lib/Pads/pad.wav"), Some("Chop & Swing")),
                sample(Some("../../ir.aif"), Some("/ir.aif"), None),
                sample(
                    Some("Samples/Imported/kick.wav"),
                    Some("/p/Samples/Imported/kick.wav"),
                    None
                ),
            ]
        );
    }

    #[test]
    fn live_10_sample_references_join_folder_elements() {
        let xml = set(
            "Ableton Live 10.1.7",
            &format!(
                "<AudioClip><SampleRef>{}</SampleRef></AudioClip>",
                live10_ref(
                    3,
                    &["", "Shared", "Drums"],
                    &["Users", "alex", "Shared", "Drums"],
                    "snare.wav"
                ),
            ),
        );

        assert_eq!(
            samples(&xml),
            [sample(
                Some("../Shared/Drums/snare.wav"),
                Some("/Users/alex/Shared/Drums/snare.wav"),
                None
            )]
        );
    }

    #[test]
    fn samples_on_network_shares_are_outside_without_being_looked_for() {
        let project = tempfile::tempdir().unwrap();
        let share = sample(None, Some(r"\\attacker.example\share\kick.wav"), None);

        let located = share.locate(project.path(), "", &BTreeSet::new());

        assert_eq!(located, Location::Outside);
    }

    #[test]
    fn odd_references_are_skipped_without_failing_the_set() {
        let xml = set(
            "Ableton Live 11.3.13",
            &format!(
                "<SampleRef><FileRef><RelativePathType Value=\"3\"/></FileRef></SampleRef>
                 <SampleRef><FileRef><Path/><RelativePath Value=\"\"/></FileRef></SampleRef>
                 <SampleRef>{}</SampleRef>",
                live11_ref(3, "Samples/kick.wav", "", ""),
            ),
        );

        assert_eq!(
            samples(&xml),
            [sample(Some("Samples/kick.wav"), None, None)]
        );
    }

    #[test]
    fn corrupt_truncated_and_oversized_sets_are_errors() {
        let xml = set("Ableton Live 12.2.1", &"<SampleRef/>".repeat(1000));
        let compressed = gzip(&xml);
        let read =
            |bytes: Vec<u8>, limit| samples_with_limit(Box::new(io::Cursor::new(bytes)), limit);

        assert!(read(compressed.clone(), MAX_XML_BYTES).is_ok());
        assert!(read(compressed[..compressed.len() / 2].to_vec(), MAX_XML_BYTES).is_err());
        assert!(read(b"\x1f\x8bnot gzip".to_vec(), MAX_XML_BYTES).is_err());
        assert!(read(b"<Ableton><Unclosed></Ableton>".to_vec(), MAX_XML_BYTES).is_err());
        assert!(read(compressed, 1024).is_err());
        let nested = "<a>".repeat(MAX_DEPTH) + &"</a>".repeat(MAX_DEPTH);
        let deep = gzip(&set("Ableton Live 12.2.1", &nested));
        assert!(read(deep, MAX_XML_BYTES).is_err());
    }
}

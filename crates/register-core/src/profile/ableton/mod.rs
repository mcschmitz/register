mod set;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::{Details, LiveSet, Opener, Profile, Summary, Warning};
use crate::model::{FileEntry, RelPath};
use set::{Location, read_samples, read_version};

pub use set::LiveVersion;

/// Ableton Live projects: a folder with an "Ableton Project Info" folder or a Live Set (`.als`)
/// directly inside it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ableton;

const PROJECT_INFO: &str = "Ableton Project Info";

impl Profile for Ableton {
    fn id(&self) -> &'static str {
        "ableton-live"
    }

    fn detects(&self, folder: &Path) -> bool {
        let Ok(entries) = fs::read_dir(folder) else {
            return false;
        };
        entries.flatten().any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let is_folder = entry.file_type().is_ok_and(|t| t.is_dir());
            if is_folder {
                name.eq_ignore_ascii_case(PROJECT_INFO)
            } else {
                is_set(&name)
            }
        })
    }

    fn detects_files(&self, files: &[FileEntry]) -> bool {
        files
            .iter()
            .any(|file| match file.path.as_str().split_once('/') {
                Some((folder, _)) => folder.eq_ignore_ascii_case(PROJECT_INFO),
                None => is_set(file.path.as_str()),
            })
    }

    /// Only what Live recreates on its own. "Ableton Project Info", frozen tracks and
    /// everything under "Samples" stay: Live reports missing media without them.
    fn ignore_patterns(&self) -> &'static [&'static str] {
        &[
            // Analysis files: Live recreates them next to the sample. A default clip saved
            // with the Clip View's Save button lives only here and is lost for others.
            "*.asd",
            // Live's automatic backups of a set: "<name> [<timestamp>].als" in "Backup".
            // Other files in a folder called Backup may be the user's own and are kept.
            "**/Backup/* \\[*\\].als",
        ]
    }

    fn check(&self, folder: &Path, files: &[FileEntry]) -> Vec<Warning> {
        let in_project: BTreeSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
        let open = super::open_in(folder);
        let mut warnings = BTreeSet::new();
        for set in files.iter().map(|f| &f.path).filter(|p| is_set(p.as_str())) {
            let samples = match open(set).and_then(read_samples) {
                Ok(samples) => samples,
                Err(e) => {
                    warnings.insert(Warning::SetUnreadable {
                        set: set.clone(),
                        reason: e.to_string(),
                    });
                    continue;
                }
            };
            let live_project = live_project(set, &in_project);
            for sample in samples {
                let warning = match sample.locate(folder, live_project, &in_project) {
                    Location::InProject => continue,
                    Location::Outside => Warning::SampleOutsideProject {
                        set: set.clone(),
                        sample: sample.display(),
                        pack: sample.pack.clone(),
                    },
                    Location::Missing => Warning::SampleMissing {
                        set: set.clone(),
                        sample: sample.display(),
                    },
                };
                warnings.insert(warning);
            }
        }
        warnings.into_iter().collect()
    }

    fn summarize(&self, files: &[FileEntry], open: Opener<'_>) -> Summary {
        let sets = files
            .iter()
            .filter(|f| is_set(f.path.as_str()))
            .map(|f| LiveSet {
                path: f.path.clone(),
                saved_with: open(&f.path).and_then(read_version).ok().flatten(),
            })
            .collect();
        Summary::new(files, Details::LiveSets(sets))
    }
}

fn is_set(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case("als"))
}

/// The folder Live treats as the set's project: the nearest one holding "Ableton Project Info",
/// else the set's own folder. A register project may contain several Live projects.
fn live_project<'a>(set: &'a RelPath, in_project: &BTreeSet<&str>) -> &'a str {
    let set = set.as_str();
    let own = set.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut folder = own;
    loop {
        let info = if folder.is_empty() {
            format!("{PROJECT_INFO}/")
        } else {
            format!("{folder}/{PROJECT_INFO}/")
        };
        let has_info = in_project
            .range(info.as_str()..)
            .next()
            .is_some_and(|p| p.starts_with(&info));
        if has_info {
            return folder;
        }
        match folder.rsplit_once('/') {
            Some((parent, _)) => folder = parent,
            None if !folder.is_empty() => folder = "",
            None => return own,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::fixture::{gzip, live11_ref, set};
    use super::*;
    use crate::model::ContentHash;
    use crate::profile::open_in;

    fn write(root: &Path, path: &str, content: &[u8]) -> PathBuf {
        let native = root.join(path);
        fs::create_dir_all(native.parent().unwrap()).unwrap();
        fs::write(&native, content).unwrap();
        native
    }

    fn entries(paths: &[&str]) -> Vec<FileEntry> {
        paths
            .iter()
            .map(|p| FileEntry {
                path: RelPath::new(p).unwrap(),
                size: 1,
                hash: ContentHash::of(p.as_bytes()),
            })
            .collect()
    }

    fn rel(path: &str) -> RelPath {
        RelPath::new(path).unwrap()
    }

    #[test]
    fn detects_project_info_or_a_set_at_the_top() {
        let with_info = tempfile::tempdir().unwrap();
        fs::create_dir(with_info.path().join("Ableton Project Info")).unwrap();
        let with_set = tempfile::tempdir().unwrap();
        write(with_set.path(), "Song.ALS", b"");
        let nested = tempfile::tempdir().unwrap();
        write(nested.path(), "Old/Song.als", b"");

        assert!(Ableton.detects(with_info.path()));
        assert!(Ableton.detects(with_set.path()));
        assert!(!Ableton.detects(nested.path()));
    }

    #[test]
    fn detects_project_info_or_a_set_at_the_top_from_file_paths() {
        assert!(Ableton.detects_files(&entries(&["ableton project info/Project8_1.cfg"])));
        assert!(Ableton.detects_files(&entries(&["Song.ALS"])));
        assert!(!Ableton.detects_files(&entries(&["Old/Song.als", "take.wav"])));
    }

    #[test]
    fn ignores_analysis_files_and_live_backups_only() {
        let rules = Ableton.ignore_rules();

        for ignored in [
            "Samples/Imported/kick.wav.asd",
            "Backup/Song [2026-12-01 101010].als",
            "Song Project/Backup/Song [2].als",
        ] {
            assert!(rules.is_ignored(ignored, false), "{ignored}");
        }
        for kept in [
            "Ableton Project Info/Project8_1.cfg",
            "Samples/Processed/Freeze/Freeze Bass [2026-12-01 101010].wav",
            "Backup/Song.als",
            "Samples/Backup/kick.wav",
            "Song [final].als",
        ] {
            assert!(!rules.is_ignored(kept, false), "{kept}");
        }
    }

    #[test]
    fn check_warns_about_samples_others_will_not_get() {
        let project = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let outside = write(elsewhere.path(), "vocal.wav", b"audio");
        let outside = outside.to_str().unwrap();
        let gone = elsewhere.path().join("gone.wav");
        let gone = gone.to_str().unwrap();
        let in_folder = project.path().join("Song Project/Samples/excluded.wav");
        let in_folder = in_folder.to_str().unwrap();
        let refs = [
            live11_ref(3, "Samples/kick.wav", "/old/machine/Samples/kick.wav", ""),
            live11_ref(1, "../../vocal.wav", outside, ""),
            live11_ref(1, "../../gone.wav", gone, ""),
            live11_ref(3, "Samples/excluded.wav", in_folder, ""),
            live11_ref(
                5,
                "Pads/pad.wav",
                "/not/installed/pad.wav",
                "Chop and Swing",
            ),
        ];
        let body: String = refs
            .iter()
            .map(|r| format!("<SampleRef>{r}</SampleRef>"))
            .collect();
        write(
            project.path(),
            "Song Project/Song.als",
            &gzip(&set("Ableton Live 12.2.1", &body)),
        );
        write(project.path(), "Song Project/Broken.als", b"not a set");
        let files = entries(&[
            "Song Project/Ableton Project Info/Project8_1.cfg",
            "Song Project/Broken.als",
            "Song Project/Samples/kick.wav",
            "Song Project/Song.als",
        ]);

        let warnings = Ableton.check(project.path(), &files);

        let song = rel("Song Project/Song.als");
        let broken = rel("Song Project/Broken.als");
        let mut expected = vec![
            Warning::SampleOutsideProject {
                set: song.clone(),
                sample: outside.to_owned(),
                pack: None,
            },
            Warning::SampleOutsideProject {
                set: song.clone(),
                sample: "/not/installed/pad.wav".to_owned(),
                pack: Some("Chop and Swing".to_owned()),
            },
            Warning::SampleMissing {
                set: song.clone(),
                sample: gone.to_owned(),
            },
            Warning::SampleMissing {
                set: song,
                sample: in_folder.to_owned(),
            },
            Warning::SetUnreadable {
                set: broken,
                reason: "not a Live Set".to_owned(),
            },
        ];
        expected.sort();
        assert_eq!(warnings, expected);
    }

    #[test]
    fn summary_lists_sets_with_the_live_version_they_were_saved_with() {
        let project = tempfile::tempdir().unwrap();
        write(
            project.path(),
            "Song.als",
            &gzip(&set("Ableton Live 11.3.13", "")),
        );
        write(project.path(), "Broken.als", b"");
        write(project.path(), "Samples/kick.wav", b"kick");
        let files = entries(&["Broken.als", "Samples/kick.wav", "Song.als"]);

        let summary = Ableton.summarize(&files, &open_in(project.path()));

        assert_eq!(
            summary.details,
            Details::LiveSets(vec![
                LiveSet {
                    path: rel("Broken.als"),
                    saved_with: None,
                },
                LiveSet {
                    path: rel("Song.als"),
                    saved_with: Some(LiveVersion {
                        major: 11,
                        minor: 3,
                        patch: 13,
                    }),
                },
            ])
        );
        assert_eq!(summary.files, 3);
    }
}

#[cfg(test)]
mod fixture {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    pub fn gzip(xml: &str) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(xml.as_bytes()).unwrap();
        encoder.finish().unwrap()
    }

    pub fn set(creator: &str, body: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <Ableton MajorVersion=\"5\" MinorVersion=\"12.0_12203\" Creator=\"{creator}\">\
             <LiveSet>{body}</LiveSet></Ableton>"
        )
    }

    pub fn live11_ref(kind: u8, relative: &str, path: &str, pack: &str) -> String {
        format!(
            "<FileRef><RelativePathType Value=\"{kind}\"/><RelativePath Value=\"{relative}\"/>\
             <Path Value=\"{path}\"/><Type Value=\"2\"/><LivePackName Value=\"{pack}\"/>\
             <LivePackId Value=\"\"/><OriginalFileSize Value=\"1\"/><OriginalCrc Value=\"1\"/></FileRef>"
        )
    }

    pub fn live10_ref(kind: u8, dirs: &[&str], hint: &[&str], name: &str) -> String {
        let elements = |dirs: &[&str]| {
            dirs.iter()
                .enumerate()
                .map(|(i, d)| format!("<RelativePathElement Id=\"{i}\" Dir=\"{d}\"/>"))
                .collect::<String>()
        };
        format!(
            "<FileRef><HasRelativePath Value=\"true\"/><RelativePathType Value=\"{kind}\"/>\
             <RelativePath>{}</RelativePath><Name Value=\"{name}\"/><Type Value=\"2\"/>\
             <Data>00AB</Data><RefersToFolder Value=\"false\"/>\
             <SearchHint><PathHint>{}</PathHint><FileSize Value=\"1\"/></SearchHint>\
             <LivePackName Value=\"\"/><LivePackId Value=\"\"/></FileRef>",
            elements(dirs),
            elements(hint)
        )
    }
}

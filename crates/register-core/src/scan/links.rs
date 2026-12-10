use std::fs;
use std::io;
use std::path::Path;

use crate::model::RelPath;

/// A folder on the way to a path is a symbolic link or, on Windows, a junction, so the path
/// leads somewhere else. `0` starts with the name of the folder the check started from, so for
/// a project folder it is the path from the register folder.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is a link to another place")]
pub struct LinkOnTheWay(pub String);

impl LinkOnTheWay {
    /// The link a refused file operation stopped at, if that is why it failed.
    pub fn in_error(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }
}

/// Fails with [`LinkOnTheWay`] when `folder` is a link. Run it right before working below
/// `folder`: a link that appears after it is followed.
pub(crate) fn refuse_link(folder: &Path) -> io::Result<()> {
    let shown = folder.file_name().unwrap_or_default().to_string_lossy();
    check(folder, &shown).map(drop)
}

/// Fails with [`LinkOnTheWay`] when `folder`, or a folder between it and `path`, is a link.
/// `path` itself may be one. Folders that do not exist yet are not links.
pub(crate) fn refuse_links(folder: &Path, path: &RelPath) -> io::Result<()> {
    let mut native = folder.to_path_buf();
    let mut shown = folder
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if !check(&native, &shown)? {
        return Ok(());
    }
    let mut components = path.components().peekable();
    while let Some(name) = components.next() {
        if components.peek().is_none() {
            break;
        }
        native.push(name);
        shown = format!("{shown}/{name}");
        if !check(&native, &shown)? {
            break;
        }
    }
    Ok(())
}

/// Whether `native` exists as a folder to look into.
fn check(native: &Path, shown: &str) -> io::Result<bool> {
    match fs::symlink_metadata(native) {
        Ok(metadata) if metadata.is_symlink() => {
            Err(io::Error::other(LinkOnTheWay(shown.to_owned())))
        }
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Makes `link` a symbolic link to the folder `original`; on Windows a junction, which needs
/// no special rights.
#[cfg(test)]
pub(crate) fn link_folder(original: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(original, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(original)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_folder_on_the_way_that_is_a_link_is_named() {
        let register = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let project = register.path().join("Song");
        fs::create_dir_all(project.join("Samples")).unwrap();
        link_folder(outside.path(), &project.join("Samples/Library"));
        link_folder(&project, &register.path().join("Linked song"));
        let named = |folder: &Path, path: &str| {
            let refused = refuse_links(folder, &RelPath::new(path).unwrap()).err()?;
            Some(LinkOnTheWay::in_error(&refused)?.0.clone())
        };

        assert_eq!(
            named(&project, "Samples/Library/Drums/kick.wav").as_deref(),
            Some("Song/Samples/Library")
        );
        assert_eq!(named(&project, "Samples/Library"), None);
        assert_eq!(named(&project, "Samples/New/kick.wav"), None);
        let linked_project = register.path().join("Linked song");
        assert_eq!(
            named(&linked_project, "Song.als").as_deref(),
            Some("Linked song")
        );
    }
}

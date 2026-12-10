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
    check(folder, &name_of(folder)).map(drop)
}

/// Fails with [`LinkOnTheWay`] when `folder`, or a folder between it and `path`, is a link.
/// `path` itself may be one. Folders that do not exist yet are not links.
pub(crate) fn refuse_links(folder: &Path, path: &RelPath) -> io::Result<()> {
    refuse_links_below(folder, &path.to_native(Path::new("")))
}

/// [`refuse_links`] for a path as the file system spells it, relative to `folder`.
pub(crate) fn refuse_links_below(folder: &Path, relative: &Path) -> io::Result<()> {
    let mut native = folder.to_path_buf();
    let mut shown = name_of(folder);
    if !check(&native, &shown)? {
        return Ok(());
    }
    let mut components = relative.iter().peekable();
    while let Some(name) = components.next() {
        if components.peek().is_none() {
            break;
        }
        native.push(name);
        shown = format!("{shown}/{}", name.to_string_lossy());
        if !check(&native, &shown)? {
            break;
        }
    }
    Ok(())
}

/// Opens `path` below `folder` for reading, refusing a link on the way as [`refuse_links`]
/// does and a link at `path` itself. The last refusal happens as the file is opened, so a file
/// swapped for a link meanwhile is not followed. On Windows a file that is another kind of
/// reparse point, such as a cloud placeholder or a deduplicated file, is opened a second time
/// without that protection, so that the system serves its content; a link put in its place
/// between the two opens is followed.
pub(crate) fn open_inside(folder: &Path, path: &RelPath) -> io::Result<fs::File> {
    open_below(folder, &path.to_native(Path::new("")))
}

/// [`open_inside`] for a path as the file system spells it, relative to `folder`.
pub(crate) fn open_below(folder: &Path, relative: &Path) -> io::Result<fs::File> {
    refuse_links_below(folder, relative)?;
    let native = folder.join(relative);
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let no_follow = rustix::fs::OFlags::NOFOLLOW.bits();
        options.custom_flags(i32::try_from(no_follow).map_err(io::Error::other)?);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let link = || {
        let parts = relative.iter().map(|name| name.to_string_lossy());
        let shown = std::iter::once(name_of(folder).into()).chain(parts);
        io::Error::other(LinkOnTheWay(shown.collect::<Vec<_>>().join("/")))
    };
    let file = match options.open(&native) {
        Ok(file) => file,
        Err(_) if fs::symlink_metadata(&native).is_ok_and(|m| m.is_symlink()) => return Err(link()),
        Err(e) => return Err(e),
    };
    let metadata = file.metadata()?;
    if metadata.is_symlink() {
        return Err(link());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return fs::File::open(&native);
        }
    }
    Ok(file)
}

fn name_of(folder: &Path) -> String {
    folder
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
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
        // `mklink` reads a forward slash in a path as the start of a switch.
        let backslashed = |path: &Path| path.components().collect::<std::path::PathBuf>();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(backslashed(link))
            .arg(backslashed(original))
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

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_a_link_is_not_opened() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("private.als"), "private").unwrap();
        let link = project.path().join("Song.als");
        std::os::unix::fs::symlink(outside.path().join("private.als"), &link).unwrap();

        let opened = open_inside(project.path(), &RelPath::new("Song.als").unwrap());

        let refused = opened.unwrap_err();
        assert!(LinkOnTheWay::in_error(&refused).is_some(), "{refused:?}");
    }
}

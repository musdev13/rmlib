//! Copying a file from anywhere into a content directory.

use std::fs::File;
use std::io::{self, Error, ErrorKind};
use std::path::{Path, PathBuf};

fn invalid(message: String) -> Error {
    Error::new(ErrorKind::InvalidInput, message)
}

/// Copies `source` into `dir`, which is created, under its own name. It must be a
/// file ending in `.extension` that opens as a zip archive. A file of that name,
/// enabled or disabled, is never replaced; the copy appears complete or not at all.
pub(crate) fn add_file(source: &Path, dir: &Path, extension: &str) -> io::Result<PathBuf> {
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| {
            !name.starts_with('.')
                && Path::new(name)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(extension))
        })
        .ok_or_else(|| invalid(format!("expected a .{extension} file")))?;
    // Never a pipe: opening one would block
    if !std::fs::metadata(source)?.is_file() {
        return Err(invalid(format!("{} is not a file", source.display())));
    }
    std::fs::create_dir_all(dir)?;
    let target = dir.join(name);
    let taken = || {
        Error::new(
            ErrorKind::AlreadyExists,
            format!("{name} is in {} already", dir.display()),
        )
    };
    for path in [&target, &dir.join(format!("{name}.disabled"))] {
        if path.symlink_metadata().is_ok() {
            return Err(taken());
        }
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix(".rml-add-").suffix(".tmp");
    // Temporary files are private by default, content is an ordinary file
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let mut temp = builder.tempfile_in(dir)?;
    io::copy(&mut File::open(source)?, temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    // The copy is checked: it is what the game will read
    zip::ZipArchive::new(temp.reopen()?)
        .map_err(|e| invalid(format!("{name} is not a readable archive: {e}")))?;
    temp.persist_noclobber(&target).map_err(|e| {
        if e.error.kind() == ErrorKind::AlreadyExists {
            taken()
        } else {
            e.error
        }
    })?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(path: &Path) {
        zip::ZipWriter::new(File::create(path).unwrap())
            .finish()
            .unwrap();
    }

    #[test]
    fn add_file_copies_and_refuses() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        std::fs::create_dir(&from).unwrap();
        let jar = from.join("a.jar");
        archive(&jar);
        let broken = from.join("broken.jar");
        std::fs::write(&broken, "not a zip").unwrap();
        let kind = |source: &Path| add_file(source, &to, "jar").unwrap_err().kind();

        assert_eq!(add_file(&jar, &to, "jar").unwrap(), to.join("a.jar"));
        assert_eq!(kind(&jar), ErrorKind::AlreadyExists);
        std::fs::rename(to.join("a.jar"), to.join("a.jar.disabled")).unwrap();
        assert_eq!(kind(&jar), ErrorKind::AlreadyExists);
        assert_eq!(kind(&broken), ErrorKind::InvalidInput);
        assert_eq!(kind(&from), ErrorKind::InvalidInput);
        assert_eq!(kind(&from.join("missing.jar")), ErrorKind::NotFound);
        let zip = add_file(&jar, &to, "zip").unwrap_err();
        assert_eq!(zip.kind(), ErrorKind::InvalidInput);
        // No temporary file stays
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);
    }
}
